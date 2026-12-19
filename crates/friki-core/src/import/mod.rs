//! Importar sesiones de otras herramientas (PuTTY, SecureCRT, mRemoteNG, Remmina).
//!
//! Termius no está: no documenta ninguna exportación de hosts (solo importa), 2026-12-19.
//!
//! Cada formato devuelve las sesiones y avisos legibles (lo que no se pudo traducir), como
//! [`crate::config::import_ssh_config_report`]. Nunca se importan contraseñas ni otros secretos.

use std::path::Path;

use crate::Result;
use crate::config::SessionConfig;

mod mremoteng;
mod putty;
mod rdp;
mod remmina;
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
    MRemoteNg,
    Remmina,
}

impl Source {
    /// Nombre en la CLI y en la interfaz: `putty`, `securecrt`, `rdp`, `mremoteng`, `remmina`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "putty" => Some(Self::Putty),
            "securecrt" => Some(Self::SecureCrt),
            "rdp" => Some(Self::Rdp),
            "mremoteng" => Some(Self::MRemoteNg),
            "remmina" => Some(Self::Remmina),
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
        Source::MRemoteNg => mremoteng::import(path),
        Source::Remmina => remmina::import(path),
    }
}

/// Nombre de sesión válido como fichero: sin separadores ni `.`/`..` (ver `config::session_path`).
pub(super) fn nombre_sesion(n: &str) -> String {
    let n = n.trim().replace(['/', '\\', '\0'], "-");
    if n == "." || n == ".." { "_".into() } else { n }
}

/// Carpeta de FrikiTerm desde segmentos de origen: cada uno sin `.`/`..` ni `\0`, normalizada.
pub(super) fn carpeta<'a>(segmentos: impl IntoIterator<Item = &'a str>) -> String {
    let segs: Vec<String> = segmentos
        .into_iter()
        .map(|s| s.trim().replace('\0', ""))
        .map(|s| {
            if s == "." || s == ".." {
                "_".into()
            } else {
                s.replace('/', "-")
            }
        })
        .collect();
    crate::config::normalize_folder(&segs.join("/")).unwrap_or_default()
}

/// Lee un fichero de texto UTF-8 de hasta `max` bytes (sin BOM).
pub(super) fn leer_texto(path: &Path, max: u64) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read};
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let b = buf.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&buf);
    String::from_utf8(b.to_vec()).map_err(|e| Error::new(ErrorKind::InvalidData, e))
}
