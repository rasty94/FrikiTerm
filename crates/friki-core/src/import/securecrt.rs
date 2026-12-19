//! Importación desde securecrt (pendiente de implementar).

use std::path::Path;

use super::Report;
use crate::{Error, Result};

pub(super) fn import(_path: &Path) -> Result<Report> {
    Err(Error::Parse {
        path: String::new(),
        msg: "importar desde securecrt aún no está implementado".into(),
    })
}
