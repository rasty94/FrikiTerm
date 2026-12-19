//! Con el idioma en inglés las etiquetas de destino salen traducidas. Va en su propio binario
//! de pruebas porque el idioma es global al proceso.

use friki_core::config::{Protocol, SessionConfig};
use friki_i18n::{Lang, set_lang};

#[test]
fn etiquetas_en_ingles() {
    set_lang(Lang::En);
    let mut s = SessionConfig {
        protocol: Protocol::LocalShell,
        ..Default::default()
    };
    assert_eq!(friki_session::label(&s), "local shell");
    s.protocol = Protocol::Serial;
    s.serial.device = "/dev/ttyUSB0".into();
    s.serial.baud = 9600;
    assert_eq!(friki_session::label(&s), "serial /dev/ttyUSB0@9600");
}
