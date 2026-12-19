//! Con el idioma en inglés los avisos y errores salen traducidos. Va en su propio binario de
//! pruebas porque el idioma es global al proceso.

use friki_i18n::{Lang, set_lang};

#[test]
fn errores_y_avisos_en_ingles() {
    set_lang(Lang::En);
    let e = friki_core::config::parse_proxy("ftp://h:1").unwrap_err();
    assert!(
        e.starts_with("invalid proxy `ftp://h:1`: unsupported scheme"),
        "{e}"
    );
    let e = friki_core::otp::parse_uri("nada").unwrap_err();
    assert_eq!(e.to_string(), "OTP: not an otpauth:// URI");
    let io = friki_core::Error::Io(std::io::Error::other("x"));
    assert_eq!(io.to_string(), "I/O: x");
    assert!(friki_core::tls::soft_notice().starts_with("TLS: no CRL"));
}
