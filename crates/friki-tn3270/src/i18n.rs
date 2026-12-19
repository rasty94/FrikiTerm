//! Cadenas de friki-tn3270 (`locales/{es,en}/tn3270.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!("tn3270");

macro_rules! t {
    ($($a:tt)*) => { friki_i18n::t!($($a)*) };
}
pub(crate) use t;

#[cfg(test)]
mod tests {
    use super::*;
    use friki_i18n::{Lang, set_lang};

    #[test]
    fn traduce_al_ingles() {
        set_lang(Lang::En);
        let en = t!(CATALOG, "tn3270.connect_timeout");
        set_lang(Lang::Es);
        assert_eq!(en, "timed out while connecting");
        assert_ne!(t!(CATALOG, "tn3270.connect_timeout"), en);
    }
}
