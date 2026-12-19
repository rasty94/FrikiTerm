//! El backend responde en inglés con el idioma activo en inglés. Es un binario de pruebas
//! aparte porque el idioma es global al proceso y las pruebas unitarias comparan español.

use friki_desktop_lib::error::{CmdError, not_on_android};
use friki_i18n::Lang;

#[test]
fn los_errores_salen_en_el_idioma_activo() {
    friki_i18n::set_lang(Lang::En);
    let e = not_on_android::<()>("Serial ports").unwrap_err();
    assert_eq!(e.message, "Serial ports: not available on Android");
    assert_eq!(CmdError::unsupported("x").message, "x: not implemented");
    friki_i18n::set_lang(Lang::Es);
    let e = not_on_android::<()>("Puertos serie").unwrap_err();
    assert_eq!(e.message, "Puertos serie: no disponible en Android");
}
