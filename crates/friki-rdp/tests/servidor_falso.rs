//! Integración contra un servidor RDP falso en proceso (`ironrdp-server`): NLA real (CredSSP/NTLM
//! sobre TLS con un certificado autofirmado), un rectángulo recibido y una tecla enviada.
//! No es Windows: demuestra el protocolo, no la compatibilidad con un servidor real.

use std::future::Future;
use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use friki_core::config::{AuthMethod, RdpQuality, SessionConfig};
use friki_core::known_hosts::{HostKey, HostKeyStatus};
use friki_rdp::trust::CertTrust;
use friki_rdp::{CertAsker, CertDecision, End, Error, Event, Input, Params};
use friki_ssh::{AuthPrompter, HostKeyDecision, KnownHostsVerifier};
use ironrdp::cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
};
use ironrdp::core::impl_as_any;
use ironrdp_server::{
    BitmapUpdate, CliprdrServerFactory, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent,
    MouseEvent, PixelFormat, RdpServer, RdpServerDisplay, RdpServerDisplayUpdates,
    RdpServerInputHandler, ServerEvent, ServerEventSender, TlsIdentityCtx,
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const USER: &str = "frikiuser";
const PASS: &str = "s3cr3to-de-prueba";
const W: u16 = 640;
const H: u16 = 480;
/// Rectángulo que envía el servidor: (x, y, ancho, alto), relleno rojo.
const RECT: (u16, u16, u16, u16) = (10, 20, 100, 50);

type Keys = Arc<Mutex<Vec<(u8, bool, bool)>>>;
/// Dirección, teclas recibidas y aviso para pararlo.
type Server = (SocketAddr, Keys, tokio::sync::oneshot::Sender<()>);

/// Tamaño actual del escritorio y canal por el que `request_layout` pide cambiarlo.
#[derive(Default)]
struct Screen {
    size: Option<(u16, u16)>,
    resize: Option<tokio::sync::mpsc::UnboundedSender<(u16, u16)>>,
}

#[derive(Clone)]
struct Handler {
    keys: Keys,
    screen: Arc<Mutex<Screen>>,
}

impl RdpServerInputHandler for Handler {
    fn keyboard(&mut self, event: KeyboardEvent) {
        if let KeyboardEvent::Pressed { code, extended, .. } = event {
            self.keys.lock().unwrap().push((code, extended, true));
        }
    }
    fn mouse(&mut self, _: MouseEvent) {}
}

struct Updates {
    /// 0: falta el fotograma completo; 1: falta el rectángulo rojo; 2: nada más.
    step: u8,
    size: (u16, u16),
    resize: tokio::sync::mpsc::UnboundedReceiver<(u16, u16)>,
    keys: Keys,
}

fn bgra(w: u16, h: u16, px: [u8; 4]) -> bytes::Bytes {
    (0..usize::from(w) * usize::from(h))
        .flat_map(|_| px)
        .collect::<Vec<u8>>()
        .into()
}

fn update(x: u16, y: u16, w: u16, h: u16, px: [u8; 4]) -> DisplayUpdate {
    DisplayUpdate::Bitmap(BitmapUpdate {
        x,
        y,
        width: NonZeroU16::new(w).unwrap(),
        height: NonZeroU16::new(h).unwrap(),
        format: PixelFormat::BgrA32,
        data: bgra(w, h, px),
        stride: NonZeroUsize::new(usize::from(w) * 4).unwrap(),
    })
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> ironrdp_server::ServerResult<Option<DisplayUpdate>> {
        // Como un servidor real: primero la pantalla entera (gris) y luego el cambio parcial (rojo).
        // Si el cliente pide otro tamaño, el servidor reactiva la sesión con él.
        let Self {
            step,
            size,
            resize,
            keys,
        } = self;
        tokio::select! {
            Some((w, h)) = resize.recv() => Ok(Some(DisplayUpdate::Resize(DesktopSize { width: w, height: h }))),
            r = advance(step, *size, keys) => r,
        }
    }
}

async fn advance(
    step: &mut u8,
    size: (u16, u16),
    keys: &Keys,
) -> ironrdp_server::ServerResult<Option<DisplayUpdate>> {
    {
        match *step {
            0 => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                *step = 1;
                Ok(Some(update(0, 0, size.0, size.1, [0x30, 0x30, 0x30, 255])))
            }
            1 => {
                // Hasta que se pulse una tecla: con una espera fija y el equipo cargado, el cliente
                // juntaba los dos cambios en un lote.
                while keys.lock().unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                *step = 2;
                let (x, y, w, h) = RECT;
                Ok(Some(update(x, y, w, h, [0, 0, 255, 255]))) // BGRA: rojo
            }
            // Sin más cambios: espera para siempre (el futuro es cancelable).
            _ => std::future::pending().await,
        }
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Handler {
    async fn size(&mut self) -> DesktopSize {
        let (width, height) = self.screen.lock().unwrap().size.unwrap_or((W, H));
        DesktopSize { width, height }
    }
    async fn updates(
        &mut self,
        _: ironrdp_server::DisplayContext,
    ) -> ironrdp_server::ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        let (tx, resize) = tokio::sync::mpsc::unbounded_channel();
        let size = {
            let mut s = self.screen.lock().unwrap();
            s.resize = Some(tx);
            s.size.unwrap_or((W, H))
        };
        Ok(Box::new(Updates {
            step: 0,
            size,
            resize,
            keys: self.keys.clone(),
        }))
    }
    /// Display Control: el cliente pide un tamaño; la pantalla lo adopta en `next_update`.
    fn request_layout(
        &mut self,
        layout: ironrdp::displaycontrol::pdu::DisplayControlMonitorLayout,
    ) {
        let (w, h) = layout.monitors()[0].dimensions();
        let (w, h) = (w as u16, h as u16);
        let mut s = self.screen.lock().unwrap();
        s.size = Some((w, h));
        if let Some(tx) = &s.resize {
            let _ = tx.send((w, h));
        }
    }
}

/// Servidor con NLA en un puerto libre. Devuelve la dirección, las teclas recibidas y la tarea.
fn start_server(dir: &std::path::Path) -> Server {
    start_server_with(dir, None)
}

/// Como `start_server`, con portapapeles en el servidor si se da su estado.
fn start_server_with(dir: &std::path::Path, clip: Option<ServerClip>) -> Server {
    start_server_on(dir, clip, "127.0.0.1")
}

/// Como `start_server_with`, escuchando en `ip` (`0.0.0.0` para que llegue un contenedor en Linux).
fn start_server_on(dir: &std::path::Path, clip: Option<ServerClip>, ip: &str) -> Server {
    friki_rdp::init_crypto();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();
    let any_port = SocketAddr::new(ip.parse().unwrap(), 0);
    let keys = Arc::new(Mutex::new(Vec::new()));
    let handler = Handler {
        keys: keys.clone(),
        screen: Arc::default(),
    };
    // El servidor no es `Send`: se construye y corre en su propio hilo (runtime de un solo hilo).
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (ready, listening) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
        let acceptor = identity.make_acceptor().unwrap();
        let mut server = RdpServer::builder()
            .with_addr(any_port)
            .with_hybrid(acceptor, identity.pub_key)
            .with_input_handler(handler.clone())
            .with_display_handler(handler)
            .with_cliprdr_factory(
                clip.map(|c| Box::new(ClipFactory(c)) as Box<dyn CliprdrServerFactory>),
            )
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
                // El servidor solo contesta cuando ya escucha.
                let (tx, bound) = tokio::sync::oneshot::channel();
                let _ = server.event_sender().send(ServerEvent::GetLocalAddr(tx));
                tokio::spawn(async move { ready.send(bound.await) });
                tokio::select! {
                    r = server.run() => r.unwrap(),
                    _ = stopped => {}
                }
            });
    });
    let addr = listening
        .recv_timeout(Duration::from_secs(20))
        .expect("el servidor falso no arranca")
        .unwrap()
        .unwrap();
    (addr, keys, stop)
}

/// Estado del portapapeles del servidor falso.
#[derive(Clone, Default)]
struct ServerClip(Arc<Mutex<ServerClipState>>);

#[derive(Default)]
struct ServerClipState {
    sender: Option<tokio::sync::mpsc::UnboundedSender<ServerEvent>>,
    /// Texto que el servidor ofrece al cliente.
    offer: String,
    /// Texto que ha recibido del cliente.
    received: Option<String>,
    ready: bool,
}

impl ServerClip {
    fn send(&self, m: ClipboardMessage) {
        let s = self.0.lock().unwrap();
        let _ = s
            .sender
            .as_ref()
            .expect("servidor sin emisor")
            .send(ServerEvent::Clipboard(m));
    }
}

struct ClipFactory(ServerClip);

impl ServerEventSender for ClipFactory {
    fn set_sender(&mut self, sender: tokio::sync::mpsc::UnboundedSender<ServerEvent>) {
        self.0.0.lock().unwrap().sender = Some(sender);
    }
}
impl CliprdrBackendFactory for ClipFactory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(ServerBackend(self.0.clone()))
    }
}
impl CliprdrServerFactory for ClipFactory {}

#[derive(Debug)]
struct ServerBackend(ServerClip);
impl std::fmt::Debug for ServerClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerClip")
    }
}
impl_as_any!(ServerBackend);

impl CliprdrBackend for ServerBackend {
    fn temporary_directory(&self) -> &str {
        "."
    }
    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }
    fn on_ready(&mut self) {
        self.0.0.lock().unwrap().ready = true;
    }
    fn on_request_format_list(&mut self) {}
    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}
    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        if formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT)
        {
            self.0.send(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT,
            ));
        }
    }
    fn on_format_data_request(&mut self, _: FormatDataRequest) {
        let text = self.0.0.lock().unwrap().offer.clone();
        self.0.send(ClipboardMessage::SendFormatData(
            FormatDataResponse::new_unicode_string(&text),
        ));
    }
    fn on_format_data_response(&mut self, r: FormatDataResponse<'_>) {
        self.0.0.lock().unwrap().received = r.to_unicode_string().ok();
    }
    fn on_file_contents_request(&mut self, _: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _: LockDataId) {}
    fn on_unlock(&mut self, _: LockDataId) {}
}

/// Asker de pruebas: cuenta las preguntas y guarda la última huella que vio.
#[derive(Clone)]
struct Asker {
    answer: CertDecision,
    asked: Arc<Mutex<Vec<CertTrust>>>,
}

impl CertAsker for Asker {
    async fn ask(&self, trust: CertTrust, _: &str, _: u16) -> CertDecision {
        self.asked.lock().unwrap().push(trust);
        self.answer.clone()
    }
}

fn params(
    addr: SocketAddr,
    known: &std::path::Path,
    password: &str,
    quality: RdpQuality,
) -> Params {
    Params {
        host: addr.ip().to_string(),
        port: addr.port(),
        user: USER.into(),
        password: Zeroizing::new(password.to_string()),
        width: W,
        height: H,
        quality,
        last_profile: None,
        known_hosts: known.to_path_buf(),
        connect_timeout: Duration::from_secs(5),
        clipboard: true,
        audio: false,
        drive: None,
    }
}

type Parsed = (u16, u16, u16, u16, Vec<u8>);

/// Píxeles que cubren los rectángulos de un lote.
fn area(rects: &[Parsed]) -> usize {
    rects
        .iter()
        .map(|r| usize::from(r.2) * usize::from(r.3))
        .sum()
}

/// Descodifica un lote: `(x, y, w, h, RGBA)` por rectángulo.
fn parse_batch(batch: &[u8]) -> Vec<Parsed> {
    let n = usize::from(u16::from_le_bytes([batch[0], batch[1]]));
    let mut at = 2;
    let mut out = Vec::new();
    for _ in 0..n {
        let g = |i: usize| u16::from_le_bytes([batch[at + i * 2], batch[at + i * 2 + 1]]);
        let (x, y, w, h) = (g(0), g(1), g(2), g(3));
        at += 8;
        let len = usize::from(w) * usize::from(h) * 4;
        out.push((x, y, w, h, batch[at..at + len].to_vec()));
        at += len;
    }
    assert_eq!(at, batch.len(), "el lote no tiene bytes sobrantes");
    out
}

/// `low` negocia mapas de bits sin pérdida; `high`, RemoteFX (con pérdida: el rojo no es exacto).
#[tokio::test(flavor = "multi_thread")]
async fn nla_rectangulo_y_tecla_sin_perdida() {
    nla_rectangulo_y_tecla(RdpQuality::Low).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nla_rectangulo_y_tecla_remotefx() {
    nla_rectangulo_y_tecla(RdpQuality::High).await;
}

async fn nla_rectangulo_y_tecla(quality: RdpQuality) {
    let dir = tempfile::tempdir().unwrap();
    let (addr, keys, server) = start_server(dir.path());
    let known = dir.path().join("known_rdp_hosts");
    let asker = Asker {
        answer: CertDecision::AcceptAndSave,
        asked: Arc::default(),
    };

    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let p = params(addr, &known, PASS, quality);
    let a = asker.clone();
    let session = tokio::spawn(async move {
        let mut in_rx = in_rx;
        friki_rdp::run(p, a, &mut in_rx, move |e| ev_tx.send(e).is_ok()).await
    });

    let mut connected = false;
    let mut painted = 0;
    let mut red_batch = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while red_batch.is_none() {
        let ev = tokio::time::timeout_at(deadline, ev_rx.recv())
            .await
            .expect("sin rectángulo rojo a tiempo")
            .unwrap();
        match ev {
            Event::Connected { width, height, .. } => {
                assert_eq!((width, height), (W, H));
                connected = true;
            }
            Event::Frame(b) => {
                let rects = parse_batch(&b);
                // Con la pantalla inicial completa se pulsa la tecla, y el servidor manda el rojo.
                let before = painted;
                painted += area(&rects);
                let full = usize::from(W) * usize::from(H);
                if before < full && painted >= full {
                    in_tx
                        .send(Input::Key {
                            code: "KeyA".into(),
                            down: true,
                        })
                        .unwrap();
                    in_tx
                        .send(Input::Key {
                            code: "KeyA".into(),
                            down: false,
                        })
                        .unwrap();
                }
                // BGRA rojo del servidor -> RGBA rojo para el canvas (alfa a 255), con margen por RemoteFX.
                if rects.iter().any(|(x, y, w, h, d)| {
                    let (rx, ry) = (RECT.0, RECT.1);
                    let inside = *x <= rx && *y <= ry && x + w > rx && y + h > ry;
                    let i = (usize::from(ry.wrapping_sub(*y)) * usize::from(*w)
                        + usize::from(rx.wrapping_sub(*x)))
                        * 4;
                    inside
                        && h > &0
                        && d[i] >= 250
                        && d[i + 1] <= 5
                        && d[i + 2] <= 5
                        && d[i + 3] == 255
                }) {
                    red_batch = Some(rects);
                }
            }
            _ => {}
        }
    }
    assert!(connected);
    // Solo viaja lo que cambia: el lote del cambio parcial no repite la pantalla entera.
    let rects = red_batch.unwrap();
    let pixels = area(&rects);
    assert!(
        pixels < usize::from(W) * usize::from(H) / 4,
        "se reenvió demasiado: {pixels} px"
    );

    // La tecla llega al servidor con el scancode de la A (0x1E).
    for _ in 0..40 {
        if !keys.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(keys.lock().unwrap().first(), Some(&(0x1E, false, true)));

    // Primera vez: se preguntó una vez y quedó guardada la huella.
    assert!(matches!(
        asker.asked.lock().unwrap().as_slice(),
        [CertTrust::Unknown { .. }]
    ));
    assert!(
        std::fs::read_to_string(&known)
            .unwrap()
            .contains("rdp-x509")
    );

    in_tx.send(Input::Close).unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), session)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(end, End::Closed));

    // Segunda conexión: la huella ya es de confianza y no se pregunta.
    let asker2 = Asker {
        answer: CertDecision::Reject,
        asked: Arc::default(),
    };
    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let p = params(addr, &known, PASS, quality);
    let a = asker2.clone();
    let session = tokio::spawn(async move {
        let mut in_rx = in_rx;
        friki_rdp::run(p, a, &mut in_rx, move |e| ev_tx.send(e).is_ok()).await
    });
    let first = tokio::time::timeout(Duration::from_secs(20), ev_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(first, Event::Connected { .. }));
    assert!(asker2.asked.lock().unwrap().is_empty());
    in_tx.send(Input::Close).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(10), session).await;
    let _ = server.send(());
}

#[tokio::test(flavor = "multi_thread")]
async fn certificado_rechazado_y_contrasena_incorrecta() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, _keys, server) = start_server(dir.path());
    let known = dir.path().join("known_rdp_hosts");
    let run = |pass: &'static str, answer: CertDecision| {
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let asker = Asker {
            answer,
            asked: Arc::default(),
        };
        let p = params(addr, &known, pass, RdpQuality::Low);
        async move { friki_rdp::run(p, asker, &mut rx, |_| true).await }
    };

    // Si el usuario rechaza el certificado no se envía ninguna credencial y no se guarda nada.
    let r = tokio::time::timeout(Duration::from_secs(20), run(PASS, CertDecision::Reject))
        .await
        .unwrap();
    assert!(matches!(r, Err(Error::CertRejected)), "{r:?}");
    assert!(!known.exists());

    // Contraseña mala: el error es de autenticación (la app puede volver a pedirla).
    let r = tokio::time::timeout(
        Duration::from_secs(20),
        run("incorrecta", CertDecision::AcceptOnce),
    )
    .await
    .unwrap();
    assert!(matches!(r, Err(Error::Auth(_))), "{r:?}");
    let _ = server.send(());
}

/// Arranca una sesión contra el servidor falso y devuelve sus canales y la tarea.
struct Live {
    input: mpsc::UnboundedSender<Input>,
    events: mpsc::UnboundedReceiver<Event>,
    task: tokio::task::JoinHandle<Result<End, Error>>,
    server: tokio::sync::oneshot::Sender<()>,
    _dir: tempfile::TempDir,
}

async fn live(clip: Option<ServerClip>, client_clipboard: bool) -> Live {
    let dir = tempfile::tempdir().unwrap();
    let (addr, _keys, server) = start_server_with(dir.path(), clip);
    let known = dir.path().join("known_rdp_hosts");
    let asker = Asker {
        answer: CertDecision::AcceptAndSave,
        asked: Arc::default(),
    };
    let (input, in_rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    let mut p = params(addr, &known, PASS, RdpQuality::Low);
    p.clipboard = client_clipboard;
    let task = tokio::spawn(async move {
        let mut in_rx = in_rx;
        friki_rdp::run(p, asker, &mut in_rx, move |e| ev_tx.send(e).is_ok()).await
    });
    Live {
        input,
        events,
        task,
        server,
        _dir: dir,
    }
}

impl Live {
    /// Espera un evento que cumpla `f` (los demás se descartan).
    async fn wait<T>(&mut self, what: &str, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let ev = tokio::time::timeout_at(deadline, self.events.recv())
                .await
                .unwrap_or_else(|_| panic!("sin {what} a tiempo"))
                .expect("la sesión terminó");
            if let Some(v) = f(&ev) {
                return v;
            }
        }
    }

    async fn close(self) {
        self.input.send(Input::Close).unwrap();
        let end = tokio::time::timeout(Duration::from_secs(10), self.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(matches!(end, End::Closed));
        let _ = self.server.send(());
    }
}

/// El cliente pide otro tamaño por Display Control; el servidor reactiva la sesión y el cliente
/// recibe la imagen con el tamaño nuevo sin cortar la conexión (la tecla posterior sigue llegando).
#[tokio::test(flavor = "multi_thread")]
async fn display_control_cambia_la_resolucion_en_caliente() {
    let mut s = live(None, true).await;
    s.wait("conexión", |e| {
        matches!(e, Event::Connected { .. }).then_some(())
    })
    .await;
    s.wait("Display Control", |e| {
        matches!(e, Event::DynamicResize(true)).then_some(())
    })
    .await;
    // 801 es impar: se pide 800 (el protocolo no admite anchos impares).
    s.input
        .send(Input::Resize {
            width: 801,
            height: 600,
        })
        .unwrap();
    let size = s
        .wait("cambio de tamaño", |e| match e {
            Event::Resized { width, height } => Some((*width, *height)),
            _ => None,
        })
        .await;
    assert_eq!(size, (800, 600));
    // Tras reactivar llega la pantalla completa con el tamaño nuevo.
    let full = s
        .wait("fotograma completo", |e| match e {
            Event::Frame(b) => parse_batch(b)
                .into_iter()
                .find(|r| (r.2, r.3) == (800, 600)),
            _ => None,
        })
        .await;
    assert_eq!(full.4.len(), 800 * 600 * 4);
    // Mismo tamaño otra vez: no se pide nada y la sesión sigue viva.
    s.input
        .send(Input::Resize {
            width: 800,
            height: 600,
        })
        .unwrap();
    s.input
        .send(Input::Key {
            code: "KeyA".into(),
            down: true,
        })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!s.task.is_finished());
    s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn portapapeles_en_los_dos_sentidos() {
    let clip = ServerClip::default();
    clip.0.lock().unwrap().offer = "desde el servidor ñ ¿qué tal?".into();
    let mut s = live(Some(clip.clone()), true).await;
    s.wait("conexión", |e| {
        matches!(e, Event::Connected { .. }).then_some(())
    })
    .await;
    for _ in 0..100 {
        if clip.0.lock().unwrap().ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        clip.0.lock().unwrap().ready,
        "canal CLIPRDR sin inicializar"
    );

    // Servidor -> cliente: copia en el servidor y llega el texto al evento.
    clip.send(ClipboardMessage::SendInitiateCopy(vec![
        ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
    ]));
    let got = s
        .wait("texto del servidor", |e| match e {
            Event::ClipboardText(t) => Some(t.clone()),
            _ => None,
        })
        .await;
    assert_eq!(got, "desde el servidor ñ ¿qué tal?");

    // Cliente -> servidor: lo que la interfaz copia se ofrece y el servidor lo pide al pegar.
    s.input
        .send(Input::Clipboard("desde el cliente".into()))
        .unwrap();
    for _ in 0..100 {
        if clip.0.lock().unwrap().received.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        clip.0.lock().unwrap().received.as_deref(),
        Some("desde el cliente")
    );
    s.close().await;
}

/// Con `clipboard: false` el canal ni se anuncia: ni lo del servidor llega ni lo local sale.
#[tokio::test(flavor = "multi_thread")]
async fn portapapeles_desactivado_no_se_anuncia() {
    let clip = ServerClip::default();
    let mut s = live(Some(clip.clone()), false).await;
    s.wait("conexión", |e| {
        matches!(e, Event::Connected { .. }).then_some(())
    })
    .await;
    s.input.send(Input::Clipboard("secreto".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    {
        let st = clip.0.lock().unwrap();
        assert!(!st.ready, "el servidor no debería haber visto el canal");
        assert_eq!(st.received, None);
    }
    while let Ok(e) = s.events.try_recv() {
        assert!(!matches!(e, Event::ClipboardText(_)));
    }
    s.close().await;
}

/// Sin contraseña ni clave que responder: la autenticación del bastión es por clave.
struct SinPreguntas;

#[async_trait::async_trait]
impl AuthPrompter for SinPreguntas {
    async fn password(&self, _: &str, _: &str) -> Option<Zeroizing<String>> {
        None
    }
    async fn passphrase(&self, _: &Path) -> Option<Zeroizing<String>> {
        None
    }
    async fn keyboard_interactive(
        &self,
        _: &str,
        _: &str,
        _: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        None
    }
}

/// RDP por un bastión: el canal `direct-tcpip` de un sshd de pruebas lleva al servidor falso. La
/// huella del RDP se guarda con el nombre del host RDP, no con la dirección local del túnel.
/// Requiere `eval "$(scripts/test-sshd.sh up)"`; el servidor falso escucha en el host, y el
/// contenedor lo alcanza como `host.docker.internal` (Docker Desktop, o `--add-host` con
/// `host-gateway` en Linux, ver `scripts/test-sshd.sh`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requiere OpenSSH de pruebas (scripts/test-sshd.sh up)"]
async fn nla_por_bastion_ssh() {
    let v = |n: &str| std::env::var(n).ok().filter(|s| !s.is_empty());
    let (Some(ssh_host), Some(ssh_port), Some(user), Some(key), Some(known_ssh)) = (
        v("FRIKI_TEST_HOST"),
        v("FRIKI_TEST_PORT").and_then(|p| p.parse::<u16>().ok()),
        v("FRIKI_TEST_USER"),
        v("FRIKI_TEST_KEY"),
        v("FRIKI_TEST_KNOWN_HOSTS"),
    ) else {
        eprintln!("SALTADA (no ejecutada): faltan las variables FRIKI_TEST_*");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // En Linux el contenedor llega por la pasarela del puente, no por el loopback del host.
    let (addr, _keys, server) = start_server_on(dir.path(), None, "0.0.0.0");

    let rdp_host = "host.docker.internal";
    let bastion = SessionConfig {
        host: ssh_host,
        port: ssh_port,
        user: Some(user),
        auth: vec![AuthMethod::PublicKey],
        identity_files: vec![key.into()],
        connect_timeout_secs: 10,
        ..Default::default()
    };
    // Verificación real de la clave del bastión (known_hosts de la prueba), sin aceptar a ciegas.
    let verifier = Arc::new(KnownHostsVerifier::new(
        known_ssh.into(),
        |_h: &str, _p: u16, _k: &HostKey, _s: HostKeyStatus| {
            Box::pin(async { HostKeyDecision::Reject })
                as Pin<Box<dyn Future<Output = HostKeyDecision> + Send>>
        },
    ));
    let conn = friki_ssh::Connection::connect(&bastion, verifier, Arc::new(SinPreguntas))
        .await
        .expect("conexión con el bastión");
    let stream = conn
        .open_tcpip(rdp_host, addr.port())
        .await
        .expect("canal direct-tcpip al RDP");

    let known = dir.path().join("known_rdp_hosts");
    let mut p = params(addr, &known, PASS, RdpQuality::Low);
    p.host = rdp_host.into();
    let asker = Asker {
        answer: CertDecision::AcceptAndSave,
        asked: Arc::default(),
    };
    let (input, mut in_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut events) = mpsc::unbounded_channel();
    let local = SocketAddr::from(([127, 0, 0, 1], 0));
    let task = tokio::spawn(async move {
        friki_rdp::run_over(
            stream,
            local,
            Duration::ZERO,
            p,
            asker,
            &mut in_rx,
            move |e| ev_tx.send(e).is_ok(),
        )
        .await
    });

    let conectada = tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(ev) = events.recv().await {
            if matches!(ev, Event::Connected { .. }) {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(conectada.ok(), Some(true), "sin Connected por el túnel");
    input.send(Input::Close).unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(end, End::Closed), "{end:?}");
    let _ = server.send(());
    let _ = conn.close().await;

    let guardado = std::fs::read_to_string(&known).expect("huella RDP guardada");
    assert!(guardado.contains(rdp_host), "{guardado}");
    assert!(!guardado.contains("127.0.0.1"), "{guardado}");
}
