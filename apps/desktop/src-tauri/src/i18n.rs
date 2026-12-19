//! Cadenas del backend de Desktop (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog =
    friki_i18n::catalog!("app", "hosts", "keys", "sftp", "term", "rdp", "android");

/// `t!("area.clave", nombre = valor)` con el catálogo de este crate.
macro_rules! t {
    ($($a:tt)*) => { friki_i18n::t!($crate::i18n::CATALOG, $($a)*) };
}
pub(crate) use t;
