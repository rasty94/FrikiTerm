//! Confianza en el certificado TLS del servidor por huella, al estilo `known_hosts`.
//!
//! Windows presenta casi siempre un certificado autofirmado: no hay cadena que validar. La primera
//! vez se pregunta al usuario y se guarda; si luego cambia, se avisa y no se conecta en silencio.
//! Se reutiliza `friki_core::known_hosts` con un fichero propio (`known_rdp_hosts`): el "algoritmo"
//! es `rdp-x509` y la "clave" es el certificado DER completo en Base64, de modo que la huella
//! (`SHA256:...`) es la del certificado.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use friki_core::known_hosts::{HostKey, HostKeyStatus, KnownHosts};

pub const ALGORITHM: &str = "rdp-x509";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertTrust {
    Known,
    Unknown {
        fingerprint: String,
    },
    Changed {
        fingerprint: String,
        previous_fingerprint: String,
    },
    /// Marcado `@revoked` a mano en el fichero: nunca se pregunta.
    Revoked,
}

fn key_of(der: &[u8]) -> HostKey {
    HostKey {
        algorithm: ALGORITHM.into(),
        base64: STANDARD.encode(der),
    }
}

pub fn fingerprint(der: &[u8]) -> String {
    key_of(der).fingerprint_sha256()
}

pub fn check(file: &Path, host: &str, port: u16, der: &[u8]) -> friki_core::Result<CertTrust> {
    let key = key_of(der);
    Ok(match KnownHosts::load(file)?.check(host, port, &key) {
        HostKeyStatus::Known => CertTrust::Known,
        HostKeyStatus::Unknown => CertTrust::Unknown {
            fingerprint: key.fingerprint_sha256(),
        },
        HostKeyStatus::Changed { previous } => CertTrust::Changed {
            fingerprint: key.fingerprint_sha256(),
            previous_fingerprint: previous.fingerprint_sha256(),
        },
        HostKeyStatus::Revoked => CertTrust::Revoked,
    })
}

/// Guarda el certificado como de confianza para `host:port`.
pub fn remember(file: &Path, host: &str, port: u16, der: &[u8]) -> friki_core::Result<()> {
    KnownHosts::load(file)?.add(host, port, &key_of(der))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primera_vez_desconocido_luego_conocido() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("known_rdp_hosts");
        let cert = b"certificado uno";
        let CertTrust::Unknown { fingerprint: fp } = check(&f, "pc.lan", 3389, cert).unwrap()
        else {
            panic!("debía ser desconocido");
        };
        assert!(fp.starts_with("SHA256:"));
        assert_eq!(fp, fingerprint(cert));
        remember(&f, "pc.lan", 3389, cert).unwrap();
        assert_eq!(check(&f, "pc.lan", 3389, cert).unwrap(), CertTrust::Known);
        // Otro puerto u otro host no heredan la confianza.
        assert!(matches!(
            check(&f, "pc.lan", 3390, cert).unwrap(),
            CertTrust::Unknown { .. }
        ));
        assert!(matches!(
            check(&f, "otro", 3389, cert).unwrap(),
            CertTrust::Unknown { .. }
        ));
    }

    #[test]
    fn certificado_distinto_avisa_con_las_dos_huellas() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("known_rdp_hosts");
        remember(&f, "pc.lan", 3389, b"viejo").unwrap();
        match check(&f, "pc.lan", 3389, b"nuevo").unwrap() {
            CertTrust::Changed {
                fingerprint: nuevo,
                previous_fingerprint: viejo,
            } => {
                assert_eq!(nuevo, fingerprint(b"nuevo"));
                assert_eq!(viejo, fingerprint(b"viejo"));
            }
            otro => panic!("esperaba Changed, salió {otro:?}"),
        }
    }

    #[test]
    fn el_fichero_se_lee_como_known_hosts() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("known_rdp_hosts");
        remember(&f, "pc.lan", 3389, b"x").unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.starts_with("[pc.lan]:3389 rdp-x509 "), "{text}");
    }
}
