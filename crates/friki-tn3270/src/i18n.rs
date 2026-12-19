//! Cadenas de friki-tn3270 (`locales/{es,en}/tn3270.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!("tn3270");

macro_rules! t {
    ($($a:tt)*) => { friki_i18n::t!($($a)*) };
}
pub(crate) use t;

#[cfg(test)]
mod tests {
    use super::*;
    use friki_i18n::Lang;

    #[test]
    fn traduce_al_ingles() {
        let en = Some("timed out while connecting");
        assert_eq!(CATALOG.lookup_in(Lang::En, "tn3270.connect_timeout"), en);
        assert_ne!(CATALOG.lookup_in(Lang::Es, "tn3270.connect_timeout"), en);
    }
}
