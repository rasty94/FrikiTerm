//! Cursor del servidor: un servidor RDP falso en proceso (`ironrdp-server`) manda punteros con
//! imagen (RGBA y grande), uno de la caché, oculto y por defecto, y se comprueba lo que recibe la
//! interfaz. No es Windows: demuestra el protocolo, no la compatibilidad con un servidor real.

use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use friki_core::config::RdpQuality;
use friki_rdp::pointer::Pointer;
use friki_rdp::trust::CertTrust;
use friki_rdp::{CertAsker, CertDecision, Event, Input, Params};
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, LargePointer, MouseEvent,
    PixelFormat, RGBAPointer, RdpServer, RdpServerDisplay, RdpServerDisplayUpdates,
    RdpServerInputHandler, TlsIdentityCtx,
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const USER: &str = "frikiuser";
const PASS: &str = "s3cr3to-de-prueba";
const W: u16 = 640;
const H: u16 = 480;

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

fn update(x: u16, y: u16, w: u16, h: u16, px: [u8; 4]) -> DisplayUpdate {
    let data: Vec<u8> = (0..usize::from(w) * usize::from(h))
        .flat_map(|_| px)
        .collect();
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
    step: usize,
}

fn ptr(n: u16) -> Vec<u8> {
    // BGRA rojo opaco, como viaja por el cable.
    (0..usize::from(n) * usize::from(n))
        .flat_map(|_| [0u8, 0, 255, 255])
        .collect()
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> ironrdp_server::ServerResult<Option<DisplayUpdate>> {
        // Una actualización cada 300 ms para que cada una llegue en su propio PDU.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let step = self.step;
        self.step += 1;
        Ok(Some(match step {
            0 => update(0, 0, W, H, [0x30, 0x30, 0x30, 255]),
            1 => DisplayUpdate::RGBAPointer(RGBAPointer {
                cache_index: 0,
                width: 8,
                height: 8,
                hot_x: 3,
                hot_y: 2,
                data: ptr(8),
            }),
            2 => DisplayUpdate::CachedPointer(0),
            3 => DisplayUpdate::HidePointer,
            4 => DisplayUpdate::DefaultPointer,
            5 => DisplayUpdate::LargePointer(LargePointer {
                cache_index: 1,
                width: 200,
                height: 200,
                hot_x: 100,
                hot_y: 50,
                data: ptr(200),
            }),
            _ => std::future::pending().await,
        }))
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
        // Esta prueba es del puntero: sin portapapeles.
        clipboard: false,
        audio: false,
        drive: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn el_cursor_del_servidor_llega_a_la_interfaz() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, _keys, server) = start_server(dir.path());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let known = dir.path().join("known_rdp_hosts");
    let asker = Asker {
        answer: CertDecision::AcceptAndSave,
        asked: Arc::default(),
    };
    let (in_tx, in_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let p = params(addr, &known, PASS, RdpQuality::Low);
    let session = tokio::spawn(async move {
        let mut in_rx = in_rx;
        friki_rdp::run(p, asker, &mut in_rx, move |e| ev_tx.send(e).is_ok()).await
    });

    // Se esperan, en orden: imagen 8×8, la misma por id (sin datos), oculto, por defecto, imagen 200×200.
    let mut got = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while got.len() < 5 {
        let ev = tokio::time::timeout_at(deadline, ev_rx.recv())
            .await
            .expect("faltan eventos de cursor")
            .unwrap();
        if let Event::Pointer(p) = ev {
            got.push(p);
        }
    }
    let rgba = |s: &Option<String>| {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(s.as_ref().expect("con datos"))
            .unwrap()
    };
    let Pointer::Image {
        id,
        width,
        height,
        hot_x,
        hot_y,
        rgba: d,
    } = &got[0]
    else {
        panic!("{:?}", got[0])
    };
    assert_eq!((*width, *height, *hot_x, *hot_y), (8, 8, 3, 2));
    let px = rgba(d);
    assert_eq!(px.len(), 8 * 8 * 4);
    assert_eq!(&px[..4], &[255, 0, 0, 255], "rojo opaco en RGBA");
    // Cached: el servidor manda «oculto» + la imagen guardada; llega solo la imagen, sin datos.
    assert!(
        matches!(&got[1], Pointer::Image { id: i, rgba: None, width: 8, .. } if i == id),
        "{:?}",
        got[1]
    );
    assert_eq!(got[2], Pointer::Hidden);
    assert_eq!(got[3], Pointer::Default);
    let Pointer::Image {
        id: id2,
        width,
        height,
        hot_x,
        hot_y,
        rgba: d,
    } = &got[4]
    else {
        panic!("{:?}", got[4])
    };
    assert_ne!(id2, id);
    assert_eq!((*width, *height, *hot_x, *hot_y), (200, 200, 100, 50));
    assert_eq!(rgba(d).len(), 200 * 200 * 4);

    in_tx.send(Input::Close).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(10), session).await;
    let _ = server.send(());
}
