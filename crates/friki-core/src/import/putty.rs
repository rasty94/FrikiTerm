//! Importación desde PuTTY: sesiones del registro de Windows (`.reg` exportado con regedit,
//! `HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions`) o carpeta `~/.putty/sessions` de
//! PuTTY en Unix (un fichero por sesión, `Clave=valor`).
//!
//! Solo se traducen las claves que FrikiTerm sabe representar. Lo que no encaja (`.ppk`,
//! protocolos sin soporte, proxies sin soporte, contraseñas) genera aviso.
//!
//! Fuente: manual de PuTTY, capítulo 4 (sesiones guardadas en el registro, sección 4.1.2).
//! `ProxyMethod`: 0 ninguno, 1 SOCKS4, 2 SOCKS5, 3 HTTP. Los valores 2 y 3 no están en el
//! manual; se toman de la implementación pública y deben comprobarse con un `.reg` real.

use std::collections::BTreeMap;
use std::path::Path;

use super::Report;
use crate::config::{Protocol, SerialConfig, SessionConfig, charset_valido, parse_proxy};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Valores de una sesión: nombre de clave → valor. Los `dword` del `.reg` se guardan en decimal,
/// igual que en los ficheros de Unix, así que `num` los lee igual en los dos formatos.
type Kv = BTreeMap<String, String>;

const PREFIJO_SESIONES: &str = r"HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\";

pub(super) fn import(path: &Path) -> Result<Report> {
    let sesiones = if path.is_dir() {
        leer_carpeta(path)?
    } else {
        leer_reg(path)?
    };
    let mut out = Vec::new();
    let mut avisos = Vec::new();
    for (nombre, kv) in sesiones {
        // «Default Settings» es la plantilla global de PuTTY, no una sesión: se ignora en silencio.
        if nombre == "Default Settings" {
            continue;
        }
        if let Some(s) = traducir(&nombre, &kv, &mut avisos) {
            out.push(s);
        }
    }
    Ok((out, avisos))
}

fn err(path: &Path, e: std::io::Error) -> Error {
    Error::Parse {
        path: path.display().to_string(),
        msg: t!(CATALOG, "import.putty.read_error", e = e),
    }
}

/// Un `.reg` de regedit: UTF-16LE con BOM (lo habitual) o UTF-8/ANSI.
fn leer_reg(path: &Path) -> Result<Vec<(String, Kv)>> {
    let bytes = std::fs::read(path).map_err(|e| err(path, e))?;
    let texto = decodificar(&bytes);
    let mut out: Vec<(String, Kv)> = Vec::new();
    // Índice en `out` de la sesión abierta; `None` fuera de `...\Sessions\<nombre>`.
    let mut actual: Option<usize> = None;
    let mut lineas = texto.lines();
    while let Some(linea) = lineas.next() {
        // regedit parte las líneas largas con `\` al final: se unen con la siguiente.
        let mut linea = linea.trim_end().to_string();
        while linea.ends_with('\\') {
            let Some(siguiente) = lineas.next() else {
                break;
            };
            linea.pop();
            linea.push_str(siguiente.trim_end());
        }
        let l = linea.trim();
        if let Some(cabecera) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            actual = None;
            if let Some(nombre) = quitar_prefijo(cabecera, PREFIJO_SESIONES)
                && !nombre.is_empty()
                && !nombre.contains('\\')
            {
                out.push((decodificar_nombre(nombre), Kv::new()));
                actual = Some(out.len() - 1);
            }
        } else if let (Some(i), Some((clave, valor))) = (actual, linea_valor(l)) {
            out[i].1.insert(clave, valor);
        }
    }
    Ok(out)
}

/// Carpeta de PuTTY en Unix: un fichero por sesión, con líneas `Clave=valor`.
fn leer_carpeta(dir: &Path) -> Result<Vec<(String, Kv)>> {
    let mut out = Vec::new();
    for entrada in std::fs::read_dir(dir).map_err(|e| err(dir, e))? {
        let ruta = entrada.map_err(|e| err(dir, e))?.path();
        if !ruta.is_file() {
            continue;
        }
        let nombre = decodificar_nombre(&ruta.file_name().unwrap_or_default().to_string_lossy());
        let texto = decodificar(&std::fs::read(&ruta).map_err(|e| err(&ruta, e))?);
        let kv = texto
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        out.push((nombre, kv));
    }
    Ok(out)
}

fn decodificar(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xFE]) {
        let (pares, _) = b[2..].as_chunks::<2>();
        let unidades: Vec<u16> = pares.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&unidades)
    } else {
        let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
        String::from_utf8_lossy(b).into_owned()
    }
}

/// Los nombres de sesión van con `%XX` para los caracteres no seguros (`%20` = espacio).
fn decodificar_nombre(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn quitar_prefijo<'a>(s: &'a str, prefijo: &str) -> Option<&'a str> {
    let cabeza = s.get(..prefijo.len())?;
    cabeza
        .eq_ignore_ascii_case(prefijo)
        .then(|| &s[prefijo.len()..])
}

/// Línea `"Clave"="valor"` o `"Clave"=dword:hex`. Otras líneas (`@=`, tipos no usados) → `None`.
fn linea_valor(l: &str) -> Option<(String, String)> {
    let (clave, resto) = leer_cadena(l)?;
    let valor = resto.strip_prefix('=')?;
    if valor.starts_with('"') {
        let (v, _) = leer_cadena(valor)?;
        Some((clave, v))
    } else {
        let hex = valor.strip_prefix("dword:")?;
        let n = u32::from_str_radix(hex.trim(), 16).ok()?;
        Some((clave, n.to_string()))
    }
}

/// Lee una cadena entre comillas con `\\` y `\"`. Devuelve el contenido y lo que queda detrás.
fn leer_cadena(s: &str) -> Option<(String, &str)> {
    let cuerpo = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut escape = false;
    for (i, c) in cuerpo.char_indices() {
        if escape {
            out.push(c);
            escape = false;
        } else if c == '\\' {
            escape = true;
        } else if c == '"' {
            return Some((out, &cuerpo[i + 1..]));
        } else {
            out.push(c);
        }
    }
    None
}

fn num(kv: &Kv, clave: &str) -> Option<u32> {
    kv.get(clave)?.parse().ok()
}

fn no_vacio<'a>(kv: &'a Kv, clave: &str) -> Option<&'a String> {
    kv.get(clave).filter(|v| !v.is_empty())
}

fn traducir(nombre: &str, kv: &Kv, avisos: &mut Vec<String>) -> Option<SessionConfig> {
    let protocolo = kv
        .get("Protocol")
        .map(|p| p.to_ascii_lowercase())
        .unwrap_or_else(|| "ssh".into());
    let protocol = match protocolo.as_str() {
        "ssh" => Protocol::Ssh,
        "telnet" => Protocol::Telnet,
        "raw" => Protocol::Raw,
        "serial" => Protocol::Serial,
        otro => {
            avisos.push(t!(
                CATALOG,
                "import.putty.protocol",
                name = nombre,
                other = otro
            ));
            return None;
        }
    };
    let mut s = SessionConfig {
        name: nombre.into(),
        protocol,
        ..Default::default()
    };

    if protocol == Protocol::Serial {
        let Some(linea) = no_vacio(kv, "SerialLine") else {
            avisos.push(t!(CATALOG, "import.putty.no_serial_line", name = nombre));
            return None;
        };
        s.serial = SerialConfig {
            device: linea.clone(),
            baud: num(kv, "SerialSpeed").unwrap_or(115_200),
            ..Default::default()
        };
    } else {
        let Some(host) = no_vacio(kv, "HostName") else {
            avisos.push(t!(CATALOG, "import.putty.no_hostname", name = nombre));
            return None;
        };
        // PuTTY no guarda puerto por protocolo fiable en el fichero: sin dato, 22.
        let puerto = num(kv, "PortNumber").unwrap_or(22);
        s.port = match u16::try_from(puerto) {
            Ok(p) if p != 0 => p,
            _ => {
                avisos.push(t!(
                    CATALOG,
                    "import.putty.bad_port",
                    name = nombre,
                    port = puerto
                ));
                return None;
            }
        };
        s.host = host.clone();
        s.proxy = proxy(nombre, kv, avisos);
    }

    s.user = no_vacio(kv, "UserName").cloned();
    if let Some(t) = no_vacio(kv, "TerminalType") {
        s.term = t.clone();
    }
    if no_vacio(kv, "PublicKeyFile").is_some() {
        // FrikiTerm no lee .ppk: la sesión entra sin esa clave.
        avisos.push(t!(CATALOG, "import.putty.ppk", name = nombre));
    }
    if let Some(cp) = no_vacio(kv, "LineCodePage") {
        if charset_valido(cp) {
            s.encoding = cp.to_ascii_lowercase();
        } else {
            avisos.push(t!(CATALOG, "import.putty.charset", name = nombre, cp = cp));
        }
    }
    Some(s)
}

/// Proxy de la sesión en la forma de `parse_proxy`. Sin credenciales: se avisa si PuTTY las tenía.
fn proxy(nombre: &str, kv: &Kv, avisos: &mut Vec<String>) -> Option<String> {
    let esquema = match num(kv, "ProxyMethod").unwrap_or(0) {
        0 => return None,
        2 => "socks5",
        3 => "http",
        otro => {
            avisos.push(t!(
                CATALOG,
                "import.putty.proxy_method",
                name = nombre,
                other = otro
            ));
            return None;
        }
    };
    if no_vacio(kv, "ProxyPassword").is_some() || no_vacio(kv, "ProxyUsername").is_some() {
        avisos.push(t!(CATALOG, "import.putty.proxy_credentials", name = nombre));
    }
    let Some(host) = no_vacio(kv, "ProxyHost") else {
        avisos.push(t!(CATALOG, "import.putty.proxy_no_host", name = nombre));
        return None;
    };
    // IPv6 en PuTTY sin corchetes; `parse_proxy` los exige.
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.clone()
    };
    let puerto = num(kv, "ProxyPort").unwrap_or(0);
    let url = format!("{esquema}://{host}:{puerto}");
    match parse_proxy(&url) {
        Ok(_) => Some(url),
        Err(e) => {
            avisos.push(t!(
                CATALOG,
                "import.putty.proxy_invalid",
                name = nombre,
                err = e
            ));
            None
        }
    }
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

    #[test]
    fn reg_utf16_con_sesiones_puerto_hex_y_default_ignorada() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("putty.reg");
        let reg = "Windows Registry Editor Version 5.00\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Default%20Settings]\r\n\
            \"Protocol\"=\"raw\"\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Servidor%20web]\r\n\
            \"HostName\"=\"web.example.com\"\r\n\
            \"PortNumber\"=dword:00000016\r\n\
            \"UserName\"=\"admin\"\r\n\
            \"Protocol\"=\"ssh\"\r\n\
            \"LineCodePage\"=\"ISO-8859-1\"\r\n\r\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Router%20antiguo]\r\n\
            \"HostName\"=\"10.0.0.1\"\r\n\
            \"PortNumber\"=dword:00000017\r\n\
            \"Protocol\"=\"telnet\"\r\n";
        std::fs::write(&p, utf16_bom(reg)).unwrap();

        let (ses, avisos) = import(&p).unwrap();
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(ses.len(), 2);
        assert_eq!(ses[0].name, "Servidor web");
        assert_eq!(ses[0].host, "web.example.com");
        assert_eq!(ses[0].port, 22);
        assert_eq!(ses[0].user.as_deref(), Some("admin"));
        assert_eq!(ses[0].encoding, "iso-8859-1");
        assert_eq!(ses[1].name, "Router antiguo");
        assert_eq!(ses[1].port, 23);
        assert_eq!(ses[1].protocol, Protocol::Telnet);
    }

    #[test]
    fn reg_avisa_rlogin_ppk_contraseña_proxy_y_sin_host() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("putty.reg");
        let reg = "Windows Registry Editor Version 5.00\n\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Antiguo]\n\
            \"HostName\"=\"h\"\n\"Protocol\"=\"rlogin\"\n\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Clave]\n\
            \"HostName\"=\"c.example.net\"\n\"PublicKeyFile\"=\"C:\\\\keys\\\\id.ppk\"\n\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Socks]\n\
            \"HostName\"=\"s.example.net\"\n\"ProxyMethod\"=dword:00000002\n\
            \"ProxyHost\"=\"proxy.local\"\n\"ProxyPort\"=dword:00000438\n\
            \"ProxyPassword\"=\"secreto\"\n\n\
            [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Sin%20host]\n\
            \"Protocol\"=\"ssh\"\n";
        std::fs::write(&p, reg).unwrap();

        let (ses, avisos) = import(&p).unwrap();
        let nombres: Vec<&str> = ses.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(nombres, ["Clave", "Socks"]);
        assert!(ses[0].identity_files.is_empty());
        assert_eq!(ses[1].proxy.as_deref(), Some("socks5://proxy.local:1080"));
        assert!(avisos.contains(&"Antiguo: protocolo rlogin no soportado, omitida".to_string()));
        assert!(avisos.contains(
            &"Clave: clave .ppk no soportada, conviértela a OpenSSH con puttygen".to_string()
        ));
        assert!(
            avisos
                .iter()
                .any(|a| a.starts_with("Socks: credenciales del proxy"))
        );
        assert!(avisos.contains(&"Sin host: sin HostName, omitida".to_string()));
        assert!(!avisos.iter().any(|a| a.contains("secreto")));
    }

    #[test]
    fn reg_serie_con_velocidad_hex() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("putty.reg");
        let reg = "[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Consola]\n\
            \"Protocol\"=\"serial\"\n\"SerialLine\"=\"COM3\"\n\"SerialSpeed\"=dword:00002580\n";
        std::fs::write(&p, utf16_bom(reg)).unwrap();

        let (ses, avisos) = import(&p).unwrap();
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(ses[0].protocol, Protocol::Serial);
        assert_eq!(ses[0].serial.device, "COM3");
        assert_eq!(ses[0].serial.baud, 9600);
    }

    #[test]
    fn carpeta_unix_con_proxy_http_y_raw() {
        let dir = tempfile::tempdir().unwrap();
        let sesiones = dir.path().join("sessions");
        std::fs::create_dir(&sesiones).unwrap();
        std::fs::write(
            sesiones.join("Casa"),
            "HostName=casa.example.net\nPortNumber=2222\nUserName=yo\nProtocol=ssh\n\
             ProxyMethod=3\nProxyHost=px\nProxyPort=3128\n",
        )
        .unwrap();
        std::fs::write(sesiones.join("Default%20Settings"), "Protocol=ssh\n").unwrap();
        std::fs::write(
            sesiones.join("Lab%20raw"),
            "HostName=lab\nPortNumber=9100\nProtocol=raw\n",
        )
        .unwrap();

        let (ses, avisos) = import(&sesiones).unwrap();
        assert!(avisos.is_empty(), "{avisos:?}");
        let casa = ses.iter().find(|s| s.name == "Casa").unwrap();
        assert_eq!(casa.port, 2222);
        assert_eq!(casa.proxy.as_deref(), Some("http://px:3128"));
        let lab = ses.iter().find(|s| s.name == "Lab raw").unwrap();
        assert_eq!(lab.protocol, Protocol::Raw);
        assert_eq!(lab.port, 9100);
        assert_eq!(ses.len(), 2);
    }

    #[test]
    fn ruta_inexistente_es_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(import(&dir.path().join("no-existe.reg")).is_err());
    }
}
