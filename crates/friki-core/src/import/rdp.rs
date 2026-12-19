//! Importación de ficheros `.rdp` de Conexión a Escritorio remoto de Microsoft: un fichero o
//! una carpeta (no recursiva) con varios.
//!
//! Formato (documentado por Microsoft en «Supported RDP properties»): una propiedad por línea,
//! `clave:tipo:valor`, con tipo `s` (cadena), `i` (entero) o `b` (binario). Suelen venir en
//! UTF-16 LE con BOM; también se admite UTF-8. Se traducen `full address` (con `:puerto` e IPv6
//! entre corchetes), `server port`, `username` (`DOMINIO\usuario` tal cual: `friki-rdp` lo
//! separa al conectar) y `redirectclipboard`. Lo demás es aviso. Las credenciales guardadas
//! nunca se importan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::Report;
use crate::config::{Protocol, SessionConfig};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Un `.rdp` real mide unos cientos de bytes: más de esto no es un `.rdp`.
const MAX_BYTES: u64 = 1 << 20;
/// Tope de ficheros leídos de una carpeta.
const MAX_FICHEROS: usize = 1000;
/// Cuántos nombres de propiedades ignoradas se citan en el resumen.
const MAX_CITADAS: usize = 6;

/// clave (en minúsculas) → (tipo, valor).
type Props = HashMap<String, (String, String)>;

pub(super) fn import(path: &Path) -> Result<Report> {
    if !path.exists() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            t!(CATALOG, "import.rdp.not_found", path = path.display()),
        )));
    }
    let mut out: Report = (Vec::new(), Vec::new());
    let ficheros = if path.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(path)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<_>>()?;
        v.retain(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rdp")));
        v.sort();
        if v.len() > MAX_FICHEROS {
            out.1
                .push(t!(CATALOG, "import.rdp.too_many", max = MAX_FICHEROS));
            v.truncate(MAX_FICHEROS);
        }
        v
    } else {
        vec![path.to_path_buf()]
    };
    for f in &ficheros {
        leer(f, &mut out);
    }
    Ok(out)
}

fn leer(file: &Path, out: &mut Report) {
    let nombre = nombre_de(file);
    let bytes = match std::fs::metadata(file).and_then(|m| {
        if m.len() > MAX_BYTES {
            Err(std::io::Error::other(t!(CATALOG, "import.rdp.too_big")))
        } else {
            std::fs::read(file)
        }
    }) {
        Ok(b) => b,
        Err(e) => {
            out.1
                .push(t!(CATALOG, "import.rdp.unreadable", name = nombre, e = e));
            return;
        }
    };
    out.0
        .extend(traducir(&nombre, &decodificar(&bytes), &mut out.1));
}

/// Nombre de sesión: el del fichero sin extensión, sin separadores ni caracteres de control.
fn nombre_de(file: &Path) -> String {
    let n: String = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let n = n.trim();
    if n.is_empty() || n == "." || n == ".." {
        "rdp".into()
    } else {
        n.into()
    }
}

/// UTF-16 con BOM (LE o BE) o UTF-8 (con o sin BOM).
fn decodificar(b: &[u8]) -> String {
    let utf16 = |resto: &[u8], f: fn([u8; 2]) -> u16| {
        let (pares, _) = resto.as_chunks::<2>();
        let u: Vec<u16> = pares.iter().map(|c| f(*c)).collect();
        String::from_utf16_lossy(&u)
    };
    if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        utf16(r, u16::from_le_bytes)
    } else if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        utf16(r, u16::from_be_bytes)
    } else {
        let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
        String::from_utf8_lossy(b).into_owned()
    }
}

fn parsear(texto: &str) -> Props {
    let mut p = Props::new();
    for l in texto.lines() {
        let mut it = l.splitn(3, ':');
        if let (Some(k), Some(tipo), Some(v)) = (it.next(), it.next(), it.next()) {
            let k = k.trim().to_ascii_lowercase();
            if !k.is_empty() {
                p.insert(k, (tipo.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
    }
    p
}

fn texto<'a>(p: &'a Props, k: &str) -> &'a str {
    match p.get(k) {
        Some((t, v)) if t == "s" => v,
        _ => "",
    }
}

fn entero(p: &Props, k: &str) -> Option<i64> {
    match p.get(k) {
        Some((t, v)) if t == "i" => v.parse().ok(),
        _ => None,
    }
}

/// `host`, `host:puerto`, `[v6]`, `[v6]:puerto` o un IPv6 sin corchetes (sin puerto).
fn separar_direccion(a: &str) -> Option<(String, Option<&str>)> {
    if let Some(r) = a.strip_prefix('[') {
        let (h, resto) = r.split_once(']')?;
        return match resto {
            "" => Some((h.into(), None)),
            _ => Some((h.into(), Some(resto.strip_prefix(':')?))),
        };
    }
    match a.matches(':').count() {
        0 => Some((a.into(), None)),
        1 => a.split_once(':').map(|(h, p)| (h.into(), Some(p))),
        _ => Some((a.into(), None)),
    }
}

fn traducir(nombre: &str, texto_rdp: &str, avisos: &mut Vec<String>) -> Option<SessionConfig> {
    let p = parsear(texto_rdp);
    let omitida = |avisos: &mut Vec<String>, clave: &str| {
        avisos.push(t!(CATALOG, clave, name = nombre));
    };

    let direccion = texto(&p, "full address");
    if direccion.is_empty() {
        omitida(avisos, "import.rdp.no_address");
        return None;
    }
    let Some((host, puerto_dir)) = separar_direccion(direccion) else {
        omitida(avisos, "import.rdp.bad_address");
        return None;
    };
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        omitida(avisos, "import.rdp.bad_address");
        return None;
    }
    // El puerto de la dirección manda; si no, `server port`; si no, 3389.
    let puerto: Option<i64> = match puerto_dir {
        Some(s) => s.parse().ok().or(Some(0)),
        None => entero(&p, "server port"),
    };
    let port = match puerto {
        None => 3389,
        Some(n) => match u16::try_from(n) {
            Ok(n) if n > 0 => n,
            _ => {
                avisos.push(t!(CATALOG, "import.rdp.bad_port", name = nombre));
                return None;
            }
        },
    };

    let user = Some(texto(&p, "username"))
        .filter(|u| !u.is_empty())
        .map(String::from);

    let mut ignoradas: Vec<&str> = Vec::new();
    let mut aviso = |clave: &str| avisos.push(t!(CATALOG, clave, name = nombre));
    let mut traducida: Vec<&str> = vec!["full address", "server port", "username"];

    let rdp_clipboard = entero(&p, "redirectclipboard") != Some(0);
    traducida.push("redirectclipboard");

    if !texto(&p, "gatewayhostname").is_empty() {
        aviso("import.rdp.gateway");
    }
    if !texto(&p, "kdcproxyname").is_empty() {
        aviso("import.rdp.kdc_proxy");
    }
    if ["password 51", "cleartextpassword", "gatewayaccesstoken"]
        .iter()
        .any(|k| p.get(*k).is_some_and(|(_, v)| !v.is_empty()))
    {
        aviso("import.rdp.password");
    }
    if !texto(&p, "alternate shell").is_empty() || entero(&p, "remoteapplicationmode") == Some(1) {
        aviso("import.rdp.remoteapp");
    }
    let redirige = !texto(&p, "drivestoredirect").is_empty()
        || [
            "redirectdrives",
            "redirectprinters",
            "redirectcomports",
            "redirectsmartcards",
        ]
        .iter()
        .any(|k| entero(&p, k) == Some(1))
        // audiomode 0 = sonido en el equipo local (redirección); 1 = en la sesión remota; 2 = sin sonido.
        || entero(&p, "audiomode") == Some(0)
        || entero(&p, "audiocapturemode") == Some(1);
    if redirige {
        aviso("import.rdp.redirections");
    }
    if entero(&p, "enablecredsspsupport") == Some(0) {
        aviso("import.rdp.nla");
    }

    // Todo lo que no se tradujo ni tiene aviso propio, resumido.
    let con_aviso = [
        "gatewayhostname",
        "kdcproxyname",
        "password 51",
        "cleartextpassword",
        "gatewayaccesstoken",
        "alternate shell",
        "remoteapplicationmode",
        "drivestoredirect",
        "redirectdrives",
        "redirectprinters",
        "redirectcomports",
        "redirectsmartcards",
        "audiomode",
        "audiocapturemode",
        "enablecredsspsupport",
    ];
    let mut claves: Vec<&String> = p.keys().collect();
    claves.sort();
    for k in claves {
        if !traducida.contains(&k.as_str()) && !con_aviso.contains(&k.as_str()) {
            ignoradas.push(k);
        }
    }
    if !ignoradas.is_empty() {
        let citadas = ignoradas
            .iter()
            .take(MAX_CITADAS)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        let mas = if ignoradas.len() > MAX_CITADAS {
            ", …"
        } else {
            ""
        };
        avisos.push(t!(
            CATALOG,
            "import.rdp.ignored",
            name = nombre,
            n = ignoradas.len(),
            list = format!("{citadas}{mas}")
        ));
    }

    Some(SessionConfig {
        name: nombre.into(),
        host,
        port,
        user,
        protocol: Protocol::Rdp,
        rdp_clipboard,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_bom(s: &str) -> Vec<u8> {
        let mut v = vec![0xFF, 0xFE];
        for u in s.encode_utf16() {
            v.extend(u.to_le_bytes());
        }
        v
    }

    fn una(texto: &str) -> (Option<SessionConfig>, Vec<String>) {
        let mut a = Vec::new();
        (traducir("pc", texto, &mut a), a)
    }

    #[test]
    fn campos_basicos_y_valores_por_defecto() {
        let (s, a) = una("full address:s:srv.example.test\nusername:s:CONTOSO\\ana\n");
        let s = s.unwrap();
        assert_eq!(
            (s.host.as_str(), s.port, s.user.as_deref(), s.protocol),
            (
                "srv.example.test",
                3389,
                Some("CONTOSO\\ana"),
                Protocol::Rdp
            )
        );
        assert!(s.rdp_clipboard);
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn puerto_en_direccion_ipv6_y_server_port() {
        let p = |t: &str| una(t).0.map(|s| (s.host, s.port));
        assert_eq!(
            p("full address:s:h.test:3390"),
            Some(("h.test".into(), 3390))
        );
        assert_eq!(
            p("full address:s:[fd00::1]:4000"),
            Some(("fd00::1".into(), 4000))
        );
        assert_eq!(
            p("full address:s:[fd00::1]"),
            Some(("fd00::1".into(), 3389))
        );
        assert_eq!(p("full address:s:fd00::1"), Some(("fd00::1".into(), 3389)));
        assert_eq!(
            p("full address:s:h.test\nserver port:i:3391"),
            Some(("h.test".into(), 3391))
        );
        assert_eq!(
            p("full address:s:h.test:3390\nserver port:i:3391"),
            Some(("h.test".into(), 3390))
        );
    }

    #[test]
    fn direccion_o_puerto_invalidos_omiten_la_sesion() {
        for t in [
            "username:s:x",
            "full address:s:",
            "full address:s:h.test:abc",
            "full address:s:h.test:0",
            "full address:s:h.test:70000",
            "full address:s:[::1",
            "full address:s:[::1]x",
            "full address:s:a b",
        ] {
            let (s, a) = una(t);
            assert!(s.is_none(), "{t}");
            assert_eq!(a.len(), 1, "{t}: {a:?}");
        }
    }

    #[test]
    fn portapapeles_desactivado() {
        let (s, _) = una("full address:s:h\nredirectclipboard:i:0");
        assert!(!s.unwrap().rdp_clipboard);
    }

    #[test]
    fn avisos_de_lo_que_no_se_importa() {
        let (s, a) = una(
            "full address:s:h\ngatewayhostname:s:gw.test\nkdcproxyname:s:k.test\n\
             password 51:b:0102AB\nalternate shell:s:calc.exe\nredirectprinters:i:1\n\
             enablecredsspsupport:i:0\nscreen mode id:i:2\ndesktopwidth:i:1920\n",
        );
        assert!(s.is_some());
        assert_eq!(a.len(), 7, "{a:#?}");
        let todo = a.join("\n");
        assert!(todo.contains("desktopwidth") && todo.contains("screen mode id"));
        assert!(!todo.contains("0102AB"), "no se filtran secretos");
    }

    #[test]
    fn audio_y_unidades_avisan_una_vez() {
        let (_, a) = una("full address:s:h\naudiomode:i:0\ndrivestoredirect:s:C:\\\n");
        assert_eq!(a.len(), 1, "{a:?}");
        let (_, a) = una("full address:s:h\naudiomode:i:1\nredirectdrives:i:0\n");
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn decodifica_utf16_le_utf16_be_y_utf8() {
        let t = "full address:s:h.test\r\nusername:s:ñandú\r\n";
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain(t.encode_utf16().flat_map(|u| u.to_be_bytes()))
            .collect();
        let mut u8bom = vec![0xEF, 0xBB, 0xBF];
        u8bom.extend(t.as_bytes());
        for b in [utf16_bom(t), be, u8bom, t.as_bytes().to_vec()] {
            let (s, _) = una(&decodificar(&b));
            assert_eq!(s.unwrap().user.as_deref(), Some("ñandú"));
        }
    }

    #[test]
    fn nombre_saneado() {
        assert_eq!(nombre_de(Path::new("/x/Oficina PC.rdp")), "Oficina PC");
        // En Windows la barra invertida separa rutas: allí el nombre ya llega sin ella.
        #[cfg(unix)]
        assert_eq!(nombre_de(Path::new("/x/a\\b.rdp")), "a_b");
        assert_eq!(nombre_de(Path::new("/x/a\u{7}b.rdp")), "a_b");
        assert_eq!(nombre_de(Path::new("")), "rdp");
    }

    #[test]
    fn carpeta_no_recursiva_solo_rdp_y_basura_no_rompe() {
        let d = std::env::temp_dir().join(format!("friki-rdp-imp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("b.RDP"), utf16_bom("full address:s:b.test\r\n")).unwrap();
        std::fs::write(d.join("a.rdp"), "full address:s:a.test:1234").unwrap();
        std::fs::write(d.join("c.rdp"), [0xFFu8, 0x00, 0x80, 0x41]).unwrap();
        std::fs::write(d.join("nota.txt"), "full address:s:x").unwrap();
        std::fs::write(d.join("sub/d.rdp"), "full address:s:d.test").unwrap();
        let (v, a) = import(&d).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        let n: Vec<_> = v
            .iter()
            .map(|s| (s.name.as_str(), s.host.as_str(), s.port))
            .collect();
        assert_eq!(n, [("a", "a.test", 1234), ("b", "b.test", 3389)]);
        assert_eq!(a.len(), 1, "c.rdp sin dirección: {a:?}");
    }

    #[test]
    fn ruta_inexistente_es_error() {
        assert!(import(Path::new("/no/existe/x.rdp")).is_err());
    }
}
