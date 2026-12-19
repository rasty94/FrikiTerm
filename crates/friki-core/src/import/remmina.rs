//! Importación desde Remmina: ficheros `.remmina` (por defecto en `~/.local/share/remmina/`).
//!
//! Cada fichero es un INI con una sección `[remmina]` y líneas `clave=valor`. Se traducen `name`,
//! `group` (carpetas separadas por `/`), `server` (`host[:puerto]`), `protocol` (SSH y RDP),
//! `username`, `domain` (RDP), `ssh_privatekey`/`ssh_identity_file` y, en SSH, el túnel
//! `ssh_tunnel_*` como `ProxyJump`. Con una carpeta se leen sus `.remmina` (sin recursión).
//! Ninguna contraseña (`password`, `ssh_password`, `ssh_tunnel_password`) se importa.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{Report, carpeta, leer_texto, nombre_sesion};
use crate::config::{Protocol, SessionConfig};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

const MAX_BYTES: u64 = 1 << 20;

pub(super) fn import(path: &Path) -> Result<Report> {
    if !path.exists() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            t!(CATALOG, "import.remmina.not_found", path = path.display()),
        )));
    }
    let mut out: Report = (Vec::new(), Vec::new());
    let ficheros: Vec<PathBuf> = if path.is_dir() {
        let mut v: Vec<PathBuf> = match std::fs::read_dir(path) {
            Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(e) => {
                out.1.push(t!(
                    CATALOG,
                    "import.remmina.dir_unreadable",
                    path = path.display(),
                    e = e
                ));
                return Ok(out);
            }
        };
        v.retain(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("remmina"))
        });
        v.sort();
        v
    } else {
        vec![path.to_path_buf()]
    };
    for f in ficheros {
        leer(&f, &mut out);
    }
    Ok(out)
}

fn leer(file: &Path, out: &mut Report) {
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let texto = match leer_texto(file, MAX_BYTES) {
        Ok(t) => t,
        Err(e) => {
            out.1
                .push(t!(CATALOG, "import.remmina.unreadable", name = stem, e = e));
            return;
        }
    };
    // Solo la sección [remmina]; la última aparición de una clave gana.
    let mut campos: HashMap<&str, &str> = HashMap::new();
    let mut dentro = false;
    let mut hay_seccion = false;
    for l in texto.lines().map(str::trim) {
        if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            dentro = s.trim().eq_ignore_ascii_case("remmina");
            hay_seccion |= dentro;
        } else if dentro
            && !l.starts_with(['#', ';'])
            && let Some((k, v)) = l.split_once('=')
        {
            campos.insert(k.trim(), v.trim());
        }
    }
    if !hay_seccion {
        out.1
            .push(t!(CATALOG, "import.remmina.no_section", name = stem));
        return;
    }
    let c = |k: &str| campos.get(k).copied().unwrap_or("");
    let nombre = nombre_sesion(if c("name").is_empty() {
        &stem
    } else {
        c("name")
    });
    let proto = c("protocol");
    let protocol = match proto.to_ascii_uppercase().as_str() {
        "SSH" => Protocol::Ssh,
        "RDP" => Protocol::Rdp,
        // SFTP, VNC, SPICE, NX, X2GO, WWW...: no hay equivalente (SFTP no abre una shell).
        _ => {
            out.1.push(t!(
                CATALOG,
                "import.remmina.protocol",
                name = nombre,
                other = proto
            ));
            return;
        }
    };
    let Some((host, puerto)) = servidor(c("server")) else {
        out.1
            .push(t!(CATALOG, "import.remmina.no_server", name = nombre));
        return;
    };
    let port = match puerto {
        Some(Ok(p)) => p,
        Some(Err(())) => {
            out.1
                .push(t!(CATALOG, "import.remmina.bad_port", name = nombre));
            return;
        }
        None if protocol == Protocol::Rdp => 3389,
        None => 22,
    };
    let mut user = Some(c("username").to_string()).filter(|u| !u.is_empty());
    if protocol == Protocol::Rdp
        && let (Some(u), d) = (&user, c("domain"))
        && !d.is_empty()
    {
        user = Some(format!("{d}\\{u}"));
    }
    let mut s = SessionConfig {
        name: nombre.clone(),
        host,
        port,
        user,
        protocol,
        folder: carpeta(c("group").split('/')),
        ..Default::default()
    };
    if protocol == Protocol::Ssh {
        let clave = [c("ssh_privatekey"), c("ssh_identity_file")]
            .into_iter()
            .find(|k| !k.is_empty());
        s.identity_files = clave.map(PathBuf::from).into_iter().collect();
    }
    if c("ssh_tunnel_enabled") == "1" {
        match (protocol, servidor(c("ssh_tunnel_server"))) {
            (Protocol::Ssh, Some((h, p))) => {
                let u = c("ssh_tunnel_username");
                let mut j = String::new();
                if !u.is_empty() {
                    j = format!("{u}@");
                }
                j.push_str(&if h.contains(':') { format!("[{h}]") } else { h });
                if let Some(Ok(p)) = p {
                    j.push_str(&format!(":{p}"));
                }
                s.proxy_jump = Some(j);
            }
            // Sin servidor de túnel se usa el propio destino: nada que saltar.
            (_, None) => {}
            _ => out
                .1
                .push(t!(CATALOG, "import.remmina.tunnel", name = nombre)),
        }
    }
    if ["password", "ssh_password", "ssh_tunnel_password"]
        .iter()
        .any(|k| !c(k).is_empty())
    {
        out.1
            .push(t!(CATALOG, "import.remmina.password", name = nombre));
    }
    out.0.push(s);
}

/// `host`, `host:puerto` o `[v6]:puerto`. `None` = vacío; el puerto es `None` si no hay y
/// `Some(Err)` si no es válido.
#[allow(clippy::type_complexity)]
fn servidor(s: &str) -> Option<(String, Option<std::result::Result<u16, ()>>)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (host, puerto) = if let Some(r) = s.strip_prefix('[') {
        let (h, resto) = r.split_once(']')?;
        (h, resto.strip_prefix(':'))
    } else if s.matches(':').count() == 1 {
        let (h, p) = s.split_once(':')?;
        (h, Some(p))
    } else {
        (s, None) // sin puerto, o IPv6 sin corchetes
    };
    if host.is_empty() {
        return None;
    }
    let puerto = puerto.map(|p| p.parse::<u16>().ok().filter(|p| *p > 0).ok_or(()));
    Some((host.to_string(), puerto))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSH: &str = "[remmina]\nname=web\ngroup=Clientes/Acme\nprotocol=SSH\nserver=10.0.0.5:2222\nusername=ana\nssh_auth=1\nssh_privatekey=/home/ana/.ssh/id_ed25519\npassword=SECRETO123\n";

    fn escribir(d: &Path, n: &str, t: &str) -> PathBuf {
        let p = d.join(n);
        std::fs::write(&p, t).unwrap();
        p
    }

    #[test]
    fn ssh_campos_y_contrasena() {
        let d = tempfile::tempdir().unwrap();
        let (s, a) = import(&escribir(d.path(), "x.remmina", SSH)).unwrap();
        assert_eq!(s.len(), 1);
        let s = &s[0];
        assert_eq!(
            (s.name.as_str(), s.folder.as_str()),
            ("web", "Clientes/Acme")
        );
        assert_eq!(
            (s.host.as_str(), s.port, s.protocol),
            ("10.0.0.5", 2222, Protocol::Ssh)
        );
        assert_eq!(s.user.as_deref(), Some("ana"));
        assert_eq!(
            s.identity_files,
            vec![PathBuf::from("/home/ana/.ssh/id_ed25519")]
        );
        assert_eq!(a.len(), 1, "{a:?}");
        assert!(a[0].contains("web"));
        assert!(!format!("{s:?}").contains("SECRETO123"));
    }

    #[test]
    fn rdp_puerto_defecto_y_dominio() {
        let d = tempfile::tempdir().unwrap();
        let t = "[remmina]\nname=win\nprotocol=RDP\nserver=win.test\nusername=bob\ndomain=CORP\n";
        let (s, a) = import(&escribir(d.path(), "w.remmina", t)).unwrap();
        assert_eq!((s[0].port, s[0].protocol), (3389, Protocol::Rdp));
        assert_eq!(s[0].user.as_deref(), Some("CORP\\bob"));
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn tunel_ssh_a_proxyjump_y_aviso_en_rdp() {
        let d = tempfile::tempdir().unwrap();
        let t = format!(
            "{SSH}ssh_tunnel_enabled=1\nssh_tunnel_server=bastion.test:2200\nssh_tunnel_username=jump\n"
        );
        let (s, _) = import(&escribir(d.path(), "a.remmina", &t)).unwrap();
        assert_eq!(s[0].proxy_jump.as_deref(), Some("jump@bastion.test:2200"));
        let r = "[remmina]\nname=w\nprotocol=RDP\nserver=h\nssh_tunnel_enabled=1\nssh_tunnel_server=b\n";
        let (s, a) = import(&escribir(d.path(), "b.remmina", r)).unwrap();
        assert_eq!(s[0].proxy_jump, None);
        assert!(a.iter().any(|x| x.contains('w')), "{a:?}");
    }

    #[test]
    fn carpeta_no_recursiva_y_omitidas() {
        let d = tempfile::tempdir().unwrap();
        escribir(d.path(), "a.remmina", SSH);
        escribir(
            d.path(),
            "v.remmina",
            "[remmina]\nname=vnc\nprotocol=VNC\nserver=h\n",
        );
        escribir(
            d.path(),
            "s.remmina",
            "[remmina]\nname=sf\nprotocol=SFTP\nserver=h\n",
        );
        escribir(d.path(), "notas.txt", SSH);
        std::fs::create_dir(d.path().join("sub")).unwrap();
        escribir(&d.path().join("sub"), "n.remmina", SSH);
        let (s, a) = import(d.path()).unwrap();
        assert_eq!(s.len(), 1);
        assert!(
            a.iter().any(|x| x.contains("VNC")) && a.iter().any(|x| x.contains("SFTP")),
            "{a:?}"
        );
    }

    #[test]
    fn entradas_raras() {
        let d = tempfile::tempdir().unwrap();
        for (n, t) in [
            ("1", "basura"),
            ("2", "[remmina]\nprotocol=SSH\n"),
            ("3", "[remmina]\nprotocol=SSH\nserver=h:99999\n"),
            (
                "4",
                "[remmina]\nprotocol=SSH\nserver=h\ngroup=../..\nname=..\n",
            ),
        ] {
            let (s, _) = import(&escribir(d.path(), &format!("{n}.remmina"), t)).unwrap();
            assert!(s.len() <= 1);
        }
        let (s, _) = import(&d.path().join("4.remmina")).unwrap();
        assert_eq!((s[0].name.as_str(), s[0].folder.as_str()), ("_", "_/_"));
        assert_eq!(servidor("[::1]:2200"), Some(("::1".into(), Some(Ok(2200)))));
        assert!(import(&d.path().join("nada")).is_err());
    }
}
