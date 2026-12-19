//! Juego de caracteres de la sesión: el remoto habla `enc`; el emulador y el teclado, UTF-8.
//! El decodificador guarda estado, así que una secuencia multibyte partida entre dos lecturas
//! se completa en la siguiente.

use encoding_rs::{Decoder, EncoderResult, Encoding};

pub struct Charset {
    enc: &'static Encoding,
    dec: Decoder,
}

impl Charset {
    /// `None` para UTF-8: el camino de siempre, sin coste.
    pub fn new(enc: &'static Encoding) -> Option<Self> {
        (enc != encoding_rs::UTF_8).then(|| Self {
            enc,
            dec: enc.new_decoder_without_bom_handling(),
        })
    }

    /// Remoto → UTF-8. Lo malformado sale como U+FFFD.
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        let mut out = String::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            // Cada byte de entrada da como mucho 3 bytes UTF-8: con esa capacidad no hay `OutputFull`.
            out.reserve(3 * rest.len() + 4);
            let (_, read, _) = self.dec.decode_to_string(rest, &mut out, false);
            rest = &rest[read..];
        }
        out
    }

    /// UTF-8 → juego de caracteres; lo que no se puede representar sale como `?`. Lo que no es
    /// UTF-8 válido (teclas de `keymap` con bytes crudos) pasa tal cual.
    pub fn encode(&self, bytes: Vec<u8>) -> Vec<u8> {
        if bytes.is_ascii() {
            return bytes;
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return bytes;
        };
        let mut enc = self.enc.new_encoder();
        let mut out = Vec::with_capacity(text.len());
        let mut buf = vec![
            0;
            enc.max_buffer_length_from_utf8_without_replacement(text.len())
                .unwrap_or(text.len() * 4 + 8)
        ];
        let mut rest = text;
        loop {
            let (res, read, written) =
                enc.encode_from_utf8_without_replacement(rest, &mut buf, true);
            out.extend_from_slice(&buf[..written]);
            rest = &rest[read..];
            match res {
                EncoderResult::InputEmpty => return out,
                EncoderResult::Unmappable(_) => out.push(b'?'),
                EncoderResult::OutputFull => buf.resize(buf.len() * 2, 0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(label: &str) -> Charset {
        Charset::new(friki_core::config::encoding_for(label).unwrap()).unwrap()
    }

    #[test]
    fn utf8_no_necesita_conversion() {
        assert!(Charset::new(encoding_rs::UTF_8).is_none());
    }

    #[test]
    fn latin1_ida_y_vuelta() {
        let mut c = cs("iso-8859-1");
        let bytes = [0x63, 0x61, 0x66, 0xE9]; // "café" en Latin-1
        assert_eq!(c.decode(&bytes), "café");
        assert_eq!(c.encode("café".as_bytes().to_vec()), bytes);
    }

    #[test]
    fn shift_jis_ida_y_vuelta() {
        let mut c = cs("shift_jis");
        let sjis = [0x93, 0xFA, 0x96, 0x7B]; // "日本"
        assert_eq!(c.decode(&sjis), "日本");
        assert_eq!(c.encode("日本".as_bytes().to_vec()), sjis);
    }

    #[test]
    fn multibyte_partido_entre_dos_trozos() {
        let mut c = cs("shift_jis");
        // "日" es 0x93 0xFA: se parte entre dos lecturas.
        assert_eq!(c.decode(&[0x93]), "");
        assert_eq!(c.decode(&[0xFA, b'!']), "日!");
    }

    #[test]
    fn caracter_no_representable_sale_como_interrogacion() {
        let c = cs("iso-8859-1");
        // Un ideograma no existe en Latin-1 (WHATWG: iso-8859-1 es windows-1252).
        assert_eq!(c.encode("a日b".as_bytes().to_vec()), b"a?b");
    }

    #[test]
    fn terminal_pinta_latin1_y_convierte_el_pegado() {
        let mut t = crate::Terminal::new(2, 20, 0);
        t.set_encoding("iso-8859-1").unwrap();
        t.process(&[0x63, 0x61, 0x66, 0xE9]); // "café"
        let s = t.screen();
        assert_eq!(s.cells[3].text, "é");
        assert_eq!(t.encode_paste("ñ"), vec![0xF1]);
        assert_eq!(t.encode_paste("日"), b"?");
        assert_eq!(
            t.encode_key(crate::Key::Char('ñ'), crate::Modifiers::default()),
            vec![0xF1]
        );
        assert!(t.set_encoding("utf-16le").is_err());
    }

    #[test]
    fn utf16_y_replacement_se_rechazan() {
        assert!(friki_core::config::encoding_for("utf-16le").is_none());
        assert!(friki_core::config::encoding_for("replacement").is_none());
        assert!(friki_core::config::encoding_for("iso-2022-jp").is_none());
        assert!(friki_core::config::encoding_for("no-existe").is_none());
    }
}
