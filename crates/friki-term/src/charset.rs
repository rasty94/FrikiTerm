//! Juego de caracteres de la sesión: el remoto habla `enc`; el emulador y el teclado, UTF-8.
//! El decodificador de `encoding_rs` guarda estado, así que una secuencia multibyte partida entre
//! dos lecturas se completa en la siguiente. CP437 no está en `encoding_rs`: va con su tabla
//! propia, que no tiene estado.

use encoding_rs::{Decoder, EncoderResult, Encoding};

/// CP437 (IBM PC) para 0x80–0xFF, en orden de byte. Los 0x00–0x7F son ASCII, controles incluidos.
/// Tabla de Unicode (MAPPINGS/VENDORS/MICSFT/PC/CP437.TXT).
#[rustfmt::skip]
const CP437_ALTO: [char; 128] = [
    // 0x80
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å',
    // 0x90
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '\u{20A7}', 'ƒ',
    // 0xA0
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '\u{2310}', '¬', '½', '¼', '¡', '«', '»',
    // 0xB0
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐',
    // 0xC0
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧',
    // 0xD0
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀',
    // 0xE0
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩',
    // 0xF0
    '≡', '±', '≥', '≤', '\u{2320}', '\u{2321}', '÷', '≈', '°', '\u{2219}', '·', '√', '\u{207F}', '²', '■', '\u{A0}',
];

/// Conversión interna: `encoding_rs` (con su decodificador con estado) o la tabla CP437.
enum Conversion {
    EncodingRs {
        enc: &'static Encoding,
        dec: Decoder,
    },
    Cp437,
}

pub struct Charset {
    conv: Conversion,
}

impl Charset {
    /// `None` para UTF-8: el camino de siempre, sin coste.
    pub fn new(enc: &'static Encoding) -> Option<Self> {
        (enc != encoding_rs::UTF_8).then(|| Self {
            conv: Conversion::EncodingRs {
                enc,
                dec: enc.new_decoder_without_bom_handling(),
            },
        })
    }

    /// Juego por etiqueta: CP437 (`cp437`, `ibm437`, `437`) o una de `encoding_rs`. `None` para
    /// UTF-8 y para etiquetas no válidas (`friki_core::config::charset_valido` distingue ambos).
    pub fn for_label(label: &str) -> Option<Self> {
        if friki_core::config::is_cp437(label) {
            return Some(Self {
                conv: Conversion::Cp437,
            });
        }
        friki_core::config::encoding_for(label).and_then(Self::new)
    }

    /// Remoto → UTF-8. Lo malformado sale como U+FFFD; CP437 no tiene bytes inválidos.
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        match &mut self.conv {
            Conversion::Cp437 => bytes.iter().map(|&b| cp437_a_unicode(b)).collect(),
            Conversion::EncodingRs { dec, .. } => {
                let mut out = String::new();
                let mut rest = bytes;
                while !rest.is_empty() {
                    // Cada byte de entrada da como mucho 3 bytes UTF-8: con esa capacidad no hay `OutputFull`.
                    out.reserve(3 * rest.len() + 4);
                    let (_, read, _) = dec.decode_to_string(rest, &mut out, false);
                    rest = &rest[read..];
                }
                out
            }
        }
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
        let codificacion = match &self.conv {
            Conversion::Cp437 => return text.chars().map(unicode_a_cp437).collect(),
            Conversion::EncodingRs { enc, .. } => *enc,
        };
        let mut enc = codificacion.new_encoder();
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

/// Byte CP437 → carácter. Los controles 0x00–0x1F salen como caracteres de control, no como glifos.
fn cp437_a_unicode(b: u8) -> char {
    if b < 0x80 {
        b as char
    } else {
        CP437_ALTO[usize::from(b - 0x80)]
    }
}

/// Carácter → byte CP437 por búsqueda inversa; lo que no tiene equivalente sale como `?`.
fn unicode_a_cp437(c: char) -> u8 {
    if c.is_ascii() {
        return c as u8;
    }
    CP437_ALTO
        .iter()
        .position(|&u| u == c)
        .map_or(b'?', |i| 0x80 + i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(label: &str) -> Charset {
        Charset::for_label(label).unwrap()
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

    #[test]
    fn cp437_tabla_ida_y_vuelta() {
        let mut c = cs("cp437");
        for b in 0..=255u8 {
            let texto = c.decode(&[b]);
            assert_eq!(texto.chars().count(), 1, "byte {b:#04X}");
            assert_eq!(c.encode(texto.into_bytes()), vec![b], "byte {b:#04X}");
        }
    }

    #[test]
    fn cp437_caracteres_conocidos() {
        let mut c = cs("cp437");
        assert_eq!(c.decode(&[0xB0, 0xC9, 0xE1, 0x81, 0xFE]), "░╔ßü■");
        assert_eq!(
            c.encode("░╔ßü■".as_bytes().to_vec()),
            [0xB0, 0xC9, 0xE1, 0x81, 0xFE]
        );
        // Los controles siguen siendo controles: 0x07 no es un glifo.
        assert_eq!(c.decode(&[0x07]), "\u{7}");
    }

    #[test]
    fn cp437_no_representable_sale_como_interrogacion() {
        let c = cs("cp437");
        // "日" y "€" no están en CP437; "ñ" sí (0xA4).
        assert_eq!(c.encode("a日€ñ".as_bytes().to_vec()), b"a??\xA4");
    }

    #[test]
    fn etiquetas_cp437_aceptadas() {
        for etiqueta in ["cp437", "ibm437", "437", "CP437", "Ibm437"] {
            assert!(friki_core::config::charset_valido(etiqueta), "{etiqueta}");
            assert!(Charset::for_label(etiqueta).is_some(), "{etiqueta}");
        }
        assert!(!friki_core::config::charset_valido("cp4370"));
        assert!(Charset::for_label("cp4370").is_none());
    }
}
