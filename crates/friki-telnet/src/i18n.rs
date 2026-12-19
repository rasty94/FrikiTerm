//! Cadenas de friki-telnet (`locales/{es,en}/*.json`). Ver `docs/I18N.md`.

pub(crate) static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!("telnet");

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
        let en = Some("connection closed");
        assert_eq!(CATALOG.lookup_in(Lang::En, "telnet.closed"), en);
        assert_ne!(CATALOG.lookup_in(Lang::Es, "telnet.closed"), en);
    }
}
