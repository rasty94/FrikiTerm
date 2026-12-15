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

impl Measures {
    /// Fracción del tiempo que se va en decodificar y pintar: coste por fotograma × fotogramas/s.
    pub fn busy(&self) -> f64 {
        self.frame_cost_ms * self.fps_out / 1000.0
    }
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
        let busy = m.busy();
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

    // --- Regresión con las series que dio el banco de redes (`tests/banco_redes.rs`; ver
    // docs/RDP-CALIDAD.md): (RTT de la sonda en ms, kbit/s) de cada segundo, tal cual salieron del
    // proxy simulado. No son medidas de redes reales.
    #[rustfmt::skip]
    const LAN: &[(u32, u32)] = &[
        (2, 0), (2, 1657), (10, 214), (10, 245), (10, 269), (16, 268), (16, 263), (21, 235),
        (21, 247), (24, 263), (24, 317), (25, 16268), (25, 16214), (25, 1607), (27, 335), (27, 281),
        (24, 298), (24, 284), (25, 301), (25, 324), (28, 302), (28, 318), (29, 313), (29, 297),
        (29, 240), (29, 319), (29, 327), (30, 339), (30, 256), (30, 204), (30, 225), (30, 260),
        (30, 240), (24, 265), (24, 252), (24, 228), (25, 15544), (25, 16222), (27, 1643), (27, 284),
        (28, 256), (28, 323), (28, 329), (28, 328), (29, 274), (29, 297), (30, 308), (30, 321),
        (30, 300), (30, 288), (30, 294), (23, 299), (23, 281), (20, 335), (20, 329), (23, 328),
        (23, 202), (25, 211), (27, 212), (27, 270), (26, 271), (26, 16135), (24, 15722), (24, 1709),
        (26, 326), (28, 305), (29, 282), (29, 246), (29, 304), (30, 335), (30, 322), (30, 296),
        (30, 282), (30, 301), (30, 324), (30, 302),
    ];
    #[rustfmt::skip]
    const WIFI: &[(u32, u32)] = &[
        (2, 5352), (2, 1651), (11, 214), (11, 245), (11, 269), (19, 268), (19, 263), (26, 235),
        (26, 247), (20, 263), (20, 315), (20, 16208), (27, 16101), (27, 1607), (32, 335), (32, 322),
        (34, 291), (36, 286), (28, 264), (28, 324), (32, 303), (32, 318), (36, 309), (36, 296),
        (36, 276), (32, 324), (32, 328), (34, 296), (34, 256), (34, 204), (37, 225), (37, 260),
        (38, 272), (39, 266), (39, 248), (39, 199), (39, 15549), (39, 16324), (39, 1647), (39, 284),
        (39, 294), (39, 284), (39, 329), (30, 328), (32, 274), (32, 297), (28, 311), (28, 321),
        (21, 300), (21, 328), (27, 293), (30, 261), (30, 281), (33, 335), (33, 328), (34, 328),
        (34, 202), (35, 211), (32, 244), (32, 269), (35, 237), (35, 16120), (45, 15701), (45, 1710),
        (43, 326), (43, 305), (43, 282), (43, 246), (43, 305), (42, 335), (42, 322), (42, 295),
        (42, 282), (41, 300), (41, 324), (41, 265),
    ];
    #[rustfmt::skip]
    const ADSL: &[(u32, u32)] = &[
        (1, 4371), (1, 1653), (13, 214), (13, 245), (13, 269), (37, 268), (37, 263), (50, 206),
        (50, 240), (38, 299), (38, 316), (38, 7367), (70, 7507), (70, 7638), (58, 2345), (58, 326),
        (67, 332), (73, 316), (80, 280), (80, 265), (82, 311), (82, 317), (64, 305), (64, 326),
        (64, 288), (45, 296), (45, 286), (59, 336), (59, 328), (59, 281), (47, 218), (47, 206),
        (59, 242), (62, 275), (62, 264), (62, 263), (55, 7567), (55, 7424), (82, 7408), (82, 3318),
        (73, 325), (73, 284), (73, 285), (77, 287), (64, 288), (64, 328), (45, 322), (45, 269),
        (55, 303), (55, 304), (45, 320), (51, 304), (51, 326), (62, 292), (62, 255), (56, 298),
        (56, 329), (45, 337), (45, 318), (57, 208), (68, 214), (68, 7587), (69, 7473), (69, 7531),
        (103, 3619), (89, 280), (90, 314), (90, 284), (90, 324), (93, 321), (93, 283), (69, 289),
        (69, 288), (73, 333), (73, 325), (81, 276),
    ];
    #[rustfmt::skip]
    const VPN: &[(u32, u32)] = &[
        (2, 0), (2, 1657), (18, 214), (18, 245), (18, 269), (51, 269), (51, 264), (55, 205),
        (55, 239), (47, 303), (47, 317), (47, 2922), (154, 2923), (154, 2915), (161, 3046), (161, 2957),
        (140, 1213), (133, 293), (100, 370), (100, 264), (105, 276), (105, 304), (76, 312), (76, 313),
        (76, 301), (57, 322), (57, 254), (68, 295), (68, 294), (68, 328), (58, 332), (58, 304),
        (64, 208), (68, 210), (68, 255), (68, 234), (119, 2896), (119, 2908), (126, 2992), (126, 2980),
        (126, 2987), (143, 2706), (143, 329), (110, 327), (100, 305), (100, 279), (86, 287), (86, 267),
        (70, 335), (70, 322), (70, 291), (89, 282), (89, 299), (65, 329), (65, 297), (71, 329),
        (71, 261), (75, 301), (75, 277), (71, 326), (60, 334), (60, 2823), (50, 3041), (50, 2820),
        (147, 2991), (180, 2984), (155, 2092), (155, 235), (155, 240), (140, 232), (140, 286), (104, 310),
        (104, 330), (73, 282), (73, 356), (76, 249),
    ];
    #[rustfmt::skip]
    const SATELITE: &[(u32, u32)] = &[
        (2, 3146), (2, 917), (5, 920), (5, 240), (5, 269), (4, 271), (4, 263), (18, 240),
        (18, 240), (51, 257), (51, 357), (51, 786), (153, 1086), (153, 918), (153, 1049), (278, 978),
        (359, 1031), (468, 1031), (468, 917), (563, 959), (460, 1108), (460, 987), (460, 1049), (463, 944),
        (463, 1039), (333, 995), (333, 947), (264, 511), (264, 245), (264, 358), (202, 334), (202, 287),
        (178, 261), (178, 204), (161, 259), (161, 233), (161, 917), (342, 855), (372, 983), (372, 1100),
        (372, 1047), (384, 901), (384, 1010), (384, 1047), (580, 972), (691, 1005), (650, 905), (650, 1050),
        (476, 1021), (476, 1046), (362, 907), (267, 1046), (267, 422), (208, 303), (208, 321), (159, 339),
        (159, 318), (114, 267), (96, 300), (96, 284), (105, 315), (105, 786), (105, 1077), (374, 985),
        (374, 917), (505, 1018), (589, 992), (692, 1163), (692, 916), (692, 1008), (836, 1033), (642, 962),
        (642, 956), (461, 993), (461, 1040), (323, 994),
    ];

    /// Pasa la serie por el regulador (el resto de medidas, de un escritorio tranquilo); devuelve
    /// el nivel tras cada segundo.
    fn simular(g: &mut Governor, serie: &[(u32, u32)]) -> Vec<Profile> {
        serie
            .iter()
            .map(|&(rtt, kbps)| {
                g.step(&m(f64::from(rtt), f64::from(kbps) * 125.0, 1.0, 9.0, 0));
                g.level()
            })
            .collect()
    }

    fn cambios(niveles: &[Profile]) -> usize {
        niveles.windows(2).filter(|w| w[0] != w[1]).count()
    }

    #[test]
    fn lan_y_wifi_se_quedan_en_alta_sin_oscilar() {
        for serie in [LAN, WIFI] {
            let n = simular(&mut Governor::new(Profile::High), serie);
            assert!(n.iter().all(|&p| p == Profile::High));
        }
    }

    #[test]
    fn adsl_no_baja_a_baja_desde_alta_y_recupera_desde_baja() {
        let n = simular(&mut Governor::new(Profile::High), ADSL);
        assert!(n.iter().all(|&p| p == Profile::High));
        // Tras una caída puntual (una ráfaga) vuelve a subir y no rebota.
        let n = simular(&mut Governor::new(Profile::Low), ADSL);
        assert_ne!(*n.last().unwrap(), Profile::Low);
        assert!(cambios(&n) <= 2, "{n:?}");
    }

    #[test]
    fn vpn_y_satelite_acaban_en_baja_rapido_y_sin_vuelta() {
        for serie in [VPN, SATELITE] {
            let n = simular(&mut Governor::new(Profile::High), serie);
            // Alta -> media -> baja en menos de 30 s, y ni una subida después.
            assert_eq!(cambios(&n[..30]), 2, "{n:?}");
            assert_eq!(n[29], Profile::Low);
            assert_eq!(cambios(&n[29..]), 0, "{n:?}");
        }
    }

    #[test]
    fn cambio_de_red_buena_a_mala_a_buena() {
        let mut g = Governor::new(Profile::High);
        let mut n = simular(&mut g, &WIFI[..50]);
        n.extend(simular(&mut g, &VPN[20..70]));
        assert_eq!(*n.last().unwrap(), Profile::Low);
        n.extend(simular(&mut g, &WIFI[..60]));
        // Vuelve la Wi-Fi: sube de uno en uno (10 calmas por nivel) hasta alta, sin rebotes.
        assert_eq!(*n.last().unwrap(), Profile::High);
        assert!(cambios(&n) <= 4, "{n:?}");
    }

    #[test]
    fn el_perfil_inicial_por_latencia_de_conexion_es_razonable() {
        let p = |ms| initial_profile(RdpQuality::Auto, None, Some(Duration::from_millis(ms)));
        assert_eq!(p(1), Profile::High); // LAN
        assert_eq!(p(15), Profile::High); // Wi-Fi
        assert_eq!(p(60), Profile::Medium); // ADSL/4G
        assert_eq!(p(160), Profile::Low); // VPN
        assert_eq!(p(450), Profile::Low); // satélite
    }
}
