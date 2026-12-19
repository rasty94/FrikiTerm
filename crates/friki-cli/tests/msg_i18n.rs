//! Los mensajes impresos salen en el idioma activo y con sus marcadores sustituidos.
use friki_cli::i18n::CATALOG;
use friki_i18n::{Lang, set_lang, t};

#[test]
fn los_mensajes_cambian_con_el_idioma() {
    set_lang(Lang::Es);
    assert_eq!(
        t!(CATALOG, "msg.session_exists", name = "web"),
        "la sesión 'web' ya existe"
    );
    set_lang(Lang::En);
    assert_eq!(
        t!(CATALOG, "msg.session_exists", name = "web"),
        "session 'web' already exists"
    );
    assert_eq!(t!(CATALOG, "msg.warn", text = "x"), "friki: warning: x");
    set_lang(Lang::Es);
}
