//! Cursor del servidor. IronRDP ya decodifica los punteros (color de 1 a 32 bits, máscaras AND/XOR,
//! punteros grandes de hasta 384×384) a RGBA sin premultiplicar (`PointerBitmapTarget::Accelerated`,
//! con los píxeles «invertidos» dibujados como tablero); aquí solo se les pone un identificador
//! para no reenviar la imagen cuando el servidor reutiliza uno de su caché.
//!
//! La posición que manda el servidor (`PointerPosition`) se ignora: una WebView no puede mover el
//! puntero del sistema y el ratón local ya manda la posición real.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ironrdp::graphics::pointer::DecodedPointer;

/// Cuántos punteros distintos se recuerdan; el servidor negocia una caché pequeña (25), esto da margen.
const MAX_KNOWN: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Pointer {
    /// Cursor normal del sistema.
    Default,
    /// Sin cursor.
    Hidden,
    /// Cursor con imagen. `rgba` (RGBA sin premultiplicar en base64) va solo la primera vez que
    /// se ve el `id`; después la interfaz lo reutiliza de su caché.
    Image {
        id: u32,
        width: u16,
        height: u16,
        hot_x: u16,
        hot_y: u16,
        rgba: Option<String>,
    },
}

#[derive(Default)]
pub struct Tracker {
    /// Dirección del `Arc` -> id. Se guarda el `Arc` para que la dirección no se reutilice.
    known: HashMap<usize, (u32, Arc<DecodedPointer>)>,
    next: u32,
}

impl Tracker {
    pub fn image(&mut self, p: Arc<DecodedPointer>) -> Pointer {
        // Sin píxeles (puntero invisible) o con un tamaño que no cuadra con los datos: sin cursor.
        let expected = usize::from(p.width) * usize::from(p.height) * 4;
        if p.width == 0 || p.height == 0 || p.bitmap_data.len() != expected {
            return Pointer::Hidden;
        }
        let key = Arc::as_ptr(&p) as usize;
        if let Some((id, _)) = self.known.get(&key) {
            return Self::make(*id, &p, false);
        }
        if self.known.len() >= MAX_KNOWN {
            self.known.clear();
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let out = Self::make(id, &p, true);
        self.known.insert(key, (id, p));
        out
    }

    fn make(id: u32, p: &DecodedPointer, with_data: bool) -> Pointer {
        Pointer::Image {
            id,
            width: p.width,
            height: p.height,
            // El hotspot nunca cae fuera de la imagen.
            hot_x: p.hotspot_x.min(p.width - 1),
            hot_y: p.hotspot_y.min(p.height - 1),
            rgba: with_data.then(|| STANDARD.encode(&p.bitmap_data)),
        }
    }
}

/// Dentro de un mismo PDU solo importa el último estado del cursor: un `Hidden`/`Default` seguido
/// de otro cambio se descarta (el servidor manda `Hidden` + imagen al reutilizar un puntero de la
/// caché). Las imágenes se conservan todas, porque cada una puede traer píxeles nuevos.
pub fn coalesce(list: Vec<Pointer>) -> Vec<Pointer> {
    let n = list.len();
    list.into_iter()
        .enumerate()
        .filter(|(i, p)| !(matches!(p, Pointer::Hidden | Pointer::Default) && i + 1 < n))
        .map(|(_, p)| p)
        .collect()
}

#[cfg(test)]
mod tests {
    use ironrdp::graphics::pointer::{DecodedPointer, PointerBitmapTarget};
    use ironrdp::pdu::pointer::{ColorPointerAttribute, PointerAttribute};

    use super::*;

    fn dp(w: u16, h: u16, hx: u16, hy: u16) -> Arc<DecodedPointer> {
        Arc::new(DecodedPointer {
            width: w,
            height: h,
            hotspot_x: hx,
            hotspot_y: hy,
            bitmap_data: vec![7; usize::from(w) * usize::from(h) * 4],
        })
    }

    #[test]
    fn la_imagen_va_una_vez_y_el_hotspot_se_acota() {
        let mut t = Tracker::default();
        let a = dp(2, 2, 1, 5); // hotspot fuera: se acota
        let first = t.image(a.clone());
        let again = t.image(a); // el mismo `Arc`, como una entrada de la caché
        let other = t.image(dp(2, 2, 0, 0));
        let Pointer::Image {
            id,
            hot_x,
            hot_y,
            rgba,
            ..
        } = first
        else {
            panic!("{first:?}")
        };
        assert_eq!((hot_x, hot_y), (1, 1));
        assert_eq!(STANDARD.decode(rgba.unwrap()).unwrap(), vec![7; 16]);
        assert!(matches!(again, Pointer::Image { id: i, rgba: None, .. } if i == id));
        assert!(matches!(other, Pointer::Image { id: i, rgba: Some(_), .. } if i != id));
    }

    #[test]
    fn puntero_vacio_o_incoherente_es_oculto() {
        let mut t = Tracker::default();
        assert_eq!(
            t.image(Arc::new(DecodedPointer::new_invisible())),
            Pointer::Hidden
        );
        let mut mal = DecodedPointer::new_invisible();
        mal.width = 2;
        mal.height = 2;
        assert_eq!(t.image(Arc::new(mal)), Pointer::Hidden);
    }

    #[test]
    fn la_cache_se_vacia_al_llenarse() {
        let mut t = Tracker::default();
        for _ in 0..=MAX_KNOWN {
            t.image(dp(1, 1, 0, 0));
        }
        assert!(t.known.len() <= MAX_KNOWN);
    }

    #[test]
    fn coalesce_quita_el_oculto_previo_a_la_imagen() {
        let img = Pointer::Image {
            id: 1,
            width: 1,
            height: 1,
            hot_x: 0,
            hot_y: 0,
            rgba: None,
        };
        assert_eq!(
            coalesce(vec![Pointer::Hidden, img.clone()]),
            vec![img.clone()]
        );
        assert_eq!(
            coalesce(vec![img.clone(), Pointer::Hidden]),
            vec![img, Pointer::Hidden]
        );
    }

    /// Puntero «nuevo» de 2×2 a mano: 32 bpp (BGRA) y máscara AND de 1 bit con filas alineadas a 16 bits.
    /// Se comprueba lo que IronRDP produce para la interfaz (RGBA sin premultiplicar) y el hotspot.
    #[test]
    fn color_32_bpp_a_rgba_con_hotspot() {
        // Filas de abajo arriba (DIB). Fila inferior: rojo opaco, verde opaco; superior: azul opaco, blanco semitransparente.
        let xor = vec![
            0, 0, 255, 255, /* rojo BGRA */ 0, 255, 0, 255, /* verde */
            255, 0, 0, 255, /* azul */ 255, 255, 255, 128, /* blanco a 50 % */
        ];
        let and = vec![0, 0, 0, 0]; // 2 filas × 2 bytes: todo copia el XOR
        let attr = PointerAttribute {
            xor_bpp: 32,
            color_pointer: ColorPointerAttribute {
                cache_index: 0,
                hot_spot: ironrdp::pdu::pointer::Point16 { x: 1, y: 0 },
                width: 2,
                height: 2,
                xor_mask: &xor,
                and_mask: &and,
            },
        };
        let d = DecodedPointer::decode_pointer_attribute(&attr, PointerBitmapTarget::Accelerated)
            .unwrap();
        assert_eq!((d.width, d.height, d.hotspot_x, d.hotspot_y), (2, 2, 1, 0));
        assert_eq!(
            d.bitmap_data,
            vec![
                0, 0, 255, 255, 255, 255, 255, 128, // fila superior: azul, blanco 50 %
                255, 0, 0, 255, 0, 255, 0, 255, // inferior: rojo, verde
            ]
        );
    }

    /// Monocromo (1 bpp, filas de arriba abajo): AND=0 copia el XOR; AND=1 con XOR negro es
    /// transparente; AND=1 con XOR blanco es «invertido» (con `Accelerated`, un tablero).
    #[test]
    fn monocromo_and_xor() {
        // 2×2, filas de 2 bytes (alineadas a 16 bits), el bit alto es el píxel izquierdo.
        // Fila 0: AND 0,1 / XOR 1,0 -> blanco opaco, transparente.
        // Fila 1: AND 1,0 / XOR 1,0 -> invertido (negro del tablero en (1,0)), negro opaco.
        let and = vec![0b0100_0000, 0, 0b1000_0000, 0];
        let xor = vec![0b1000_0000, 0, 0b1000_0000, 0];
        let attr = PointerAttribute {
            xor_bpp: 1,
            color_pointer: ColorPointerAttribute {
                cache_index: 0,
                hot_spot: ironrdp::pdu::pointer::Point16 { x: 0, y: 1 },
                width: 2,
                height: 2,
                xor_mask: &xor,
                and_mask: &and,
            },
        };
        let d = DecodedPointer::decode_pointer_attribute(&attr, PointerBitmapTarget::Accelerated)
            .unwrap();
        assert_eq!((d.hotspot_x, d.hotspot_y), (0, 1));
        assert_eq!(
            d.bitmap_data,
            vec![255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 255]
        );
    }
}
