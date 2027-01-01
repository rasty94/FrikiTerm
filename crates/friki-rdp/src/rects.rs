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

/// Más rectángulos sueltos que esto ya no se comparan entre sí: el coste crecería al cuadrado, y
/// cuántos llegan lo decide el servidor.
const MAX_PENDING: usize = 256;

pub fn coalesce(rects: Vec<Rect>, merge: Merge) -> Vec<Rect> {
    let mut out = Vec::new();
    // shortcut: por encima de `MAX_PENDING` se agrupa por tandas, y si ni así bajan se manda la caja
    // de todos; un índice espacial si eso repinta de más.
    for chunk in rects.chunks(MAX_PENDING) {
        out.extend_from_slice(chunk);
        merge_pairs(&mut out, merge.factor());
        if out.len() > MAX_PENDING {
            break;
        }
    }
    if out.len() > merge.max_rects()
        && let Some(all) = rects.iter().copied().reduce(Rect::union)
    {
        return vec![all];
    }
    out
}

/// Funde parejas hasta que no quede ninguna, siempre la primera posible por orden.
fn merge_pairs(rects: &mut Vec<Rect>, factor: u64) {
    let fits = |a: Rect, b: Rect| a.union(b).area() * 100 <= (a.area() + b.area()) * factor;
    let mut i = 0;
    while i < rects.len() {
        let mut j = i + 1;
        while j < rects.len() {
            if fits(rects[i], rects[j]) {
                rects[i] = rects[i].union(rects[j]);
                rects.swap_remove(j);
                // Lo anterior a `i` ya estaba comprobado entre sí: solo puede casar con el nuevo.
                i = (0..i).find(|&k| fits(rects[k], rects[i])).unwrap_or(i);
                j = i + 1;
            } else {
                j += 1;
            }
        }
        i += 1;
    }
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

    /// La versión anterior (reinicia tras cada fusión), como referencia.
    fn naive(mut rects: Vec<Rect>, merge: Merge) -> Vec<Rect> {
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

    #[test]
    fn mismo_resultado_que_sin_limite_y_nada_sin_cubrir() {
        let mut seed = 1u64;
        let mut rnd = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) % n) as u16
        };
        for case in 0..400 {
            let n = if case % 20 == 0 { 700 } else { rnd(60) + 1 };
            let span = 40 + u64::from(rnd(900));
            let rs: Vec<Rect> = (0..n)
                .map(|_| r(rnd(span), rnd(span), rnd(30) + 1, rnd(30) + 1))
                .collect();
            for merge in [Merge::Light, Merge::Medium, Merge::Aggressive] {
                let got = coalesce(rs.clone(), merge);
                if rs.len() <= MAX_PENDING {
                    assert_eq!(got, naive(rs.clone(), merge), "caso {case}");
                }
                for a in &rs {
                    for (x, y) in
                        (a.x..a.x + a.w).flat_map(|x| (a.y..a.y + a.h).map(move |y| (x, y)))
                    {
                        assert!(
                            got.iter()
                                .any(|g| (g.x..g.x + g.w).contains(&x)
                                    && (g.y..g.y + g.h).contains(&y)),
                            "caso {case}: ({x},{y}) sin cubrir"
                        );
                    }
                }
            }
        }
    }

    /// Con la versión anterior estas dos entradas tardaban minutos.
    #[test]
    fn muchos_rectangulos_no_disparan_el_coste() {
        let mut v: Vec<Rect> = (0..32_000u16)
            .map(|i| r((i % 250) * 16, (i / 250) * 16, 1, 1))
            .collect();
        v.extend((0..2000).map(|k| r(4100, k * 2, 2, 2)));
        let start = std::time::Instant::now();
        assert_eq!(coalesce(v, Merge::Light).len(), 1);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}
