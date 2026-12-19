//! Cadenas de friki-core (`locales/{es,en}/errors.json`). Ver `docs/I18N.md`.

use friki_i18n::{Catalog, catalog, t};

static CATALOG: Catalog = catalog!("errors");

/// Mensaje de `Error::Parse`.
pub(crate) fn parse_error(path: &str, msg: &str) -> String {
    t!(CATALOG, "errors.parse", path = path, msg = msg)
}
