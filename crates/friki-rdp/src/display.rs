//! Tamaño del escritorio remoto al redimensionar la vista (MS-RDPEDISP, 2.2.2.2.1). Lógica pura.

/// Mínimo y máximo por dimensión que admite el canal Display Control.
pub const MIN_DIM: u32 = 200;
pub const MAX_DIM: u32 = 8192;

/// Tamaño que se puede pedir al servidor: cada dimensión entre 200 y 8192, el ancho par (el
/// protocolo rechaza los impares) y, si el servidor anunció `max_area` (píxeles por monitor), sin
/// pasarse de ella: se reduce la ventana entera conservando la proporción.
pub fn fit_size(width: u32, height: u32, max_area: Option<u64>) -> (u16, u16) {
    let (mut w, mut h) = (
        width.clamp(MIN_DIM, MAX_DIM),
        height.clamp(MIN_DIM, MAX_DIM),
    );
    if let Some(max) = max_area.filter(|m| *m > 0) {
        let area = u64::from(w) * u64::from(h);
        if area > max {
            let k = (max as f64 / area as f64).sqrt();
            w = ((f64::from(w) * k) as u32).clamp(MIN_DIM, MAX_DIM);
            h = ((f64::from(h) * k) as u32).clamp(MIN_DIM, MAX_DIM);
        }
    }
    // Tras el recorte el ancho puede quedar impar; bajar uno no sale del mínimo (200 es par).
    ((w & !1) as u16, h as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_ancho_impar_baja_a_par() {
        assert_eq!(fit_size(1001, 700, None), (1000, 700));
    }

    #[test]
    fn los_limites_del_protocolo() {
        assert_eq!(fit_size(10, 5, None), (200, 200));
        assert_eq!(fit_size(20_000, 9_000, None), (8192, 8192));
    }

    #[test]
    fn respeta_el_area_maxima_del_servidor() {
        // 1920x1080 = 2 073 600 px; con un tope de 1 000 000 se reduce conservando la proporción.
        let (w, h) = fit_size(1920, 1080, Some(1_000_000));
        assert!(u64::from(w) * u64::from(h) <= 1_000_000, "{w}x{h}");
        assert!(w % 2 == 0 && w >= 200 && h >= 200);
        assert!((f64::from(w) / f64::from(h) - 1920.0 / 1080.0).abs() < 0.02);
        // Sin tope útil (0) o ya dentro: no cambia.
        assert_eq!(fit_size(1920, 1080, Some(0)), (1920, 1080));
        assert_eq!(fit_size(1920, 1080, Some(4_000_000)), (1920, 1080));
    }
}
