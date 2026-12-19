//! Cadenas de friki-term (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!("term");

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
        let en = t!(CATALOG, "term.charset_unsupported");
        set_lang(Lang::Es);
        assert_eq!(en, "character set `{label}` not supported");
        assert_ne!(t!(CATALOG, "term.charset_unsupported"), en);
    }
}
