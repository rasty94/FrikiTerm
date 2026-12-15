//! Rectángulos que cambian: agrupado antes de enviarlos a la WebView y codificado binario.
//!
//! Formato de un lote (todo little-endian): `u16 n` y, por rectángulo, `u16 x, y, w, h` seguido de
//! `w*h*4` bytes RGBA con las filas compactadas (sin relleno de `stride`). El alfa va a 255.

/// Rectángulo en píxeles (esquina y tamaño; a diferencia de `InclusiveRectangle`, `w`/`h` son tamaños).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    fn area(self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    fn right(self) -> u32 {
        u32::from(self.x) + u32::from(self.w)
    }

    fn bottom(self) -> u32 {
        u32::from(self.y) + u32::from(self.h)
    }

    pub fn union(self, o: Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        // Los extremos caben en u16 porque salen de rectángulos que ya cabían.
        let w = u16::try_from(self.right().max(o.right()) - u32::from(x)).unwrap_or(u16::MAX);
        let h = u16::try_from(self.bottom().max(o.bottom()) - u32::from(y)).unwrap_or(u16::MAX);
        Rect { x, y, w, h }
    }

    /// Recorta al área `width` x `height`; `None` si queda vacío.
    pub fn clip(self, width: u16, height: u16) -> Option<Rect> {
        if self.x >= width || self.y >= height {
            return None;
        }
        let w = u16::try_from(self.right().min(u32::from(width)) - u32::from(self.x)).ok()?;
        let h = u16::try_from(self.bottom().min(u32::from(height)) - u32::from(self.y)).ok()?;
        (w > 0 && h > 0).then_some(Rect {
            x: self.x,
            y: self.y,
            w,
            h,
        })
    }
}

/// Cuánto se agrupa. Más agrupado = menos mensajes y más píxeles repetidos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merge {
    Light,
    Medium,
    Aggressive,
}

impl Merge {
    /// Dos rectángulos se fusionan si el área de su unión no pasa de `factor` veces la suma.
    fn factor(self) -> u64 {
        match self {
            Merge::Light => 125,
            Merge::Medium => 150,
            Merge::Aggressive => 300,
        }
    }

    /// Por encima de este número todo se funde en un solo rectángulo.
    fn max_rects(self) -> usize {
        match self {
            Merge::Light => 32,
            Merge::Medium => 12,
            Merge::Aggressive => 3,
        }
    }
}

pub fn coalesce(mut rects: Vec<Rect>, merge: Merge) -> Vec<Rect> {
    'again: loop {
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let u = rects[i].union(rects[j]);
                if u.area() * 100 <= (rects[i].area() + rects[j].area()) * merge.factor() {
                    rects[i] = u;
                    rects.swap_remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    if rects.len() > merge.max_rects()
        && let Some(all) = rects.iter().copied().reduce(Rect::union)
    {
        return vec![all];
    }
    rects
}

/// Lote binario con los píxeles de `rects`. `data` es la imagen RGBA completa con `stride` bytes por fila.
/// Los rectángulos deben caber en la imagen (se recortan antes con `Rect::clip`).
pub fn encode_batch(data: &[u8], stride: usize, rects: &[Rect]) -> Vec<u8> {
    let total: usize = rects
        .iter()
        .map(|r| 8 + r.w as usize * r.h as usize * 4)
        .sum();
    let mut out = Vec::with_capacity(2 + total);
    out.extend_from_slice(&u16::try_from(rects.len()).unwrap_or(u16::MAX).to_le_bytes());
    for r in rects {
        for v in [r.x, r.y, r.w, r.h] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let row = r.w as usize * 4;
        for y in 0..r.h as usize {
            let start = (r.y as usize + y) * stride + r.x as usize * 4;
            let at = out.len();
            out.extend_from_slice(&data[start..start + row]);
            // El canvas descarta lo que tenga alfa 0: el servidor no usa el alfa.
            for px in out[at..].as_chunks_mut::<4>().0 {
                px[3] = 0xFF;
            }
        }
    }
    out
}

/// Marca de "cambio de tamaño" en el campo de número de rectángulos de un lote.
pub const RESIZE_MARK: u16 = u16::MAX;

/// Mensaje por el mismo canal que los lotes: el escritorio pasa a medir `w` x `h` (los lotes
/// siguientes ya son de ese tamaño). Va por ahí y no por los eventos para que nunca se adelante
/// ni se retrase respecto a los fotogramas: son canales distintos y no se ordenan entre sí.
pub fn encode_resize(w: u16, h: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(6);
    for v in [RESIZE_MARK, w, h] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_mensaje_de_tamano_lleva_la_marca_y_las_medidas() {
        assert_eq!(
            encode_resize(1280, 720),
            [0xFF, 0xFF, 0x00, 0x05, 0xD0, 0x02]
        );
    }

    fn r(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn solapados_se_funden() {
        let got = coalesce(vec![r(0, 0, 10, 10), r(5, 5, 10, 10)], Merge::Light);
        assert_eq!(got, vec![r(0, 0, 15, 15)]);
    }

    #[test]
    fn la_distancia_decide_segun_el_agrupado() {
        // Unión 50x10 = 500 px frente a 200 px de suma: 2,5 veces.
        let rs = vec![r(0, 0, 10, 10), r(40, 0, 10, 10)];
        assert_eq!(coalesce(rs.clone(), Merge::Light).len(), 2);
        assert_eq!(coalesce(rs.clone(), Merge::Medium).len(), 2);
        assert_eq!(coalesce(rs, Merge::Aggressive), vec![r(0, 0, 50, 10)]);
        // Muy lejos no se funden ni así.
        let lejos = vec![r(0, 0, 10, 10), r(100, 0, 10, 10)];
        assert_eq!(coalesce(lejos, Merge::Aggressive).len(), 2);
    }

    #[test]
    fn demasiados_rectangulos_se_funden_en_uno() {
        let rs: Vec<Rect> = (0..5).map(|i| r(i * 200, i * 100, 4, 4)).collect();
        assert_eq!(coalesce(rs, Merge::Aggressive), vec![r(0, 0, 804, 404)]);
    }

    #[test]
    fn recorte() {
        assert_eq!(r(90, 90, 20, 20).clip(100, 100), Some(r(90, 90, 10, 10)));
        assert_eq!(r(100, 0, 5, 5).clip(100, 100), None);
    }

    #[test]
    fn codifica_filas_compactas_y_alfa() {
        // Imagen 4x2, stride 16; rectángulo (1,1) de 2x1.
        let mut img = vec![0u8; 32];
        for (i, b) in img.iter_mut().enumerate() {
            *b = i as u8;
        }
        let out = encode_batch(&img, 16, &[r(1, 1, 2, 1)]);
        assert_eq!(&out[..2], &[1, 0]);
        assert_eq!(&out[2..10], &[1, 0, 1, 0, 2, 0, 1, 0]);
        // Fila 1, columna 1: bytes 20..28 con el alfa (índices 3 y 7) a 255.
        assert_eq!(&out[10..], &[20, 21, 22, 255, 24, 25, 26, 255]);
    }
}
