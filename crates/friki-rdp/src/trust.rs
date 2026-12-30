//! Confianza en el certificado TLS del servidor por huella (`friki_core::cert_trust`), en
//! `known_rdp_hosts`.

use std::path::Path;

use friki_core::cert_trust;
pub use friki_core::cert_trust::{CertTrust, fingerprint};

pub const ALGORITHM: &str = "rdp-x509";

pub fn check(file: &Path, host: &str, port: u16, der: &[u8]) -> friki_core::Result<CertTrust> {
    cert_trust::check(file, ALGORITHM, host, port, der)
}

/// Guarda el certificado como de confianza para `host:port`.
pub fn remember(file: &Path, host: &str, port: u16, der: &[u8]) -> friki_core::Result<()> {
    cert_trust::remember(file, ALGORITHM, host, port, der)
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
