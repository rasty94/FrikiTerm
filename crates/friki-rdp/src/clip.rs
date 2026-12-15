//! Portapapeles de texto (MS-RDPECLIP, solo `CF_UNICODETEXT`): sin ficheros ni imágenes. El lado
//! local lo pone la interfaz (la API web del portapapeles); aquí solo se negocia el canal.
//! El contenido nunca se registra en logs.

use std::sync::{Arc, Mutex};

use ironrdp::cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
};
use ironrdp::core::impl_as_any;
use tokio::sync::mpsc;

/// Cota del texto en cada sentido (bytes en UTF-8). Un texto mayor se descarta.
pub const MAX_CLIP_BYTES: usize = 1024 * 1024;

/// Lo que el backend (que corre dentro de `process`) le cuenta al bucle de sesión.
pub(crate) enum FromBackend {
    /// Mensaje del canal que el bucle debe enviar al servidor.
    Msg(ClipboardMessage),
    /// Texto que el servidor acaba de copiar, ya validado.
    Text(String),
}

/// Texto local ofrecido al servidor (lo comparte el bucle con el backend).
pub(crate) type LocalText = Arc<Mutex<Option<String>>>;

/// ¿Cabe este texto local en la cota?
pub fn outgoing_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_CLIP_BYTES
}

/// Datos `CF_UNICODETEXT` del servidor -> texto, o `None` si es demasiado grande o no es válido.
/// El UTF-16 pesa como mucho el doble que el UTF-8 (más el terminador), se comprueba antes de decodificar.
pub(crate) fn decode_incoming(response: &FormatDataResponse<'_>) -> Option<String> {
    if response.is_error() || response.data().len() > 2 * MAX_CLIP_BYTES + 2 {
        return None;
    }
    let text = response.to_unicode_string().ok()?;
    outgoing_ok(&text).then_some(text)
}

#[derive(Debug)]
pub(crate) struct Backend {
    tx: mpsc::UnboundedSender<FromBackend>,
    local: LocalText,
}

impl Backend {
    pub(crate) fn new(tx: mpsc::UnboundedSender<FromBackend>, local: LocalText) -> Self {
        Self { tx, local }
    }

    fn send(&self, m: ClipboardMessage) {
        let _ = self.tx.send(FromBackend::Msg(m));
    }

    fn has_local(&self) -> bool {
        self.local
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }
}

impl_as_any!(Backend);

impl CliprdrBackend for Backend {
    fn temporary_directory(&self) -> &str {
        "."
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::empty()
    }

    fn on_ready(&mut self) {
        // Lo copiado antes de que el canal estuviera listo se ofrece ahora.
        if self.has_local() {
            self.send(ClipboardMessage::SendInitiateCopy(vec![
                ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
            ]));
        }
    }

    fn on_request_format_list(&mut self) {
        // Inicialización: lista vacía (lo local se ofrece en `on_ready`).
        self.send(ClipboardMessage::SendInitiateCopy(Vec::new()));
    }

    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}

    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        if formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT)
        {
            self.send(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT,
            ));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let text = self.local.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let response = match text {
            Some(t) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
                FormatDataResponse::new_unicode_string(&t)
            }
            _ => FormatDataResponse::new_error(),
        };
        self.send(ClipboardMessage::SendFormatData(response));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if let Some(text) = decode_incoming(&response) {
            let _ = self.tx.send(FromBackend::Text(text));
        }
    }

    fn on_file_contents_request(&mut self, _: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _: LockDataId) {}
    fn on_unlock(&mut self, _: LockDataId) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backend() -> (Backend, mpsc::UnboundedReceiver<FromBackend>, LocalText) {
        let (tx, rx) = mpsc::unbounded_channel();
        let local = LocalText::default();
        (Backend::new(tx, local.clone()), rx, local)
    }

    #[test]
    fn la_cota_se_aplica_en_los_dos_sentidos() {
        assert!(outgoing_ok("hola"));
        assert!(!outgoing_ok(""));
        assert!(outgoing_ok(&"a".repeat(MAX_CLIP_BYTES)));
        assert!(!outgoing_ok(&"a".repeat(MAX_CLIP_BYTES + 1)));

        let ok = FormatDataResponse::new_unicode_string("¿qué tal? ñ");
        assert_eq!(decode_incoming(&ok).as_deref(), Some("¿qué tal? ñ"));
        let grande = FormatDataResponse::new_unicode_string(&"a".repeat(MAX_CLIP_BYTES + 1));
        assert_eq!(decode_incoming(&grande), None);
        assert_eq!(decode_incoming(&FormatDataResponse::new_error()), None);
    }

    #[test]
    fn solo_pide_el_texto_del_servidor() {
        let (mut b, mut rx, _) = backend();
        b.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_BITMAP)]);
        assert!(rx.try_recv().is_err());
        b.on_remote_copy(&[
            ClipboardFormat::new(ClipboardFormatId::CF_HDROP),
            ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
        ]);
        assert!(matches!(
            rx.try_recv(),
            Ok(FromBackend::Msg(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT
            )))
        ));
    }

    #[test]
    fn responde_con_el_texto_local_o_con_error() {
        let (mut b, mut rx, local) = backend();
        let text = |m: FromBackend| match m {
            FromBackend::Msg(ClipboardMessage::SendFormatData(r)) => {
                (!r.is_error()).then(|| r.to_unicode_string().unwrap())
            }
            _ => panic!("mensaje inesperado"),
        };
        let req = |f| FormatDataRequest { format: f };
        // Sin texto local: error.
        b.on_format_data_request(req(ClipboardFormatId::CF_UNICODETEXT));
        assert_eq!(text(rx.try_recv().unwrap()), None);
        *local.lock().unwrap() = Some("copiado".into());
        b.on_format_data_request(req(ClipboardFormatId::CF_UNICODETEXT));
        assert_eq!(text(rx.try_recv().unwrap()).as_deref(), Some("copiado"));
        // Otro formato (p. ej. imagen): error.
        b.on_format_data_request(req(ClipboardFormatId::CF_BITMAP));
        assert_eq!(text(rx.try_recv().unwrap()), None);
    }

    #[test]
    fn lo_local_se_ofrece_al_estar_listo_y_la_lista_inicial_va_vacia() {
        let (mut b, mut rx, local) = backend();
        b.on_ready();
        assert!(rx.try_recv().is_err());
        *local.lock().unwrap() = Some("x".into());
        b.on_ready();
        assert!(matches!(
            rx.try_recv(),
            Ok(FromBackend::Msg(ClipboardMessage::SendInitiateCopy(f))) if f.len() == 1
        ));
        b.on_request_format_list();
        assert!(matches!(
            rx.try_recv(),
            Ok(FromBackend::Msg(ClipboardMessage::SendInitiateCopy(f))) if f.is_empty()
        ));
    }
}
