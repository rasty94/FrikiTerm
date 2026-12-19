//! Con el idioma en inglés los errores de friki-ssh salen traducidos. Va en su propio binario
//! de pruebas porque el idioma es global al proceso.

use friki_i18n::{Lang, set_lang};
use friki_ssh::Error;

#[test]
fn errores_en_ingles() {
    set_lang(Lang::En);
    assert_eq!(Error::Network("x".into()).to_string(), "network: x");
    assert_eq!(Error::Auth("x".into()).to_string(), "authentication: x");
    assert_eq!(
        Error::HostKey("x".into()).to_string(),
        "host key rejected: x"
    );
}
