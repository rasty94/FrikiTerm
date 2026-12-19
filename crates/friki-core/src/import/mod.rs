//! Importar sesiones de otras herramientas (PuTTY, SecureCRT).
//!
//! Termius no está: no documenta ninguna exportación de hosts (solo importa), 2026-12-19.
//!
//! Cada formato devuelve las sesiones y avisos legibles (lo que no se pudo traducir), como
//! [`crate::config::import_ssh_config_report`]. Nunca se importan contraseñas ni otros secretos.

use std::path::Path;

use crate::Result;
use crate::config::SessionConfig;

mod putty;
mod rdp;
mod securecrt;

/// Sesiones importadas y avisos legibles.
pub type Report = (Vec<SessionConfig>, Vec<String>);

/// Herramienta de origen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Putty,
    SecureCrt,
    /// Ficheros `.rdp` de Escritorio remoto (uno o una carpeta).
    Rdp,
}

impl Source {
    /// Nombre en la CLI y en la interfaz: `putty`, `securecrt`, `rdp`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "putty" => Some(Self::Putty),
            "securecrt" => Some(Self::SecureCrt),
            "rdp" => Some(Self::Rdp),
            _ => None,
        }
    }
}

/// Importa desde `path` (fichero o carpeta, según el formato de cada herramienta).
pub fn import(source: Source, path: &Path) -> Result<Report> {
    match source {
        Source::Putty => putty::import(path),
        Source::SecureCrt => securecrt::import(path),
        Source::Rdp => rdp::import(path),
    }
}
