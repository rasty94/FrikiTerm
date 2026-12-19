//! Importación desde SecureCRT (VanDyke): la carpeta `Sessions` o un único `.ini` de sesión.
//!
//! Cada sesión es un fichero de texto con líneas `T:"Clave"=valor`: `S` cadena, `D` dword en
//! hexadecimal, `B` binario y `Z` lista. Las líneas de continuación de `B` y `Z` no empiezan
//! por `T:"` y se ignoran. Solo se traducen las claves vistas en sesiones de ejemplo públicas
//! (`Protocol Name`, `Hostname`, `Username`, `[SSH2] Port`, `Port`, `Firewall Name`,
//! `Emulation`, `Output Transformer Name`); el resto se ignora o avisa. La contraseña guardada
//! (cifrada) nunca se importa.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::Report;
use crate::config::{Emulation, Protocol, SessionConfig, TerminalProfile, charset_valido};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Campos de un `.ini`: clave → (tipo `S`/`D`/..., valor sin comillas).
type Campos<'a> = HashMap<&'a str, (&'a str, &'a str)>;

pub(super) fn import(path: &Path) -> Result<Report> {
    if !path.exists() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            t!(CATALOG, "import.securecrt.not_found", path = path.display()),
        )));
    }
    let mut out: Report = (Vec::new(), Vec::new());
    // La carpeta raíz da el `folder`; un fichero suelto no tiene carpeta.
    let (raiz, ficheros) = if path.is_dir() {
        let mut v = Vec::new();
        recoger(path, &mut v, &mut out.1)?;
        (path.to_path_buf(), v)
    } else {
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        (dir, vec![path.to_path_buf()])
    };
    for f in &ficheros {
        leer(&raiz, f, &mut out);
    }
    Ok(out)
}

/// Reúne los `.ini` de sesión de `dir`, por subcarpetas, en orden alfabético. Una subcarpeta
/// ilegible es un aviso y no detiene el resto.
fn recoger(dir: &Path, out: &mut Vec<PathBuf>, avisos: &mut Vec<String>) -> Result<()> {
    let mut rutas: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<_>>()?;
    rutas.sort();
    for p in rutas {
        if p.is_dir() {
            if let Err(e) = recoger(&p, out, avisos) {
                avisos.push(t!(
                    CATALOG,
                    "import.securecrt.dir_unreadable",
                    path = p.display(),
                    e = e
                ));
            }
        } else if es_sesion(&p) {
            out.push(p);
        }
    }
    Ok(())
}

/// `.ini` que no sea el `__FolderData__.ini` de SecureCRT (metadatos de la carpeta).
fn es_sesion(p: &Path) -> bool {
    let ini = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"));
    ini && p.file_name().and_then(|n| n.to_str()) != Some("__FolderData__.ini")
}

/// Lee una sesión y la añade a `out`. Cualquier fallo es un aviso: no detiene la importación.
fn leer(raiz: &Path, file: &Path, out: &mut Report) {
    let nombre = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            out.1.push(t!(
                CATALOG,
                "import.securecrt.unreadable",
                name = nombre,
                e = e
            ));
            return;
        }
    };
    let bytes = bytes.as_slice();
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let Ok(texto) = std::str::from_utf8(bytes) else {
        out.1
            .push(t!(CATALOG, "import.securecrt.not_utf8", name = nombre));
        return;
    };

    let mut campos: Campos = HashMap::new();
    for linea in texto.lines() {
        if let Some((tipo, resto)) = linea.split_once(":\"")
            && tipo.len() == 1
            && let Some((clave, valor)) = resto.split_once("\"=")
        {
            campos.insert(clave, (tipo, valor));
        }
    }

    let (protocol, clave_puerto, puerto_defecto) = match texto_de(&campos, "Protocol Name") {
        "SSH2" => (Protocol::Ssh, "[SSH2] Port", 22),
        "Telnet" => (Protocol::Telnet, "Port", 23),
        "" => {
            out.1
                .push(t!(CATALOG, "import.securecrt.no_protocol", name = nombre));
            return;
        }
        // Incluye RLogin, SSH1, Telnet/SSL y Serial: sin clave comprobada para traducirlos.
        otro => {
            out.1.push(t!(
                CATALOG,
                "import.securecrt.protocol",
                name = nombre,
                other = otro
            ));
            return;
        }
    };

    let host = texto_de(&campos, "Hostname");
    if host.is_empty() {
        out.1
            .push(t!(CATALOG, "import.securecrt.no_hostname", name = nombre));
        return;
    }
    let port = match campos.get(clave_puerto) {
        None => puerto_defecto,
        Some(&("D", v)) => match u16::from_str_radix(v, 16) {
            Ok(p) if p > 0 => p,
            _ => {
                out.1.push(t!(
                    CATALOG,
                    "import.securecrt.bad_port_value",
                    name = nombre,
                    v = v
                ));
                return;
            }
        },
        Some(_) => {
            out.1
                .push(t!(CATALOG, "import.securecrt.bad_port", name = nombre));
            return;
        }
    };

    let user = Some(texto_de(&campos, "Username"))
        .filter(|u| !u.is_empty())
        .map(String::from);
    // El sufijo tras `::` (opciones de SecureCRT) no es ruta.
    let identity = ["Identity Filename V2", "Identity Filename"]
        .iter()
        .map(|k| texto_de(&campos, k).split("::").next().unwrap_or("").trim())
        .find(|v| !v.is_empty())
        .map(PathBuf::from);

    let firewall = texto_de(&campos, "Firewall Name");
    if !firewall.is_empty() && firewall != "None" {
        out.1.push(t!(
            CATALOG,
            "import.securecrt.firewall",
            name = nombre,
            firewall = firewall
        ));
    }

    let mut terminal = TerminalProfile::default();
    let emu = texto_de(&campos, "Emulation");
    if !emu.is_empty() {
        match emulacion(emu) {
            Some(e) => terminal.emulation = e,
            None => out.1.push(t!(
                CATALOG,
                "import.securecrt.emulation",
                name = nombre,
                emu = emu
            )),
        }
    }

    let mut encoding = None;
    match texto_de(&campos, "Output Transformer Name") {
        "" | "Default" => {}
        otro if charset_valido(otro) => encoding = Some(otro.to_ascii_lowercase()),
        otro => out.1.push(t!(
            CATALOG,
            "import.securecrt.transformer",
            name = nombre,
            other = otro
        )),
    }

    if ["Password", "Password V2"]
        .iter()
        .any(|k| !texto_de(&campos, k).is_empty())
    {
        out.1
            .push(t!(CATALOG, "import.securecrt.password", name = nombre));
    }

    let carpeta = file
        .parent()
        .unwrap_or(raiz)
        .strip_prefix(raiz)
        .unwrap_or(Path::new(""))
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");

    let mut s = SessionConfig {
        name: nombre,
        host: host.into(),
        port,
        user,
        identity_files: identity.into_iter().collect(),
        protocol,
        folder: carpeta,
        terminal,
        ..Default::default()
    };
    if let Some(e) = encoding {
        s.encoding = e;
    }
    out.0.push(s);
}

/// Valor de tipo `S` (cadena) de `clave`, sin espacios sobrantes; vacío si no existe.
fn texto_de<'a>(c: &Campos<'a>, clave: &str) -> &'a str {
    match c.get(clave) {
        Some(&("S", v)) => v.trim(),
        _ => "",
    }
}

/// Emulaciones de SecureCRT que existen tal cual en FrikiTerm.
fn emulacion(nombre: &str) -> Option<Emulation> {
    match nombre.to_ascii_lowercase().as_str() {
        "xterm" => Some(Emulation::Xterm),
        "vt100" => Some(Emulation::Vt100),
        "vt220" => Some(Emulation::Vt220),
        "linux" => Some(Emulation::Linux),
        "ansi" => Some(Emulation::Ansi),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escribe `contenido` en `dir/rel`, creando las carpetas intermedias.
    fn escribir(dir: &Path, rel: &str, contenido: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, contenido).unwrap();
    }

    // Con CRLF, como lo escribe SecureCRT en Windows.
    const SSH: &str = "S:\"Protocol Name\"=SSH2\r\n\
        S:\"Hostname\"=10.0.0.5\r\n\
        S:\"Username\"=ana\r\n\
        D:\"[SSH2] Port\"=00000016\r\n\
        S:\"Firewall Name\"=None\r\n\
        S:\"Emulation\"=VT100\r\n\
        S:\"Output Transformer Name\"=UTF-8\r\n";

    #[test]
    fn carpeta_con_subcarpeta_da_folder() {
        let dir = tempfile::tempdir().unwrap();
        escribir(dir.path(), "Sessions/clientes/acme/web.ini", SSH);
        let (s, avisos) = import(&dir.path().join("Sessions")).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "web");
        assert_eq!(s[0].folder, "clientes/acme");
        assert_eq!(s[0].host, "10.0.0.5");
        assert_eq!(s[0].port, 22);
        assert_eq!(s[0].user.as_deref(), Some("ana"));
        assert_eq!(s[0].protocol, Protocol::Ssh);
        assert_eq!(s[0].terminal.emulation, Emulation::Vt100);
        assert_eq!(s[0].encoding, "utf-8");
        assert!(avisos.is_empty(), "{avisos:?}");
    }

    #[test]
    fn puerto_en_hexadecimal() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.ini");
        std::fs::write(&f, SSH.replace("00000016", "00000BB8")).unwrap();
        let (s, _) = import(&f).unwrap();
        assert_eq!(s[0].port, 3000);
    }

    #[test]
    fn protocolo_telnet() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("router.ini");
        std::fs::write(
            &f,
            "S:\"Protocol Name\"=Telnet\r\nS:\"Hostname\"=192.168.1.1\r\nD:\"Port\"=00000017\r\n",
        )
        .unwrap();
        let (s, avisos) = import(&f).unwrap();
        assert_eq!(s[0].protocol, Protocol::Telnet);
        assert_eq!(s[0].port, 23);
        assert!(avisos.is_empty(), "{avisos:?}");
    }

    #[test]
    fn ssh1_se_omite_con_aviso() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("vieja.ini");
        std::fs::write(&f, SSH.replace("SSH2", "SSH1")).unwrap();
        let (s, avisos) = import(&f).unwrap();
        assert!(s.is_empty());
        assert!(avisos.iter().any(|a| a.contains("SSH1")), "{avisos:?}");
    }

    #[test]
    fn contrasena_guardada_avisa_y_no_se_importa() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.ini");
        let contenido = format!("{SSH}S:\"Password V2\"=abc123secreto\r\n");
        std::fs::write(&f, contenido).unwrap();
        let (s, avisos) = import(&f).unwrap();
        assert_eq!(s.len(), 1);
        assert!(
            avisos
                .iter()
                .any(|a| a == "a: la contraseña guardada no se importa"),
            "{avisos:?}"
        );
        assert!(!format!("{:?}", s[0]).contains("abc123secreto"));
    }

    #[test]
    fn folderdata_y_no_ini_se_ignoran() {
        let dir = tempfile::tempdir().unwrap();
        escribir(
            dir.path(),
            "Sessions/__FolderData__.ini",
            "S:\"Lo que sea\"=x\r\n",
        );
        escribir(dir.path(), "Sessions/a.ini", SSH);
        escribir(dir.path(), "Sessions/notas.txt", SSH);
        let (s, avisos) = import(&dir.path().join("Sessions")).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "a");
        assert!(avisos.is_empty(), "{avisos:?}");
    }

    #[test]
    fn fichero_unico_sin_carpeta() {
        let dir = tempfile::tempdir().unwrap();
        escribir(dir.path(), "a.ini", SSH);
        let (s, _) = import(&dir.path().join("a.ini")).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].folder, "");
    }

    #[test]
    fn ruta_inexistente_es_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = import(&dir.path().join("no-existe")).unwrap_err();
        assert!(err.to_string().contains("no-existe"), "{err}");
    }
}
