//! Confianza en el certificado TLS del servidor por huella, al estilo `known_hosts`.
//!
//! Windows (RDP) y muchos NAS y equipos de red (FTPS) presentan un certificado autofirmado: no hay
//! cadena que validar. La primera vez se pregunta al usuario y se guarda; si luego cambia, se avisa
//! y no se conecta en silencio. Se reutiliza `known_hosts` con un fichero por protocolo: el
//! "algoritmo" es una etiqueta (`rdp-x509`, `ftp-x509`) y la "clave" es el certificado DER completo
//! en Base64, de modo que la huella (`SHA256:...`) es la del certificado.

use std::path::Path;

use crate::known_hosts::{HostKey, HostKeyStatus, KnownHosts};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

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

fn key_of(algorithm: &str, der: &[u8]) -> HostKey {
    HostKey {
        algorithm: algorithm.into(),
        base64: STANDARD.encode(der),
    }
}

pub fn fingerprint(der: &[u8]) -> String {
    key_of("", der).fingerprint_sha256()
}

pub fn check(
    file: &Path,
    algorithm: &str,
    host: &str,
    port: u16,
    der: &[u8],
) -> crate::Result<CertTrust> {
    let key = key_of(algorithm, der);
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
pub fn remember(
    file: &Path,
    algorithm: &str,
    host: &str,
    port: u16,
    der: &[u8],
) -> crate::Result<()> {
    KnownHosts::load(file)?.add(host, port, &key_of(algorithm, der))
}
