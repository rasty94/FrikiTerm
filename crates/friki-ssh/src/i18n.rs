//! Cadenas de friki-ssh (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

use friki_i18n::{Catalog, catalog};

pub(crate) static CATALOG: Catalog = catalog!(
    "errors", "auth", "session", "forward", "proxy", "x11", "pkcs11", "verifier", "policy"
);

/// Errores con un único valor (`red: {0}`…); el marcador es `{value}`.
pub(crate) fn tr_prefix(key: &str, value: impl std::fmt::Display) -> String {
    CATALOG.tr(key, &[("value", value.to_string())])
}
