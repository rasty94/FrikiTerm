//! Importación desde mRemoteNG: su `confCons.xml`.
//!
//! Formato (documentación de mRemoteNG, «Connection file»): raíz `Connections` con los atributos
//! `FullFileEncryption`, `EncryptionEngine`...; dentro, nodos `Node` anidados. `Type="Container"`
//! es una carpeta (sus hijos son más `Node`) y `Type="Connection"` una conexión, con los atributos
//! `Name`, `Hostname`, `Port`, `Protocol` (SSH2, SSH1, Telnet, RDP, RAW, Rlogin, VNC, HTTP...),
//! `Username`, `Domain`, `Password` (cifrado), `PuttySession`... Solo se traducen estos.
//! El CSV de mRemoteNG no tiene el formato documentado: no se acepta. La contraseña nunca se importa.
use std::path::Path;

use super::{Report, carpeta, leer_texto, nombre_sesion};
use crate::config::{Protocol, SessionConfig};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Tamaño máximo del fichero y profundidad máxima de carpetas.
const MAX_BYTES: u64 = 32 << 20;
const MAX_PROFUNDIDAD: usize = 64;

pub(super) fn import(path: &Path) -> Result<Report> {
    let ruta = path.display().to_string();
    let texto = leer_texto(path, MAX_BYTES)?;
    let doc = roxmltree::Document::parse_with_options(
        &texto,
        roxmltree::ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|e| Error::Parse {
        path: ruta.clone(),
        msg: e.to_string(),
    })?;
    let raiz = doc.root_element();
    let cifrado = raiz
        .attribute("FullFileEncryption")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    if raiz.tag_name().name() != "Connections" || cifrado {
        let msg = if cifrado {
            t!(CATALOG, "import.mremoteng.encrypted")
        } else {
            t!(CATALOG, "import.mremoteng.not_connections")
        };
        return Err(Error::Parse { path: ruta, msg });
    }
    let mut out: Report = (Vec::new(), Vec::new());
    recorrer(raiz, &mut Vec::new(), &mut out);
    Ok(out)
}

fn recorrer<'a>(padre: roxmltree::Node<'a, '_>, pila: &mut Vec<&'a str>, out: &mut Report) {
    for nodo in padre.children().filter(|n| n.has_tag_name("Node")) {
        let nombre = nodo.attribute("Name").unwrap_or("").trim();
        if nodo
            .attribute("Type")
            .is_some_and(|t| t.eq_ignore_ascii_case("Container"))
        {
            if pila.len() >= MAX_PROFUNDIDAD {
                out.1
                    .push(t!(CATALOG, "import.mremoteng.too_deep", name = nombre));
                continue;
            }
            pila.push(nombre);
            recorrer(nodo, pila, out);
            pila.pop();
        } else {
            conexion(nodo, nombre, carpeta(pila.iter().copied()), out);
        }
    }
}

fn conexion(n: roxmltree::Node, nombre: &str, folder: String, out: &mut Report) {
    let attr = |k: &str| n.attribute(k).unwrap_or("").trim();
    let host = attr("Hostname");
    let nombre = if nombre.is_empty() { host } else { nombre };
    let nombre = nombre_sesion(nombre);
    let proto = attr("Protocol");
    let (protocol, puerto_defecto) = match proto.to_ascii_uppercase().as_str() {
        "SSH2" => (Protocol::Ssh, Some(22)),
        "TELNET" => (Protocol::Telnet, Some(23)),
        "RDP" => (Protocol::Rdp, Some(3389)),
        "RAW" => (Protocol::Raw, None),
        // SSH1, Rlogin, VNC, HTTP(S), ICA, IntApp... y valores desconocidos.
        _ => {
            out.1.push(t!(
                CATALOG,
                "import.mremoteng.protocol",
                name = nombre,
                other = proto
            ));
            return;
        }
    };
    if host.is_empty() {
        out.1
            .push(t!(CATALOG, "import.mremoteng.no_hostname", name = nombre));
        return;
    }
    let port = match attr("Port") {
        "" | "0" => puerto_defecto,
        v => match v.parse::<u16>() {
            Ok(p) => Some(p),
            Err(_) => {
                out.1.push(t!(
                    CATALOG,
                    "import.mremoteng.bad_port",
                    name = nombre,
                    v = v
                ));
                return;
            }
        },
    };
    let Some(port) = port else {
        out.1
            .push(t!(CATALOG, "import.mremoteng.no_port", name = nombre));
        return;
    };
    let dominio = attr("Domain");
    let mut user = Some(attr("Username").to_string()).filter(|u| !u.is_empty());
    if !dominio.is_empty() {
        match (&user, protocol) {
            // RDP entiende `DOMINIO\usuario`.
            (Some(u), Protocol::Rdp) => user = Some(format!("{dominio}\\{u}")),
            _ => out
                .1
                .push(t!(CATALOG, "import.mremoteng.domain", name = nombre)),
        }
    }
    if !attr("PuttySession").is_empty()
        && !attr("PuttySession").eq_ignore_ascii_case("Default Settings")
    {
        out.1
            .push(t!(CATALOG, "import.mremoteng.putty_session", name = nombre));
    }
    if !attr("Password").is_empty() {
        out.1
            .push(t!(CATALOG, "import.mremoteng.password", name = nombre));
    }
    out.0.push(SessionConfig {
        name: nombre,
        host: host.into(),
        port,
        user,
        protocol,
        folder,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Connections Name="Connections" Export="False" EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="1000" FullFileEncryption="False" ConfVersion="2.6">
  <Node Name="Clientes" Type="Container" Id="1">
    <Node Name="Acme" Type="Container" Id="2">
      <Node Name="web" Type="Connection" Hostname="10.0.0.5" Port="2222" Protocol="SSH2" Username="ana" Password="QUJDREVGRw==" Id="3" />
    </Node>
    <Node Name="router" Type="Connection" Hostname="192.168.1.1" Port="23" Protocol="Telnet" />
  </Node>
  <Node Name="escritorio" Type="Connection" Hostname="win.test" Port="0" Protocol="RDP" Username="bob" Domain="CORP" />
  <Node Name="sensor" Type="Connection" Hostname="10.1.1.1" Port="9100" Protocol="RAW" />
  <Node Name="vieja" Type="Connection" Hostname="h" Protocol="SSH1" />
  <Node Name="vnc" Type="Connection" Hostname="h" Protocol="VNC" />
</Connections>"#;

    fn leer_xml(xml: &str) -> Result<Report> {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("confCons.xml");
        std::fs::write(&f, xml).unwrap();
        import(&f)
    }

    #[test]
    fn campos_traducidos() {
        let (s, avisos) = leer_xml(XML).unwrap();
        let por = |n: &str| s.iter().find(|x| x.name == n).unwrap();
        let web = por("web");
        assert_eq!(web.folder, "Clientes/Acme");
        assert_eq!((web.host.as_str(), web.port), ("10.0.0.5", 2222));
        assert_eq!(web.user.as_deref(), Some("ana"));
        assert_eq!(web.protocol, Protocol::Ssh);
        let r = por("router");
        assert_eq!(
            (r.folder.as_str(), r.protocol, r.port),
            ("Clientes", Protocol::Telnet, 23)
        );
        let rdp = por("escritorio");
        assert_eq!(
            (rdp.protocol, rdp.port, rdp.folder.as_str()),
            (Protocol::Rdp, 3389, "")
        );
        assert_eq!(rdp.user.as_deref(), Some("CORP\\bob"));
        assert_eq!(por("sensor").protocol, Protocol::Raw);
        assert_eq!(s.len(), 5 - 1);
        assert!(avisos.iter().any(|a| a.contains("SSH1")), "{avisos:?}");
        assert!(avisos.iter().any(|a| a.contains("VNC")), "{avisos:?}");
    }

    #[test]
    fn contrasena_se_avisa_y_no_se_importa() {
        let (s, avisos) = leer_xml(XML).unwrap();
        assert!(avisos.iter().any(|a| a.contains("web")), "{avisos:?}");
        assert!(!format!("{s:?}").contains("QUJDREVGRw"));
    }

    #[test]
    fn fichero_cifrado_entero_es_error() {
        let e =
            leer_xml(r#"<Connections FullFileEncryption="true">Zm9v</Connections>"#).unwrap_err();
        assert!(
            e.to_string().to_lowercase().contains("cifrad")
                || e.to_string().to_lowercase().contains("encrypt"),
            "{e}"
        );
    }

    #[test]
    fn raro_no_hace_panic() {
        assert!(leer_xml("no es xml").is_err());
        assert!(leer_xml("<Otra/>").is_err());
        assert!(leer_xml("<!DOCTYPE a [<!ENTITY b 'x'>]><Connections/>").is_err());
        let (s, a) = leer_xml(
            r#"<Connections><Node Type="Connection" Name="a" Protocol="SSH2" Port="99999" Hostname="h"/><Node Type="Connection" Name="b" Protocol="RAW" Hostname="h"/><Node Type="Connection" Name="../x" Protocol="SSH2" Hostname="h"/></Connections>"#,
        )
        .unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "..-x");
        assert_eq!(a.len(), 2, "{a:?}");
        assert!(import(Path::new("/no/existe.xml")).is_err());
    }
}
