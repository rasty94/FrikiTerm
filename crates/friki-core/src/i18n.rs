//! Cadenas de friki-core (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

use friki_i18n::{Catalog, catalog, t};

pub(crate) static CATALOG: Catalog = catalog!("errors", "config", "import", "otp", "net");

/// Mensaje de `Error::Parse`.
pub(crate) fn parse_error(path: &str, msg: &str) -> String {
    t!(CATALOG, "errors.parse", path = path, msg = msg)
}

/// Errores con un único valor (`E/S: {0}`, `OTP: {0}`…); el marcador es `{value}`.
pub(crate) fn tr_prefix(key: &str, value: impl std::fmt::Display) -> String {
    CATALOG.tr(key, &[("value", value.to_string())])
}
