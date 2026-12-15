//! Integración contra un servidor RDP falso en proceso (`ironrdp-server`): NLA real (CredSSP/NTLM
//! sobre TLS con un certificado autofirmado), un rectángulo recibido y una tecla enviada.
//! No es Windows: demuestra el protocolo, no la compatibilidad con un servidor real.

use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use friki_core::config::RdpQuality;
use friki_rdp::trust::CertTrust;
use friki_rdp::{CertAsker, CertDecision, End, Error, Event, Input, Params};
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, MouseEvent, PixelFormat,
    RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerInputHandler, TlsIdentityCtx,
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

#[derive(Clone)]
struct Handler {
    keys: Keys,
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
        match self.step {
            0 => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.step = 1;
                Ok(Some(update(0, 0, W, H, [0x30, 0x30, 0x30, 255])))
            }
            1 => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.step = 2;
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
        DesktopSize {
            width: W,
            height: H,
        }
    }
    async fn updates(
        &mut self,
        _: ironrdp_server::DisplayContext,
    ) -> ironrdp_server::ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        Ok(Box::new(Updates { step: 0 }))
    }
}

/// Servidor con NLA en un puerto libre. Devuelve la dirección, las teclas recibidas y la tarea.
fn start_server(dir: &std::path::Path) -> Server {
    friki_rdp::init_crypto();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();
    // Puerto libre: se reserva y se suelta justo antes de que el servidor lo abra.
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let keys = Arc::new(Mutex::new(Vec::new()));
    let handler = Handler { keys: keys.clone() };
    // El servidor no es `Send`: se construye y corre en su propio hilo (runtime de un solo hilo).
    let (stop, stopped) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
        let acceptor = identity.make_acceptor().unwrap();
        let mut server = RdpServer::builder()
            .with_addr(addr)
            .with_hybrid(acceptor, identity.pub_key)
            .with_input_handler(handler.clone())
            .with_display_handler(handler)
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
    (addr, keys, stop)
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
    }
}

type Parsed = (u16, u16, u16, u16, Vec<u8>);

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
    tokio::time::sleep(Duration::from_millis(200)).await;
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
    let mut batches = 0;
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
            Event::Frame(b) => {
                batches += 1;
                let rects = parse_batch(&b);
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
    assert!(connected && batches >= 1);
    // Solo viaja lo que cambia: el lote del cambio parcial no repite la pantalla entera.
    let rects = red_batch.unwrap();
    let pixels: usize = rects
        .iter()
        .map(|r| usize::from(r.2) * usize::from(r.3))
        .sum();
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
    tokio::time::sleep(Duration::from_millis(200)).await;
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
