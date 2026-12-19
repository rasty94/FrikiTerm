//! Cadenas de friki-tui (`locales/{es,en}/picker.json`, …). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!(
    "picker", "keys", "dialog", "app", "xfer", "status", "script", "log", "lang"
);

macro_rules! t {
    ($($a:tt)*) => { friki_i18n::t!($($a)*) };
}
pub(crate) use t;
