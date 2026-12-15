//! Rendimiento: perfiles fijos y modo automático. Todo es lógica pura (sin E/S ni relojes) para
//! poder probarla con medidas inventadas.
//!
//! Hay dos tipos de ajuste:
//! - **Al conectar** (`Negotiation`): profundidad de color, RemoteFX, adornos del escritorio. No
//!   cambian hasta reconectar.
//! - **En caliente** (`Tuning`): tope de fotogramas por segundo y agrupado de rectángulos.

use std::time::Duration;

use friki_core::config::RdpQuality;

use crate::rects::Merge;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Low,
    Medium,
    High,
}

/// Lo que se negocia con el servidor al conectar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Negotiation {
    /// 16 o 32 bits por píxel.
    pub color_depth: u32,
    pub remotefx: bool,
    /// `PerformanceFlags` de RDP (bits "desactivar fondo, animaciones, temas…").
    pub perf_flags: u32,
}

/// Lo que se aplica en caliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    pub fps: u32,
    pub merge: Merge,
}

const NO_WALLPAPER: u32 = 0x1;
const NO_FULLWINDOWDRAG: u32 = 0x2;
const NO_MENUANIMATIONS: u32 = 0x4;
const NO_THEMING: u32 = 0x8;
const NO_CURSOR_SHADOW: u32 = 0x20;
const NO_CURSORSETTINGS: u32 = 0x40;

impl Profile {
    pub fn negotiation(self) -> Negotiation {
        match self {
            Profile::High => Negotiation {
                color_depth: 32,
                remotefx: true,
                perf_flags: 0,
            },
            Profile::Medium => Negotiation {
                color_depth: 16,
                remotefx: true,
                perf_flags: NO_WALLPAPER | NO_FULLWINDOWDRAG | NO_MENUANIMATIONS,
            },
            Profile::Low => Negotiation {
                color_depth: 16,
                remotefx: false,
                perf_flags: NO_WALLPAPER
                    | NO_FULLWINDOWDRAG
                    | NO_MENUANIMATIONS
                    | NO_THEMING
                    | NO_CURSOR_SHADOW
                    | NO_CURSORSETTINGS,
            },
        }
    }

    pub fn tuning(self) -> Tuning {
        match self {
            Profile::High => Tuning {
                fps: 60,
                merge: Merge::Light,
            },
            Profile::Medium => Tuning {
                fps: 30,
                merge: Merge::Medium,
            },
            Profile::Low => Tuning {
                fps: 15,
                merge: Merge::Aggressive,
            },
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Profile::High => "high",
            Profile::Medium => "medium",
            Profile::Low => "low",
        }
    }

    /// Para recordar el perfil en la sesión guardada.
    pub fn as_quality(self) -> RdpQuality {
        match self {
            Profile::High => RdpQuality::High,
            Profile::Medium => RdpQuality::Medium,
            Profile::Low => RdpQuality::Low,
        }
    }

    fn from_quality(q: RdpQuality) -> Option<Profile> {
        match q {
            RdpQuality::Auto => None,
            RdpQuality::Low => Some(Profile::Low),
            RdpQuality::Medium => Some(Profile::Medium),
            RdpQuality::High => Some(Profile::High),
        }
    }

    fn down(self) -> Profile {
        match self {
            Profile::High => Profile::Medium,
            _ => Profile::Low,
        }
    }

    fn up(self) -> Profile {
        match self {
            Profile::Low => Profile::Medium,
            _ => Profile::High,
        }
    }
}

/// Perfil con el que se negocia. Uno fijo manda siempre; en `auto`, primero el último recordado
/// para el host y, si no hay, la latencia de conexión TCP medida al arrancar.
pub fn initial_profile(
    quality: RdpQuality,
    last: Option<RdpQuality>,
    connect_rtt: Option<Duration>,
) -> Profile {
    if let Some(p) = Profile::from_quality(quality) {
        return p;
    }
    if let Some(p) = last.and_then(Profile::from_quality) {
        return p;
    }
    match connect_rtt {
        Some(d) if d < Duration::from_millis(40) => Profile::High,
        Some(d) if d < Duration::from_millis(120) => Profile::Medium,
        Some(_) => Profile::Low,
        None => Profile::Medium,
    }
}

/// Medidas de la última ventana (≈ 1 s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measures {
    /// Latencia aproximada (milisegundos); `None` mientras no hay muestra.
    pub rtt_ms: Option<f64>,
    pub bytes_per_sec: f64,
    /// Coste medio por fotograma enviado: decodificar + copiar + (lo que reporte la UI) pintar.
    pub frame_cost_ms: f64,
    /// Fotogramas enviados por segundo.
    pub fps_out: f64,
    /// Fotogramas enviados que la UI aún no ha confirmado.
    pub lag_frames: u32,
}

const RTT_STRESS_MS: f64 = 120.0;
const RTT_CALM_MS: f64 = 60.0;
const BPS_STRESS: f64 = 2_500_000.0;
const BPS_CALM: f64 = 1_000_000.0;
const LAG_STRESS: u32 = 3;
const LAG_CALM: u32 = 1;
const BUSY_STRESS: f64 = 0.5;
const BUSY_CALM: f64 = 0.25;
/// Muestras seguidas de estrés para bajar un nivel, y de calma para subirlo. La asimetría
/// (3 frente a 10) es la histéresis: bajar rápido, subir despacio, sin oscilar.
const DEGRADE_AFTER: u32 = 3;
const RECOVER_AFTER: u32 = 10;

/// Regulador del modo `auto`: decide el nivel en caliente a partir de las medidas.
#[derive(Debug, Clone)]
pub struct Governor {
    level: Profile,
    stress: u32,
    calm: u32,
}

impl Governor {
    pub fn new(start: Profile) -> Self {
        Self {
            level: start,
            stress: 0,
            calm: 0,
        }
    }

    pub fn level(&self) -> Profile {
        self.level
    }

    /// Una muestra de medidas -> el ajuste en caliente que toca ahora.
    pub fn step(&mut self, m: &Measures) -> Tuning {
        let busy = m.frame_cost_ms * m.fps_out / 1000.0;
        let rtt = m.rtt_ms.unwrap_or(0.0);
        let stressed = rtt > RTT_STRESS_MS
            || m.bytes_per_sec > BPS_STRESS
            || m.lag_frames > LAG_STRESS
            || busy > BUSY_STRESS;
        let calm = rtt < RTT_CALM_MS
            && m.bytes_per_sec < BPS_CALM
            && m.lag_frames <= LAG_CALM
            && busy < BUSY_CALM;
        if stressed {
            self.stress += 1;
            self.calm = 0;
        } else if calm {
            self.calm += 1;
            self.stress = 0;
        } else {
            // Zona intermedia: ni baja ni sube, y se empieza a contar de nuevo.
            self.stress = 0;
            self.calm = 0;
        }
        if self.stress >= DEGRADE_AFTER {
            self.level = self.level.down();
            self.stress = 0;
        } else if self.calm >= RECOVER_AFTER {
            self.level = self.level.up();
            self.calm = 0;
        }
        self.level.tuning()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(rtt: f64, bps: f64, cost: f64, fps: f64, lag: u32) -> Measures {
        Measures {
            rtt_ms: Some(rtt),
            bytes_per_sec: bps,
            frame_cost_ms: cost,
            fps_out: fps,
            lag_frames: lag,
        }
    }

    const CALM: fn() -> Measures = || m(20.0, 100_000.0, 2.0, 20.0, 0);
    const BAD: fn() -> Measures = || m(300.0, 100_000.0, 2.0, 20.0, 0);

    #[test]
    fn perfil_fijo_ignora_lo_recordado_y_lo_medido() {
        let p = initial_profile(
            RdpQuality::Low,
            Some(RdpQuality::High),
            Some(Duration::from_millis(1)),
        );
        assert_eq!(p, Profile::Low);
    }

    #[test]
    fn auto_prefiere_lo_recordado_y_si_no_la_medida() {
        let rtt = |ms| Some(Duration::from_millis(ms));
        assert_eq!(
            initial_profile(RdpQuality::Auto, Some(RdpQuality::Low), rtt(1)),
            Profile::Low
        );
        // `auto` guardado como último valor no cuenta: no es un perfil.
        assert_eq!(
            initial_profile(RdpQuality::Auto, Some(RdpQuality::Auto), rtt(10)),
            Profile::High
        );
        assert_eq!(
            initial_profile(RdpQuality::Auto, None, rtt(80)),
            Profile::Medium
        );
        assert_eq!(
            initial_profile(RdpQuality::Auto, None, rtt(200)),
            Profile::Low
        );
        assert_eq!(
            initial_profile(RdpQuality::Auto, None, None),
            Profile::Medium
        );
    }

    #[test]
    fn baja_tras_tres_muestras_malas_no_antes() {
        let mut g = Governor::new(Profile::High);
        assert_eq!(g.step(&BAD()).fps, 60);
        assert_eq!(g.step(&BAD()).fps, 60);
        assert_eq!(g.step(&BAD()).fps, 30);
        assert_eq!(g.level(), Profile::Medium);
    }

    #[test]
    fn una_muestra_buena_en_medio_reinicia_la_cuenta() {
        let mut g = Governor::new(Profile::High);
        for _ in 0..2 {
            g.step(&BAD());
        }
        g.step(&CALM());
        g.step(&BAD());
        g.step(&BAD());
        assert_eq!(g.level(), Profile::High);
    }

    #[test]
    fn sube_despacio_y_la_zona_intermedia_no_mueve() {
        let mut g = Governor::new(Profile::Low);
        for _ in 0..9 {
            g.step(&CALM());
        }
        assert_eq!(g.level(), Profile::Low);
        g.step(&CALM());
        assert_eq!(g.level(), Profile::Medium);
        // 90 ms de latencia: ni estrés ni calma. Nunca cambia, por larga que sea la racha.
        for _ in 0..50 {
            g.step(&m(90.0, 100_000.0, 2.0, 20.0, 0));
        }
        assert_eq!(g.level(), Profile::Medium);
    }

    #[test]
    fn no_oscila_con_medidas_en_el_borde() {
        // Alterna estrés y calma cada muestra: ninguna racha llega al umbral.
        let mut g = Governor::new(Profile::Medium);
        for i in 0..100 {
            g.step(&if i % 2 == 0 { BAD() } else { CALM() });
        }
        assert_eq!(g.level(), Profile::Medium);
    }

    #[test]
    fn cada_causa_de_estres_cuenta() {
        for bad in [
            m(20.0, 4_000_000.0, 2.0, 20.0, 0), // ancho de banda
            m(20.0, 100_000.0, 2.0, 20.0, 5),   // la UI va por detrás
            m(20.0, 100_000.0, 40.0, 20.0, 0),  // 40 ms * 20 fps = 80 % ocupado
        ] {
            let mut g = Governor::new(Profile::High);
            for _ in 0..3 {
                g.step(&bad);
            }
            assert_eq!(g.level(), Profile::Medium, "{bad:?}");
        }
    }

    #[test]
    fn no_se_sale_de_los_extremos() {
        let mut g = Governor::new(Profile::Low);
        for _ in 0..30 {
            g.step(&BAD());
        }
        assert_eq!(g.level(), Profile::Low);
        let mut g = Governor::new(Profile::High);
        for _ in 0..30 {
            g.step(&CALM());
        }
        assert_eq!(g.level(), Profile::High);
    }

    #[test]
    fn los_perfiles_van_de_menos_a_mas() {
        assert!(Profile::Low.tuning().fps < Profile::Medium.tuning().fps);
        assert!(Profile::Medium.tuning().fps < Profile::High.tuning().fps);
        assert!(Profile::High.negotiation().remotefx && !Profile::Low.negotiation().remotefx);
        assert_eq!(Profile::High.negotiation().color_depth, 32);
        assert_eq!(Profile::Low.negotiation().color_depth, 16);
    }
}
