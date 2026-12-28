//! Tipos compartidos: sesiones, `known_hosts`, secretos y rutas.
//! Solo depende de `friki-i18n` (idioma de los mensajes) entre los crates del workspace.

pub mod cert_trust;
pub mod config;
mod fsutil;
mod i18n;
pub mod import;
pub mod known_hosts;
pub mod otp;
pub mod paths;
pub mod secrets;
pub mod tls;
pub mod transport;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", crate::i18n::tr_prefix("errors.io", .0))]
    Io(#[from] std::io::Error),
    #[error("{}", crate::i18n::parse_error(path, msg))]
    Parse { path: String, msg: String },
    #[error("{}", crate::i18n::tr_prefix("errors.secret", .0))]
    Secret(String),
    #[error("{}", crate::i18n::tr_prefix("errors.otp", .0))]
    Otp(String),
}

pub type Result<T> = std::result::Result<T, Error>;
