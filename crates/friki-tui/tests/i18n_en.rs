//! Textos de la TUI en inglés. Va en su propio binario de pruebas: el idioma es global al
//! proceso y las pruebas unitarias esperan el español.

use friki_i18n::{Lang, set_lang, t};

static CATALOG: friki_i18n::Catalog = friki_i18n::catalog!(
    "picker", "keys", "dialog", "app", "xfer", "status", "script", "log"
);

#[test]
fn los_textos_salen_en_ingles() {
    set_lang(Lang::En);
    assert_eq!(t!(CATALOG, "dialog.notice_close"), "Press Enter to close.");
    assert_eq!(
        t!(
            CATALOG,
            "dialog.password.title",
            user = "root",
            host = "srv"
        ),
        "Password for root@srv"
    );
    assert_eq!(t!(CATALOG, "status.connecting"), "connecting...");
    assert_eq!(
        t!(CATALOG, "keys.hint", p = "Ctrl+]", q = "q", h = "?"),
        " Ctrl+] q quit  ? help "
    );
    set_lang(Lang::Es);
    assert_eq!(t!(CATALOG, "dialog.notice_close"), "Enter para cerrar.");
}
