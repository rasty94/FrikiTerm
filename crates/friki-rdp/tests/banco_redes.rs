//! Banco de redes simuladas para calibrar el regulador del modo `auto` (`quality.rs`).
//!
//! Un proxy TCP en proceso se interpone entre el cliente y un `ironrdp-server` de pruebas con
//! carga de pantalla realista (texto que cambia a ritmo constante, eco de teclas y ráfagas de
//! «vídeo» a pantalla casi completa). El proxy impone latencia por sentido, ancho de banda (cola
//! con contrapresión), fluctuación con semilla fija y cambios de red a mitad de sesión.
//!
//! **Es una simulación**: loopback más retardos artificiales. No dice nada de redes reales
//! (sin pérdidas, sin reordenación, sin el comportamiento de TCP de un camino largo).
//!
//! Las pruebas son lentas (minutos, en tiempo real) y van con `#[ignore]`:
//!
//! ```text
//! cargo test -p friki-rdp --test banco_redes --release -- --ignored --nocapture
//! ```
//!
//! Imprimen la tabla de resultados y dejan un CSV por escenario en `FRIKI_RDP_BANCO_OUT`
//! (por defecto, el directorio temporal del sistema).

use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use friki_core::config::RdpQuality;
use friki_rdp::{CertAsker, CertDecision, Event, Input, Params};
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, MouseEvent, PixelFormat,
    RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerInputHandler, TlsIdentityCtx,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;
use zeroize::Zeroizing;

const USER: &str = "frikiuser";
const PASS: &str = "s3cr3to-de-prueba";
const W: u16 = 1024;
const H: u16 = 768;

// ---------------------------------------------------------------------------------------------
// Generador pseudoaleatorio con semilla fija (xorshift64): mismo escenario, misma fluctuación.
// ---------------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniforme en `[a, b]`.
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

// ---------------------------------------------------------------------------------------------
// Proxy con latencia, ancho de banda y fluctuación.
// ---------------------------------------------------------------------------------------------

/// Condiciones de la red, por sentido.
#[derive(Clone, Copy, Debug)]
struct Red {
    /// Retardo de ida (la mitad del RTT), mínimo y máximo en ms; el jitter es uniforme entre ambos.
    ida_ms: (f64, f64),
    /// Ancho de banda por sentido, en bits por segundo.
    bps: f64,
}

#[derive(Clone, Copy, Debug)]
struct Fase {
    dur_s: f64,
    red: Red,
}

const fn red(rtt_min: f64, rtt_max: f64, mbit: f64) -> Red {
    Red {
        ida_ms: (rtt_min / 2.0, rtt_max / 2.0),
        bps: mbit * 1e6,
    }
}

/// Bytes por lectura: la granularidad con la que se reparte el ancho de banda.
const CHUNK: usize = 4096;
/// Trozos que caben en la cola del enlace (contrapresión hacia el emisor, como un búfer de router).
const COLA: usize = 8;

/// Una dirección: lee de `src`, retrasa cada trozo según la red vigente y lo escribe en `dst`.
async fn bombear(
    mut src: tokio::net::tcp::OwnedReadHalf,
    mut dst: tokio::net::tcp::OwnedWriteHalf,
    red: Arc<Mutex<Red>>,
    semilla: u64,
) {
    let (tx, mut rx) = mpsc::channel::<(Instant, Vec<u8>)>(COLA);
    let lector = async move {
        let mut rng = Rng(semilla);
        let mut libre = Instant::now();
        let mut ultimo = Instant::now();
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = match src.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let r = *red.lock().unwrap();
            libre = libre.max(Instant::now()) + Duration::from_secs_f64(n as f64 * 8.0 / r.bps);
            let ida = Duration::from_secs_f64(rng.range(r.ida_ms.0, r.ida_ms.1) / 1000.0);
            // Un enlace no reordena: la entrega es monótona aunque el jitter diga otra cosa.
            ultimo = ultimo.max(libre + ida);
            if tx.send((ultimo, buf[..n].to_vec())).await.is_err() {
                break;
            }
        }
    };
    let escritor = async move {
        while let Some((cuando, datos)) = rx.recv().await {
            tokio::time::sleep_until(cuando).await;
            if dst.write_all(&datos).await.is_err() {
                break;
            }
        }
        let _ = dst.shutdown().await;
    };
    tokio::join!(lector, escritor);
}

/// Proxy de una sola conexión. Las fases empiezan a contar cuando se avisa por `go`.
async fn proxy(listener: TcpListener, destino: SocketAddr, fases: Vec<Fase>, go: Arc<Notify>) {
    let red = Arc::new(Mutex::new(fases[0].red));
    let r2 = red.clone();
    tokio::spawn(async move {
        go.notified().await;
        for f in fases {
            *r2.lock().unwrap() = f.red;
            tokio::time::sleep(Duration::from_secs_f64(f.dur_s)).await;
        }
    });
    let Ok((cliente, _)) = listener.accept().await else {
        return;
    };
    let Ok(servidor) = TcpStream::connect(destino).await else {
        return;
    };
    cliente.set_nodelay(true).ok();
    servidor.set_nodelay(true).ok();
    let (cr, cw) = cliente.into_split();
    let (sr, sw) = servidor.into_split();
    tokio::join!(
        bombear(cr, sw, red.clone(), 0x5EED_0001),
        bombear(sr, cw, red, 0x5EED_0002),
    );
}

// ---------------------------------------------------------------------------------------------
// Servidor de pruebas con carga de pantalla.
// ---------------------------------------------------------------------------------------------

/// Milisegundos que tarda el servidor en «pintar» el eco de una tecla (render de la aplicación).
const RENDER_MS: u64 = 25;
/// Cambios de texto por segundo (ruido de fondo: reloj, cursor, indicadores).
const AMBIENTE_HZ: f64 = 8.0;
/// Ráfaga de pantalla grande («vídeo»): empieza en `BURST_INICIO`, dura `BURST_DUR`, se repite.
const BURST_INICIO: f64 = 10.0;
const BURST_DUR: f64 = 2.0;
const BURST_CADA: f64 = 25.0;
const BURST_HZ: f64 = 12.0;

type Teclas = Arc<Mutex<Option<mpsc::UnboundedSender<()>>>>;

#[derive(Clone, Default)]
struct Handler {
    teclas: Teclas,
}

impl RdpServerInputHandler for Handler {
    fn keyboard(&mut self, event: KeyboardEvent) {
        if let KeyboardEvent::Pressed { .. } = event
            && let Some(tx) = self.teclas.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
    }
    fn mouse(&mut self, _: MouseEvent) {}
}

fn trozo(x: u16, y: u16, w: u16, h: u16, f: u32) -> DisplayUpdate {
    // Degradado que se desplaza con el fotograma: se comprime algo, no es ruido blanco.
    let mut data = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
    for j in 0..h {
        for i in 0..w {
            let (i, j) = (u32::from(i), u32::from(j));
            data.extend_from_slice(&[
                ((i * 2 + f * 7) & 0xFF) as u8,
                ((j * 3 + f * 5) & 0xFF) as u8,
                (((i ^ j) + f) & 0xFF) as u8,
                255,
            ]);
        }
    }
    DisplayUpdate::Bitmap(BitmapUpdate {
        x,
        y,
        width: NonZeroU16::new(w).unwrap(),
        height: NonZeroU16::new(h).unwrap(),
        format: PixelFormat::BgrA32,
        data: data.into(),
        stride: NonZeroUsize::new(usize::from(w) * 4).unwrap(),
    })
}

struct Updates {
    inicio: Instant,
    enviado_todo: bool,
    teclas: mpsc::UnboundedReceiver<()>,
    pendientes: std::collections::VecDeque<Instant>,
    sig_ambiente: Instant,
    sig_burst: Instant,
    frame: u32,
    rng: Rng,
}

impl Updates {
    /// Instante del próximo fotograma de ráfaga (o `None` si no toca).
    fn burst_en_curso(&self, ahora: Instant) -> bool {
        let t = ahora.duration_since(self.inicio).as_secs_f64();
        t >= BURST_INICIO && (t - BURST_INICIO) % BURST_CADA < BURST_DUR
    }
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> ironrdp_server::ServerResult<Option<DisplayUpdate>> {
        if !self.enviado_todo {
            self.enviado_todo = true;
            return Ok(Some(trozo(0, 0, W, H, 0)));
        }
        loop {
            let ahora = Instant::now();
            let en_burst = self.burst_en_curso(ahora);
            let mut due = self.sig_ambiente;
            if let Some(&k) = self.pendientes.front() {
                due = due.min(k);
            }
            if en_burst {
                due = due.min(self.sig_burst);
            }
            tokio::select! {
                Some(()) = self.teclas.recv() => {
                    self.pendientes.push_back(Instant::now() + Duration::from_millis(RENDER_MS));
                }
                () = tokio::time::sleep_until(due) => {
                    let ahora = Instant::now();
                    self.frame = self.frame.wrapping_add(1);
                    if self.pendientes.front().is_some_and(|&k| k <= ahora) {
                        self.pendientes.pop_front();
                        return Ok(Some(trozo(300, 300, 24, 24, self.frame)));
                    }
                    if en_burst && self.sig_burst <= ahora {
                        self.sig_burst = ahora + Duration::from_secs_f64(1.0 / BURST_HZ);
                        return Ok(Some(trozo(100, 100, 800, 560, self.frame)));
                    }
                    if self.sig_ambiente <= ahora {
                        self.sig_ambiente = ahora + Duration::from_secs_f64(1.0 / AMBIENTE_HZ);
                        let x = self.rng.range(0.0, 800.0) as u16;
                        let y = self.rng.range(0.0, 700.0) as u16;
                        return Ok(Some(trozo(x, y, 200, 48, self.frame)));
                    }
                }
            }
        }
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Handler {
    async fn size(&mut self) -> DesktopSize {
        DesktopSize {
            width: W,
            height: H,
        }
    }
    async fn updates(
        &mut self,
        _: ironrdp_server::DisplayContext,
    ) -> ironrdp_server::ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        let (tx, teclas) = mpsc::unbounded_channel();
        *self.teclas.lock().unwrap() = Some(tx);
        let ahora = Instant::now();
        Ok(Box::new(Updates {
            inicio: ahora,
            enviado_todo: false,
            teclas,
            pendientes: Default::default(),
            sig_ambiente: ahora,
            sig_burst: ahora,
            frame: 0,
            rng: Rng(0xC0FF_EE11),
        }))
    }
}

fn servidor(dir: &std::path::Path) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    friki_rdp::init_crypto();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let handler = Handler::default();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
        let acceptor = identity.make_acceptor().unwrap();
        let mut server = RdpServer::builder()
            .with_addr(addr)
            .with_hybrid(acceptor, identity.pub_key)
            .with_input_handler(handler.clone())
            .with_display_handler(handler)
            .with_cliprdr_factory(None)
            .build();
        server.set_credentials(Some(Credentials {
            username: USER.into(),
            password: PASS.into(),
            domain: None,
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                tokio::select! {
                    _ = server.run() => {}
                    _ = stopped => {}
                }
            });
    });
    (addr, stop)
}

// ---------------------------------------------------------------------------------------------
// Cliente y medidas.
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Acepta;
impl CertAsker for Acepta {
    async fn ask(&self, _: friki_rdp::trust::CertTrust, _: &str, _: u16) -> CertDecision {
        CertDecision::AcceptAndSave
    }
}

/// Una fila de `Event::Stats` con el segundo en que salió.
#[derive(Clone, Debug)]
struct Muestra {
    t: u32,
    rtt_ms: Option<u32>,
    kbps: u32,
    fps: u32,
    lag: u32,
    busy: u32,
    nivel: &'static str,
}

/// Corre una sesión `auto` de `dur_s` segundos a través del proxy. El cliente pulsa una tecla
/// cada 1,2–2,8 s y confirma al instante cada fotograma pintado (la interfaz no es el cuello).
async fn sesion(fases: Vec<Fase>, dur_s: u32) -> Vec<Muestra> {
    let dir = tempfile::tempdir().unwrap();
    let (srv, stop) = servidor(dir.path());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let paddr = listener.local_addr().unwrap();
    let go = Arc::new(Notify::new());
    tokio::spawn(proxy(listener, srv, fases, go.clone()));

    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let p = Params {
        host: paddr.ip().to_string(),
        port: paddr.port(),
        user: USER.into(),
        password: Zeroizing::new(PASS.to_string()),
        width: W,
        height: H,
        quality: RdpQuality::Auto,
        last_profile: None,
        known_hosts: dir.path().join("known_rdp_hosts"),
        // A 600 ms de RTT el acuerdo de NLA tarda varios segundos.
        connect_timeout: Duration::from_secs(120),
        clipboard: false,
        audio: false,
        drive: None,
    };
    let sesion = tokio::spawn(async move {
        let mut in_rx = in_rx;
        friki_rdp::run(p, Acepta, &mut in_rx, move |e| ev_tx.send(e).is_ok()).await
    });

    let mut out = Vec::new();
    let mut escritor = None;
    let limite = Instant::now() + Duration::from_secs(120 + u64::from(dur_s));
    let mut t_conectado: Option<Instant> = None;
    while let Ok(Some(ev)) = tokio::time::timeout_at(limite, ev_rx.recv()).await {
        match ev {
            Event::Connected { .. } => {
                t_conectado = Some(Instant::now());
                go.notify_one();
                let tx = in_tx.clone();
                escritor = Some(tokio::spawn(async move {
                    let mut rng = Rng(0xBEEF_0003);
                    loop {
                        tokio::time::sleep(Duration::from_secs_f64(rng.range(1.2, 2.8))).await;
                        let _ = tx.send(Input::Key {
                            code: "KeyA".into(),
                            down: true,
                        });
                        let _ = tx.send(Input::Key {
                            code: "KeyA".into(),
                            down: false,
                        });
                    }
                }));
            }
            Event::Frame(_) => {
                let _ = in_tx.send(Input::Painted {
                    frames: 1,
                    avg_ms: 1.0,
                });
            }
            Event::Stats(s) => {
                let Some(t0) = t_conectado else { continue };
                let t = t0.elapsed().as_secs() as u32;
                out.push(Muestra {
                    t,
                    rtt_ms: s.rtt_ms,
                    kbps: s.kbps,
                    fps: s.fps,
                    lag: s.lag_frames,
                    busy: s.busy_pct,
                    nivel: s.level,
                });
                if t >= dur_s {
                    break;
                }
            }
            _ => {}
        }
    }
    if let Some(e) = escritor {
        e.abort();
    }
    let _ = in_tx.send(Input::Close);
    let _ = tokio::time::timeout(Duration::from_secs(10), sesion).await;
    let _ = stop.send(());
    out
}

// ---------------------------------------------------------------------------------------------
// Escenarios y análisis.
// ---------------------------------------------------------------------------------------------

struct Escenario {
    nombre: &'static str,
    descripcion: &'static str,
    fases: Vec<Fase>,
    dur_s: u32,
    /// Niveles aceptables al final, de peor a mejor.
    razonables: &'static [&'static str],
}

fn fase(dur_s: f64, r: Red) -> Fase {
    Fase { dur_s, red: r }
}

fn escenarios() -> Vec<Escenario> {
    let lan = red(1.0, 1.0, 1000.0);
    let wifi = red(5.0, 15.0, 50.0);
    let vpn = red(120.0, 200.0, 3.0);
    // Congestión puntual encima de la Wi-Fi: +300 ms y 1 Mbit/s durante 4 s cada 20 s.
    let congestion = red(300.0, 400.0, 1.0);
    let mut rafagas = Vec::new();
    for _ in 0..6 {
        rafagas.push(fase(16.0, wifi));
        rafagas.push(fase(4.0, congestion));
    }
    vec![
        Escenario {
            nombre: "lan",
            descripcion: "LAN: 1 ms, 1 Gbit/s",
            fases: vec![fase(1e6, lan)],
            dur_s: 75,
            razonables: &["high"],
        },
        Escenario {
            nombre: "wifi",
            descripcion: "Wi-Fi doméstica: 5-15 ms, 50 Mbit/s",
            fases: vec![fase(1e6, wifi)],
            dur_s: 75,
            razonables: &["high"],
        },
        Escenario {
            nombre: "adsl4g",
            descripcion: "ADSL/4G: 40-80 ms, 8 Mbit/s",
            fases: vec![fase(1e6, red(40.0, 80.0, 8.0))],
            dur_s: 75,
            razonables: &["medium", "high"],
        },
        Escenario {
            nombre: "vpn",
            descripcion: "VPN lejana: 120-200 ms, 3 Mbit/s",
            fases: vec![fase(1e6, vpn)],
            dur_s: 75,
            razonables: &["low", "medium"],
        },
        Escenario {
            nombre: "satelite",
            descripcion: "3G/satélite: 300-600 ms, 1 Mbit/s",
            fases: vec![fase(1e6, red(300.0, 600.0, 1.0))],
            dur_s: 75,
            razonables: &["low"],
        },
        Escenario {
            nombre: "cambio",
            descripcion: "Wi-Fi 50 s, VPN 50 s, Wi-Fi 60 s",
            fases: vec![fase(50.0, wifi), fase(50.0, vpn), fase(1e6, wifi)],
            dur_s: 160,
            razonables: &["high"],
        },
        Escenario {
            nombre: "rafagas",
            descripcion: "Wi-Fi con 4 s de congestión cada 20 s",
            fases: rafagas,
            dur_s: 120,
            razonables: &["medium", "high"],
        },
    ]
}

struct Resumen {
    cambios: usize,
    estabiliza_s: u32,
    final_: &'static str,
    pct: [u32; 3],
    rtt_medio: f64,
    kbps_medio: f64,
    kbps_p95: u32,
}

fn rango(n: &str) -> usize {
    match n {
        "low" => 0,
        "medium" => 1,
        _ => 2,
    }
}

fn resumir(m: &[Muestra]) -> Resumen {
    let mut cambios = 0;
    let mut estabiliza_s = 0;
    for w in m.windows(2) {
        if w[0].nivel != w[1].nivel {
            cambios += 1;
            estabiliza_s = w[1].t;
        }
    }
    let n = m.len().max(1) as f64;
    let mut cuenta = [0u32; 3];
    for x in m {
        cuenta[rango(x.nivel)] += 1;
    }
    let rtts: Vec<f64> = m.iter().filter_map(|x| x.rtt_ms).map(f64::from).collect();
    let mut kb: Vec<u32> = m.iter().map(|x| x.kbps).collect();
    kb.sort_unstable();
    Resumen {
        cambios,
        estabiliza_s,
        final_: m.last().map_or("-", |x| x.nivel),
        pct: [0, 1, 2].map(|i| (f64::from(cuenta[i]) * 100.0 / n).round() as u32),
        rtt_medio: rtts.iter().sum::<f64>() / rtts.len().max(1) as f64,
        kbps_medio: m.iter().map(|x| f64::from(x.kbps)).sum::<f64>() / n,
        kbps_p95: kb.get(kb.len() * 95 / 100).copied().unwrap_or(0),
    }
}

fn csv(m: &[Muestra]) -> String {
    let mut s = String::from("t_s,rtt_ms,kbps,fps,lag_frames,busy_pct,nivel\n");
    for x in m {
        s += &format!(
            "{},{},{},{},{},{},{}\n",
            x.t,
            x.rtt_ms.map_or(String::new(), |v| v.to_string()),
            x.kbps,
            x.fps,
            x.lag,
            x.busy,
            x.nivel
        );
    }
    s
}

/// Corre todos los escenarios en paralelo, imprime la tabla y devuelve los resultados.
async fn correr(filtro: Option<&[&str]>) -> Vec<(Escenario, Vec<Muestra>)> {
    let salida = std::env::var_os("FRIKI_RDP_BANCO_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("friki-banco-redes"));
    std::fs::create_dir_all(&salida).unwrap();
    let mut tareas = Vec::new();
    for e in escenarios() {
        if filtro.is_some_and(|f| !f.contains(&e.nombre)) {
            continue;
        }
        let (fases, dur) = (e.fases.clone(), e.dur_s);
        tareas.push((e, tokio::spawn(sesion(fases, dur))));
    }
    let mut res = Vec::new();
    for (e, t) in tareas {
        let m = t.await.unwrap();
        std::fs::write(salida.join(format!("{}.csv", e.nombre)), csv(&m)).unwrap();
        res.push((e, m));
    }
    println!("\nSeries por escenario en {}", salida.display());
    println!(
        "| escenario | cambios | estabiliza (s) | final | % low/med/high | RTT medido (ms) | kbit/s medio / p95 | razonable |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for (e, m) in &res {
        let r = resumir(m);
        println!(
            "| {} | {} | {} | {} | {}/{}/{} | {:.0} | {:.0} / {} | {} |",
            e.descripcion,
            r.cambios,
            r.estabiliza_s,
            r.final_,
            r.pct[0],
            r.pct[1],
            r.pct[2],
            r.rtt_medio,
            r.kbps_medio,
            r.kbps_p95,
            if e.razonables.contains(&r.final_) {
                "sí"
            } else {
                "NO"
            },
        );
    }
    res
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "banco de redes, lento"]
async fn banco_completo() {
    let res = correr(None).await;
    for (e, m) in &res {
        let r = resumir(m);
        assert!(!m.is_empty(), "{}: sin medidas", e.nombre);
        assert!(
            e.razonables.contains(&r.final_),
            "{}: perfil final {} fuera de {:?}",
            e.nombre,
            r.final_,
            e.razonables
        );
    }
}
