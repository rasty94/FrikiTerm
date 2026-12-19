//! Cadenas de friki-telnet (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!("telnet");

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
        let en = t!(CATALOG, "telnet.closed");
        set_lang(Lang::Es);
        assert_eq!(en, "connection closed");
        assert_ne!(t!(CATALOG, "telnet.closed"), en);
    }
}
