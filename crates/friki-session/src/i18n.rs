//! Cadenas de friki-session (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

use friki_i18n::{Catalog, catalog};

pub(crate) static CATALOG: Catalog = catalog!("target", "errors");
