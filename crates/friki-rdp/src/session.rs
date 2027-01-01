//! Conexión y bucle de una sesión RDP. Una sola tarea posee el flujo: lee del servidor, atiende la
//! entrada del usuario y envía a la interfaz (por `emit`) solo los rectángulos que cambian.

use std::future::Future;
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use friki_core::config::RdpQuality;
use ironrdp::cliprdr::backend::ClipboardMessage;
use ironrdp::cliprdr::pdu::{ClipboardFormat, ClipboardFormatId};
use ironrdp::cliprdr::{Cliprdr, CliprdrClient};
use ironrdp::connector::connection_activation::{
    ConnectionActivationFactory, ConnectionActivationState,
};
use ironrdp::connector::{self, ClientConnector, ConnectionResult, Credentials, ServerName};
use ironrdp::core::WriteBuf;
use ironrdp::displaycontrol::client::DisplayControlClient;
use ironrdp::dvc::DrdynvcClient;
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::input::{Database, MouseButton, MousePosition, Operation, WheelRotations};
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType};
use ironrdp::pdu::geometry::InclusiveRectangle;
use ironrdp::pdu::rdp::capability_sets::{
    CodecProperty, MajorPlatformType, client_codecs_capabilities,
};
use ironrdp::pdu::rdp::client_info::{CompressionType, PerformanceFlags, TimezoneInfo};
use ironrdp::rdpdr::Rdpdr;
use ironrdp::rdpsnd::client::{NoopRdpsndBackend, Rdpsnd};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp::svc::SvcProcessorMessages;
use ironrdp_rdpsnd_native::cpal::RdpsndBackend;
use ironrdp_tokio::{FramedWrite as _, NetworkClient, TokioFramed};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::clip::{self, FromBackend, LocalText};
use crate::display;
use crate::drive::{self, Drive};
use crate::i18n::{CATALOG, t};
use crate::keymap;
use crate::quality::{Governor, Measures, Profile, Tuning, initial_profile};
use crate::rects::{Rect, coalesce, encode_batch};
use crate::trust::{self, CertTrust};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", t!(CATALOG, "rdp.error.connect", e = .0))]
    Connect(String),
    /// Usuario o contraseña rechazados (fallo de CredSSP/NLA): la app puede volver a pedirla.
    #[error("{}", t!(CATALOG, "rdp.error.auth", e = .0))]
    Auth(String),
    #[error("{}", t!(CATALOG, "rdp.error.cert_rejected"))]
    CertRejected,
    #[error("{}", t!(CATALOG, "rdp.error.protocol", e = .0))]
    Protocol(String),
    #[error("{0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertDecision {
    Reject,
    AcceptOnce,
    AcceptAndSave,
}

/// Quien decide qué hacer con un certificado desconocido o cambiado (la app lo pregunta al usuario).
pub trait CertAsker: Send + Sync {
    fn ask(
        &self,
        trust: CertTrust,
        host: &str,
        port: u16,
    ) -> impl Future<Output = CertDecision> + Send;
}

pub struct Params {
    pub host: String,
    pub port: u16,
    /// `usuario`, `DOMINIO\usuario` o `usuario@dominio`.
    pub user: String,
    pub password: Zeroizing<String>,
    pub width: u16,
    pub height: u16,
    pub quality: RdpQuality,
    /// Perfil negociado la última vez con este host (solo cuenta en `auto`).
    pub last_profile: Option<RdpQuality>,
    /// Fichero de huellas (`paths::known_rdp_hosts_file()`).
    pub known_hosts: PathBuf,
    pub connect_timeout: Duration,
    /// Portapapeles de texto compartido con el servidor. Desactivado, el canal ni se anuncia.
    pub clipboard: bool,
    /// Reproducir aquí el sonido del servidor.
    pub audio: bool,
    /// Carpeta compartida como unidad; sin ella el canal no se anuncia.
    pub drive: Option<Drive>,
}

/// Entrada del usuario y avisos de la interfaz.
#[derive(Debug, Clone)]
pub enum Input {
    /// `KeyboardEvent.code`.
    Key {
        code: String,
        down: bool,
    },
    MouseMove {
        x: u16,
        y: u16,
    },
    /// `MouseEvent.button` de la web (0 izquierdo, 1 central, 2 derecho, 3 y 4 laterales).
    Button {
        button: u8,
        down: bool,
    },
    /// Positivo = hacia arriba/izquierda; 120 por muesca, como Windows.
    Wheel {
        vertical: bool,
        delta: i16,
    },
    /// Soltar todas las teclas y botones (la ventana pierde el foco).
    ReleaseAll,
    /// La interfaz ha pintado `frames` fotogramas más, con `avg_ms` de media por fotograma.
    Painted {
        frames: u32,
        avg_ms: f64,
    },
    /// La vista ha cambiado de tamaño (píxeles lógicos, ya sin antirrebote): se pide al servidor
    /// ese tamaño si anunció Display Control; si no, se ignora y la vista escala el lienzo.
    Resize {
        width: u32,
        height: u32,
    },
    /// Texto que el usuario tiene ahora en el portapapeles local (se ofrece al servidor).
    Clipboard(String),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Perfil con el que se negoció (no cambia hasta reconectar).
    pub negotiated: &'static str,
    /// Nivel en caliente (fps y agrupado); en `auto` varía.
    pub level: &'static str,
    pub auto: bool,
    pub fps: u32,
    pub rtt_ms: Option<u32>,
    pub kbps: u32,
    /// Fotogramas enviados que la interfaz aún no ha confirmado.
    pub lag_frames: u32,
    /// Ocupación del pintado, en %: coste por fotograma × fotogramas por segundo.
    pub busy_pct: u32,
}

/// Registro de las medidas del regulador para calibrarlo con redes reales: una línea CSV por
/// segundo, solo números y el nombre del perfil. Se activa con `FRIKI_RDP_STATS=<fichero>`; sin
/// la variable no hace nada. No guarda host, usuario, pantalla ni portapapeles.
struct StatsLog {
    file: std::fs::File,
    started: Instant,
}

impl StatsLog {
    const ENV: &'static str = "FRIKI_RDP_STATS";
    const HEADER: &'static str = "t_s,rtt_ms,kbps,fps,lag_frames,busy_pct,negociado,nivel,auto";

    fn from_env() -> Option<Self> {
        let path = std::env::var_os(Self::ENV).filter(|p| !p.is_empty())?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        let empty = file.metadata().map(|m| m.len() == 0).unwrap_or(false);
        // Una sesión nueva en un fichero con datos se separa con una línea de comentario.
        let _ = writeln!(
            file,
            "{}",
            if empty {
                Self::HEADER
            } else {
                "# sesion nueva"
            }
        );
        Some(Self {
            file,
            started: Instant::now(),
        })
    }

    fn write(&mut self, s: &Stats) {
        let t = self.started.elapsed().as_secs();
        let _ = writeln!(self.file, "{}", stats_line(t, s));
    }
}

fn stats_line(t_s: u64, s: &Stats) -> String {
    format!(
        "{t_s},{},{},{},{},{},{},{},{}",
        s.rtt_ms.map_or(String::new(), |v| v.to_string()),
        s.kbps,
        s.fps,
        s.lag_frames,
        s.busy_pct,
        s.negotiated,
        s.level,
        u8::from(s.auto),
    )
}

#[derive(Debug)]
pub enum Event {
    Connected {
        width: u16,
        height: u16,
        negotiated: Profile,
    },
    /// Lote binario de rectángulos (ver `rects`).
    Frame(Vec<u8>),
    /// El servidor ha cambiado la resolución (nueva activación): el lote siguiente ya es de este
    /// tamaño. La interfaz lo recibe como mensaje de `rects::encode_resize` por el canal de lotes.
    Resized {
        width: u16,
        height: u16,
    },
    /// Con `true`, el servidor admite Display Control y `Input::Resize` cambia la resolución;
    /// con `false` (hasta que se sepa) la vista debe escalar el lienzo.
    DynamicResize(bool),
    /// El servidor ha copiado este texto (ya acotado): hay que ponerlo en el portapapeles local.
    ClipboardText(String),
    Stats(Stats),
    /// Cambio del cursor del servidor (ver `pointer`).
    Pointer(crate::pointer::Pointer),
    /// Perfil con el que terminó la sesión (para recordarlo en `auto`).
    Ended {
        level: Profile,
    },
}

#[derive(Debug)]
pub enum End {
    /// Lo pidió el usuario.
    Closed,
    /// Lo terminó el servidor (cierre de sesión, desconexión del administrador…).
    Server(String),
}

/// Área máxima del escritorio que se acepta del servidor: 8K UHD (7680x4320, unos 130 MiB de
/// framebuffer RGBA). El tamaño lo decide el servidor, y sin cota un valor de 65535x65535
/// reservaría ~17 GB.
const MAX_AREA: u32 = 8192 * 4320;

/// Valida el tamaño que anuncia el servidor ANTES de reservar la imagen: cada dimensión dentro de
/// los límites de Display Control y el área bajo `MAX_AREA`.
fn checked_size(w: u16, h: u16) -> Result<(u16, u16), Error> {
    let dim = display::MIN_DIM..=display::MAX_DIM;
    if !dim.contains(&u32::from(w))
        || !dim.contains(&u32::from(h))
        || u32::from(w) * u32::from(h) > MAX_AREA
    {
        return Err(Error::Protocol(t!(
            CATALOG,
            "rdp.bad_desktop",
            w = w,
            h = h
        )));
    }
    Ok((w, h))
}

fn proto<E: std::fmt::Display>(e: E) -> Error {
    Error::Protocol(e.to_string())
}

fn split_user(user: &str) -> (String, Option<String>) {
    match user.split_once('\\') {
        Some((d, u)) if !d.is_empty() && !u.is_empty() => (u.to_string(), Some(d.to_string())),
        _ => (user.to_string(), None),
    }
}

#[allow(deprecated)] // un literal de `Config` debe nombrar todos los campos, también el obsoleto
fn connector_config(p: &Params, profile: Profile) -> Result<connector::Config, Error> {
    let neg = profile.negotiation();
    let (username, domain) = split_user(&p.user);
    let mut codecs = client_codecs_capabilities(&[if neg.remotefx {
        "remotefx:on"
    } else {
        "remotefx:off"
    }])
    .map_err(Error::Unsupported)?;
    // Otras funciones de Cargo del grafo (QOI, QOIZ) pueden añadir códecs que el `ironrdp-session`
    // de este crate no descodifica: se anuncia solo RemoteFX.
    codecs
        .0
        .retain(|c| matches!(c.property, CodecProperty::RemoteFx(_)));
    Ok(connector::Config {
        credentials: Credentials::UsernamePassword {
            username,
            password: p.password.to_string(),
        },
        domain,
        // NLA (CredSSP) obligatoria; ni TLS suelto ni la seguridad RDP antigua (RC4).
        enable_tls: false,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_layout: 0,
        keyboard_functional_keys_count: 12,
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        dig_product_id: String::new(),
        desktop_size: connector::DesktopSize {
            width: p.width,
            height: p.height,
        },
        monitor_layout: None,
        bitmap: Some(connector::BitmapConfig {
            lossy_compression: true,
            color_depth: neg.color_depth,
            codecs,
            drawing_orders: false,
        }),
        client_build: 0,
        client_name: "FrikiTerm".to_owned(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        platform: platform(),
        // El cursor llega como evento aparte (`Event::Pointer`), no dibujado en el fotograma.
        enable_server_pointer: true,
        request_data: None,
        autologon: false,
        enable_audio_playback: p.audio,
        enable_audio_capture: false,
        audio_playback_mode: None,
        compression_type: Some(CompressionType::Rdp61),
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: ironrdp::pdu::gcc::RdpVersion::V5_PLUS,
        performance_flags: PerformanceFlags::from_bits_truncate(neg.perf_flags),
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        hardware_id: None,
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: ironrdp::pdu::rdp::capability_sets::RailSupportLevel::empty(),
    })
}

fn platform() -> MajorPlatformType {
    if cfg!(windows) {
        MajorPlatformType::WINDOWS
    } else if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else {
        MajorPlatformType::UNIX
    }
}

/// CredSSP con NTLM no necesita red (solo Kerberos habla con un KDC, y no se admite).
struct NoNetwork;

impl NetworkClient for NoNetwork {
    async fn send(
        &mut self,
        _: &ironrdp::connector::sspi::generator::NetworkRequest,
    ) -> connector::ConnectorResult<Vec<u8>> {
        Err(connector::general_err!(
            "Kerberos no está soportado: solo NTLM"
        ))
    }
}

fn connect_error(e: connector::ConnectorError) -> Error {
    match e.kind() {
        connector::ConnectorErrorKind::Credssp(_) | connector::ConnectorErrorKind::AccessDenied => {
            Error::Auth(e.to_string())
        }
        _ => Error::Connect(e.to_string()),
    }
}

type Stream<S> = ironrdp_tls::TlsStream<S>;
/// Portapapeles activo: lo que manda el backend y el texto local que ofrece.
type Clip = (mpsc::UnboundedReceiver<FromBackend>, LocalText);

/// Fija aws-lc-rs como proveedor criptográfico de rustls del proceso. Hace falta porque otros
/// crates del grafo activan `ring` a la vez y rustls no sabe elegir solo. Idempotente; si otro
/// código ya fijó uno, se respeta.
pub fn init_crypto() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

/// Flujo sobre el que va RDP: un socket TCP o un canal de un bastión SSH.
pub trait Transport: AsyncRead + AsyncWrite + Unpin + Send + Sync + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync + 'static> Transport for T {}

/// Abre el TCP hacia `p.host:p.port` con el plazo de conexión y sin retardo de Nagle.
async fn dial(p: &Params) -> Result<TcpStream, Error> {
    let tcp = tokio::time::timeout(
        p.connect_timeout,
        TcpStream::connect((p.host.as_str(), p.port)),
    )
    .await
    .map_err(|_| Error::Connect(t!(CATALOG, "rdp.timeout")))?
    .map_err(|e| Error::Connect(e.to_string()))?;
    tcp.set_nodelay(true).ok();
    Ok(tcp)
}

/// Conecta sobre `tcp` (ya abierto hacia el destino), comprueba el certificado y autentica por
/// NLA. `p.host` y `p.port` son el destino real aunque el flujo sea un túnel: la huella y el SNI
/// van con él.
async fn connect<A: CertAsker, S: Transport>(
    tcp: S,
    client_addr: SocketAddr,
    p: &Params,
    asker: &A,
    profile: Profile,
) -> Result<(ConnectionResult, TokioFramed<Stream<S>>, Option<Clip>), Error> {
    init_crypto();
    let config = connector_config(p, profile)?;
    let mut framed = TokioFramed::new(tcp);
    let mut connector = ClientConnector::new(config, client_addr);
    // Canal dinámico de Display Control (cambiar la resolución sin reconectar).
    connector.attach_static_channel(
        DrdynvcClient::new().with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new()))),
    );
    let clip = p.clipboard.then(|| {
        let (tx, rx) = mpsc::unbounded_channel();
        let local = LocalText::default();
        connector.attach_static_channel(Cliprdr::new(Box::new(clip::Backend::new(
            tx,
            local.clone(),
        ))));
        (rx, local)
    });
    // Windows solo abre `rdpdr` si el cliente anuncia también `rdpsnd`: con unidad y sin sonido
    // va un `rdpsnd` que no reproduce nada.
    if p.audio {
        connector.attach_static_channel(Rdpsnd::new(Box::new(RdpsndBackend::new())));
    } else if p.drive.is_some() {
        connector.attach_static_channel(Rdpsnd::new(Box::new(NoopRdpsndBackend)));
    }
    if let Some(d) = &p.drive {
        connector.attach_static_channel(drive::channel(d)?);
    }
    let should_upgrade = tokio::time::timeout(
        p.connect_timeout,
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await
    .map_err(|_| Error::Connect(t!(CATALOG, "rdp.timeout_negotiation")))?
    .map_err(connect_error)?;

    // La validación de la cadena TLS se sustituye por la huella (TOFU), y se hace antes de
    // enviar nada sensible: las credenciales viajan en CredSSP, dentro de `connect_finalize`.
    let (tls, cert) = tokio::time::timeout(
        p.connect_timeout,
        ironrdp_tls::upgrade_with_certificate_validation(
            framed.into_inner_no_leftover(),
            &p.host,
            ironrdp_tls::CertificateValidation::DangerouslyAcceptInvalidCertificate,
        ),
    )
    .await
    .map_err(|_| Error::Connect(t!(CATALOG, "rdp.timeout_negotiation")))?
    .map_err(|e| Error::Connect(format!("TLS: {e}")))?;
    let der = {
        use x509_cert::der::Encode as _;
        cert.to_der().map_err(proto)?
    };
    check_cert(p, asker, &der).await?;
    let server_public_key = ironrdp_tls::extract_tls_server_public_key(&cert)
        .ok_or_else(|| Error::Protocol(t!(CATALOG, "rdp.cert_no_key")))?
        .to_owned();

    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let mut framed = TokioFramed::new(tls);
    let outcome = tokio::time::timeout(
        Duration::from_secs(30),
        ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut NoNetwork,
            ServerName::new(p.host.clone()),
            server_public_key,
            None,
        ),
    )
    .await
    .map_err(|_| Error::Connect(t!(CATALOG, "rdp.timeout_auth")))?
    .map_err(connect_error)?
    .into_connected()
    .map_err(|_| Error::Unsupported(t!(CATALOG, "rdp.redirect")))?;
    Ok((outcome, framed, clip))
}

async fn check_cert<A: CertAsker>(p: &Params, asker: &A, der: &[u8]) -> Result<(), Error> {
    let trust = trust::check(&p.known_hosts, &p.host, p.port, der).map_err(proto)?;
    if trust == CertTrust::Known {
        return Ok(());
    }
    if trust == CertTrust::Revoked {
        return Err(Error::CertRejected);
    }
    // Como en SSH (`friki_ssh::verifier`): un certificado cambiado se acepta solo esta vez y
    // nunca se guarda; si no, el antiguo y el nuevo quedarían de confianza a la vez.
    let changed = matches!(trust, CertTrust::Changed { .. });
    match asker.ask(trust, &p.host, p.port).await {
        CertDecision::Reject => Err(Error::CertRejected),
        CertDecision::AcceptOnce => Ok(()),
        CertDecision::AcceptAndSave if changed => Ok(()),
        CertDecision::AcceptAndSave => {
            trust::remember(&p.known_hosts, &p.host, p.port, der).map_err(proto)
        }
    }
}

fn to_rect(r: &InclusiveRectangle) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        w: r.right.saturating_sub(r.left).saturating_add(1),
        h: r.bottom.saturating_sub(r.top).saturating_add(1),
    }
}

/// Traduce una orden de la interfaz a eventos de entrada rápida de RDP. Vacío si no aplica
/// (tecla sin equivalente, botón desconocido).
fn apply_input(
    db: &mut Database,
    input: Input,
    width: u16,
    height: u16,
) -> Vec<ironrdp::pdu::input::fast_path::FastPathInputEvent> {
    let ops: Vec<Operation> = match input {
        Input::Key { code, down } => keymap::scancode(&code)
            .map(|s| {
                vec![if down {
                    Operation::KeyPressed(s)
                } else {
                    Operation::KeyReleased(s)
                }]
            })
            .unwrap_or_default(),
        Input::MouseMove { x, y } => vec![Operation::MouseMove(MousePosition {
            x: x.min(width.saturating_sub(1)),
            y: y.min(height.saturating_sub(1)),
        })],
        Input::Button { button, down } => MouseButton::from_web_button(button)
            .map(|b| {
                vec![if down {
                    Operation::MouseButtonPressed(b)
                } else {
                    Operation::MouseButtonReleased(b)
                }]
            })
            .unwrap_or_default(),
        Input::Wheel { vertical, delta } => {
            vec![Operation::WheelRotations(WheelRotations {
                is_vertical: vertical,
                rotation_units: delta,
            })]
        }
        Input::ReleaseAll => return db.release_all().into_vec(),
        Input::Painted { .. } | Input::Resize { .. } | Input::Clipboard(_) | Input::Close => {
            Vec::new()
        }
    };
    db.apply(ops).into_vec()
}

async fn recv_clip(rx: &mut Option<mpsc::UnboundedReceiver<FromBackend>>) -> Option<FromBackend> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Respuestas de la unidad compartida que han quedado pendientes.
fn drive_frame(stage: &mut ActiveStage) -> Result<Option<Vec<u8>>, Error> {
    let Some(c) = stage.get_svc_processor_mut::<Rdpdr>() else {
        return Ok(None);
    };
    let messages = c.poll_deferred_messages().map_err(proto)?;
    if messages.is_empty() {
        return Ok(None);
    }
    stage
        .process_svc_processor_messages(SvcProcessorMessages::<Rdpdr>::new(messages))
        .map(Some)
        .map_err(proto)
}

/// Codifica un mensaje del portapapeles. `Ok(None)` si no hay canal o aún no está listo para eso
/// (solo la primera lista de formatos puede ir antes; `only_ready` la exige también): un mensaje
/// suelto de una sesión anterior se descarta en vez de cortar la sesión.
fn clip_frame(
    stage: &mut ActiveStage,
    msg: ClipboardMessage,
    only_ready: bool,
) -> Result<Option<Vec<u8>>, Error> {
    let Some(c) = stage.get_svc_processor_mut::<CliprdrClient>() else {
        return Ok(None);
    };
    let ready = c.is_ready();
    let out = match msg {
        ClipboardMessage::SendInitiateCopy(f) if ready || !only_ready => c.initiate_copy(&f),
        ClipboardMessage::SendFormatData(r) if ready => c.submit_format_data(r),
        ClipboardMessage::SendInitiatePaste(f) if ready => c.initiate_paste(f),
        _ => return Ok(None),
    }
    .map_err(proto)?;
    stage
        .process_svc_processor_messages(out)
        .map(Some)
        .map_err(proto)
}

/// Escribe al servidor con plazo: si deja de leer, la sesión no se queda colgada sin atender nada.
async fn send<S: Transport>(framed: &mut TokioFramed<S>, frame: &[u8]) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(30), framed.write_all(frame))
        .await
        .map_err(|_| Error::Protocol(t!(CATALOG, "rdp.timeout_write")))?
        .map_err(|e| Error::Protocol(e.to_string()))
}

/// Deactivation-Reactivation Sequence (MS-RDPBCGR 1.3.1.3): el servidor renegocia capacidades y
/// pantalla con la sesión en marcha. Devuelve el tamaño nuevo del escritorio.
async fn reactivate<S: Transport>(
    stage: &mut ActiveStage,
    factory: &ConnectionActivationFactory,
    framed: &mut TokioFramed<Stream<S>>,
) -> Result<(u16, u16), Error> {
    let mut seq = factory.create();
    let mut buf = WriteBuf::new();
    let steps = async {
        loop {
            ironrdp_tokio::single_sequence_step(framed, &mut seq, &mut buf)
                .await
                .map_err(proto)?;
            match seq.connection_activation_state() {
                ConnectionActivationState::Finalized {
                    desktop_size,
                    share_id,
                    enable_server_pointer,
                    pointer_software_rendering,
                    static_channel_chunk_size,
                    ..
                } => {
                    if !stage.reactivate(
                        seq.io_channel_id(),
                        seq.user_channel_id(),
                        share_id,
                        enable_server_pointer,
                        pointer_software_rendering,
                        static_channel_chunk_size,
                    ) {
                        return Err(Error::Protocol(t!(CATALOG, "rdp.bad_chunk")));
                    }
                    return Ok((desktop_size.width, desktop_size.height));
                }
                ConnectionActivationState::Redirected { .. } => {
                    return Err(Error::Unsupported(t!(CATALOG, "rdp.redirect")));
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), steps)
        .await
        .map_err(|_| Error::Protocol(t!(CATALOG, "rdp.timeout_resize")))?
}

/// Medidas acumuladas entre dos muestras.
#[derive(Default)]
struct Window {
    bytes: u64,
    frames: u32,
    decode: Duration,
    paint_ms_sum: f64,
    painted: u32,
}

/// Sesión completa: conecta y bombea hasta que se cierra. `emit` devuelve `false` si la interfaz
/// ya no escucha (se cierra la sesión). `input` se presta para que la app pueda reintentar la
/// conexión (p. ej. con otra contraseña) sin perder la cola de entrada.
pub async fn run<A: CertAsker>(
    p: Params,
    asker: A,
    input: &mut mpsc::UnboundedReceiver<Input>,
    emit: impl FnMut(Event) -> bool + Send,
) -> Result<End, Error> {
    let t0 = Instant::now();
    let tcp = dial(&p).await?;
    let rtt = t0.elapsed();
    let client_addr = tcp
        .local_addr()
        .map_err(|e| Error::Connect(e.to_string()))?;
    run_over(tcp, client_addr, rtt, p, asker, input, emit).await
}

/// Como `run`, pero sobre un flujo ya abierto hacia el escritorio (p. ej. un canal `direct-tcpip`
/// de un bastión SSH). `p.host` y `p.port` siguen siendo el destino real: la huella del
/// certificado se guarda con ese nombre. `client_addr` va a la PDU de información del cliente y
/// `connect_rtt` es la latencia de abrir el flujo (solo afina el perfil `auto`).
pub async fn run_over<A: CertAsker, S: Transport>(
    tcp: S,
    client_addr: SocketAddr,
    connect_rtt: Duration,
    p: Params,
    asker: A,
    input: &mut mpsc::UnboundedReceiver<Input>,
    mut emit: impl FnMut(Event) -> bool + Send,
) -> Result<End, Error> {
    // El perfil de la medida inicial necesita la latencia, que sale de conectar: se conecta primero
    // con el perfil que dé lo recordado o, sin eso, el intermedio; la medida solo afina el nivel
    // en caliente. Un perfil fijo o recordado se negocia tal cual.
    let profile = initial_profile(p.quality, p.last_profile, None);
    let (conn, mut framed, clip) = connect(tcp, client_addr, &p, &asker, profile).await?;
    let factory = conn.activation_factory.clone();
    let (mut clip_rx, clip_local) = match clip {
        Some((rx, local)) => (Some(rx), Some(local)),
        None => (None, None),
    };
    let mut dynamic = false;
    // El backend de unidades de Windows completa algunas peticiones más tarde: se recogen.
    let deferred_drive = cfg!(windows) && p.drive.is_some();
    let mut drive_poll = tokio::time::interval(Duration::from_millis(50));
    drive_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let auto = p.quality == RdpQuality::Auto;
    // En `auto` sin historial, la latencia medida corrige el nivel en caliente de partida.
    let start_level = if auto && p.last_profile.is_none() {
        initial_profile(RdpQuality::Auto, None, Some(connect_rtt))
    } else {
        profile
    };
    let mut gov = Governor::new(start_level);
    let mut tuning: Tuning = start_level.tuning();

    let (w, h) = checked_size(conn.desktop_size.width, conn.desktop_size.height)?;
    if !emit(Event::Connected {
        width: w,
        height: h,
        negotiated: profile,
    }) {
        return Ok(End::Closed);
    }
    let mut image = DecodedImage::new(PixelFormat::RgbA32, w, h);
    let mut stage: ActiveStage = ActiveStageBuilder {
        static_channels: conn.static_channels,
        user_channel_id: conn.user_channel_id,
        io_channel_id: conn.io_channel_id,
        message_channel_id: conn.message_channel_id,
        share_id: conn.share_id,
        compression_type: conn.compression_type,
        enable_server_pointer: conn.enable_server_pointer,
        pointer_software_rendering: conn.pointer_software_rendering,
    }
    .build();

    let mut cursor = crate::pointer::Tracker::default();
    let mut db = Database::new();
    let mut pending: Vec<Rect> = Vec::new();
    let mut last_flush = Instant::now();
    let mut win = Window::default();
    let (mut sent_total, mut painted_total) = (0u64, 0u64);
    let mut rtt_ms: Option<f64> = Some(connect_rtt.as_secs_f64() * 1000.0);
    let mut probe: Option<Instant> = None;
    let mut stats_log = StatsLog::from_env();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut tick_at = Instant::now();

    let end = 'main: loop {
        let flush_in = (!pending.is_empty()).then(|| {
            (last_flush + Duration::from_secs_f64(1.0 / f64::from(tuning.fps.max(1))))
                .saturating_duration_since(Instant::now())
        });
        tokio::select! {
            pdu = framed.read_pdu() => {
                let (action, payload) = pdu.map_err(|e| Error::Protocol(t!(CATALOG, "rdp.read", e = e)))?;
                win.bytes += payload.len() as u64;
                let t = Instant::now();
                let mut gu: Vec<InclusiveRectangle> = Vec::new();
                let mut deactivated = false;
                let mut ptr = Vec::new();
                let outs = stage
                    .process(&mut image, action, &payload, framed.last_read_at())
                    .map_err(proto)?;
                win.decode += t.elapsed();
                for out in outs {
                    match out {
                        ActiveStageOutput::ResponseFrame(f) if !f.is_empty() => {
                            send(&mut framed, &f).await?;
                        }
                        ActiveStageOutput::Terminate(reason) => break 'main End::Server(format!("{reason:?}")),
                        ActiveStageOutput::GraphicsUpdate(r) => {
                            gu.push(r);
                        }
                        ActiveStageOutput::DeactivateAll => deactivated = true,
                        ActiveStageOutput::PointerBitmap(p) => ptr.push(cursor.image(p)),
                        ActiveStageOutput::PointerDefault => ptr.push(crate::pointer::Pointer::Default),
                        ActiveStageOutput::PointerHidden => ptr.push(crate::pointer::Pointer::Hidden),
                        _ => {}
                    }
                }
                for p in crate::pointer::coalesce(ptr) {
                    if !emit(Event::Pointer(p)) {
                        break 'main End::Closed;
                    }
                }
                if deactivated {
                    // Cambio de resolución del servidor (lo pidió el cliente o no): se renegocia la
                    // activación sin cortar la sesión y el lienzo pasa al tamaño nuevo.
                    let (nw, nh) = reactivate(&mut stage, &factory, &mut framed).await?;
                    let (nw, nh) = checked_size(nw, nh)?;
                    image = DecodedImage::new(PixelFormat::RgbA32, nw, nh);
                    pending.clear();
                    gu.clear();
                    if !emit(Event::Resized { width: nw, height: nh }) {
                        break 'main End::Closed;
                    }
                }
                if !dynamic && stage.display_control_ready() == Some(true) {
                    dynamic = true;
                    if !emit(Event::DynamicResize(true)) {
                        break 'main End::Closed;
                    }
                }
                for r in &gu {
                    if let Some(r) = to_rect(r).clip(image.width(), image.height()) {
                        pending.push(r);
                    }
                }
                if !pending.is_empty()
                    && let Some(t0) = probe.take()
                {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    if ms < 3000.0 {
                        rtt_ms = Some(rtt_ms.map_or(ms, |old| old * 0.7 + ms * 0.3));
                    }
                }
            }
            cmd = input.recv() => {
                let Some(cmd) = cmd else { break End::Closed };
                match cmd {
                    Input::Close => break 'main End::Closed,
                    Input::Resize { width, height } => {
                        let max_area = stage.display_control_capabilities().map(|c| c.max_monitor_area());
                        let (w, h) = display::fit_size(width, height, max_area);
                        if (w, h) != (image.width(), image.height())
                            && let Some(frame) = stage.encode_resize(u32::from(w), u32::from(h), None, None)
                        {
                            send(&mut framed, &frame.map_err(proto)?).await?;
                        }
                    }
                    Input::Clipboard(text) => {
                        if let Some(local) = &clip_local
                            && clip::outgoing_ok(&text)
                        {
                            *local.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
                            // Si el canal aún no está listo, `on_ready` lo ofrece.
                            let offer = ClipboardMessage::SendInitiateCopy(vec![ClipboardFormat::new(
                                ClipboardFormatId::CF_UNICODETEXT,
                            )]);
                            if let Some(f) = clip_frame(&mut stage, offer, true)? {
                                send(&mut framed, &f).await?;
                            }
                        }
                    }
                    Input::Painted { frames, avg_ms } => {
                        win.painted += frames;
                        win.paint_ms_sum += avg_ms * f64::from(frames);
                        painted_total += u64::from(frames);
                    }
                    other => {
                        let is_press = matches!(other, Input::Key { down: true, .. } | Input::Button { down: true, .. });
                        let events = apply_input(&mut db, other, image.width(), image.height());
                        if !events.is_empty() {
                            if is_press && probe.is_none() {
                                probe = Some(Instant::now());
                            }
                            let outs = stage.process_fastpath_input(&mut image, &events).map_err(proto)?;
                            for out in outs {
                                if let ActiveStageOutput::ResponseFrame(f) = out {
                                    send(&mut framed, &f).await?;
                                }
                            }
                            // Con el puntero por software, moverlo puede cambiar píxeles.
                            for r in stage.take_damage_regions() {
                                if let Some(r) = to_rect(&r).clip(image.width(), image.height()) {
                                    pending.push(r);
                                }
                            }
                        }
                    }
                }
            }
            msg = recv_clip(&mut clip_rx) => {
                match msg {
                    Some(FromBackend::Msg(m)) => {
                        if let Some(f) = clip_frame(&mut stage, m, false)? {
                            send(&mut framed, &f).await?;
                        }
                    }
                    Some(FromBackend::Text(t)) => {
                        if !emit(Event::ClipboardText(t)) {
                            break 'main End::Closed;
                        }
                    }
                    // El canal se cierra con el backend (no pasa antes del final de la sesión).
                    None => clip_rx = None,
                }
            }
            () = tokio::time::sleep(flush_in.unwrap_or(Duration::from_secs(3600))), if flush_in.is_some() => {
                let rects = coalesce(std::mem::take(&mut pending), tuning.merge);
                let t = Instant::now();
                let batch = encode_batch(image.data(), image.stride(), &rects);
                win.decode += t.elapsed();
                win.frames += 1;
                sent_total += 1;
                last_flush = Instant::now();
                if !emit(Event::Frame(batch)) {
                    break 'main End::Closed;
                }
            }
            _ = drive_poll.tick(), if deferred_drive => {
                if let Some(f) = drive_frame(&mut stage)? {
                    send(&mut framed, &f).await?;
                }
            }
            _ = tick.tick() => {
                let secs = tick_at.elapsed().as_secs_f64().max(0.001);
                tick_at = Instant::now();
                let frames = f64::from(win.frames);
                let per_frame_ms = if win.frames > 0 {
                    win.decode.as_secs_f64() * 1000.0 / frames
                        + if win.painted > 0 { win.paint_ms_sum / f64::from(win.painted) } else { 0.0 }
                } else {
                    0.0
                };
                let m = Measures {
                    rtt_ms,
                    bytes_per_sec: win.bytes as f64 / secs,
                    frame_cost_ms: per_frame_ms,
                    fps_out: frames / secs,
                    lag_frames: u32::try_from(sent_total.saturating_sub(painted_total)).unwrap_or(u32::MAX),
                };
                if auto {
                    tuning = gov.step(&m);
                }
                let stats = Stats {
                    negotiated: profile.label(),
                    level: gov.level().label(),
                    auto,
                    fps: m.fps_out.round() as u32,
                    rtt_ms: rtt_ms.map(|v| v.round() as u32),
                    kbps: (m.bytes_per_sec * 8.0 / 1000.0).round() as u32,
                    lag_frames: m.lag_frames,
                    busy_pct: (m.busy() * 100.0).round() as u32,
                };
                if let Some(log) = stats_log.as_mut() {
                    log.write(&stats);
                }
                win = Window::default();
                if !emit(Event::Stats(stats)) {
                    break 'main End::Closed;
                }
            }
        }
    };
    if matches!(end, End::Closed) {
        // Cierre ordenado; si el servidor ya no escucha, da igual.
        if let Ok(outs) = stage.graceful_shutdown() {
            for out in outs {
                if let ActiveStageOutput::ResponseFrame(f) = out {
                    let _ = send(&mut framed, &f).await;
                }
            }
        }
    }
    let _ = emit(Event::Ended { level: gov.level() });
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Acepta siempre y pide guardar.
    struct Guardar;
    impl CertAsker for Guardar {
        async fn ask(&self, _: CertTrust, _: &str, _: u16) -> CertDecision {
            CertDecision::AcceptAndSave
        }
    }

    #[test]
    fn el_tamano_del_servidor_se_valida_antes_de_reservar() {
        // Dentro.
        assert_eq!(checked_size(1920, 1080).unwrap(), (1920, 1080));
        assert_eq!(checked_size(200, 200).unwrap(), (200, 200));
        assert_eq!(checked_size(7680, 4320).unwrap(), (7680, 4320));
        // Fuera por dimensión.
        for (w, h) in [
            (0, 600),
            (800, 0),
            (199, 600),
            (800, 199),
            (8193, 600),
            (800, 8193),
        ] {
            assert!(
                matches!(checked_size(w, h), Err(Error::Protocol(_))),
                "{w}x{h}"
            );
        }
        // Fuera por área, con las dos dimensiones dentro de límites (8192x8192 = 67 Mpx).
        assert!(matches!(checked_size(8192, 8192), Err(Error::Protocol(_))));
        assert!(matches!(
            checked_size(u16::MAX, u16::MAX),
            Err(Error::Protocol(_))
        ));
    }

    fn params() -> Params {
        Params {
            host: "win".into(),
            port: 3389,
            user: "u".into(),
            password: Zeroizing::new(String::new()),
            width: 800,
            height: 600,
            quality: RdpQuality::Auto,
            last_profile: None,
            known_hosts: Default::default(),
            connect_timeout: Duration::from_secs(1),
            clipboard: true,
            audio: false,
            drive: None,
        }
    }

    #[tokio::test]
    async fn certificado_cambiado_aceptado_no_se_guarda() {
        let d = tempfile::tempdir().unwrap();
        let p = Params {
            known_hosts: d.path().join("known_rdp_hosts"),
            ..params()
        };
        let guardar = Guardar;
        check_cert(&p, &guardar, b"cert-a").await.unwrap();
        check_cert(&p, &guardar, b"cert-b").await.unwrap();
        let estado = trust::check(&p.known_hosts, "win", 3389, b"cert-b").unwrap();
        assert!(matches!(estado, CertTrust::Changed { .. }), "{estado:?}");
    }

    #[test]
    fn la_linea_del_registro_de_medidas_solo_lleva_numeros_y_perfiles() {
        let s = Stats {
            negotiated: "medium",
            level: "low",
            auto: true,
            fps: 9,
            rtt_ms: Some(83),
            kbps: 300,
            lag_frames: 1,
            busy_pct: 2,
        };
        assert_eq!(stats_line(12, &s), "12,83,300,9,1,2,medium,low,1");
        assert_eq!(
            stats_line(0, &Stats { rtt_ms: None, ..s }),
            "0,,300,9,1,2,medium,low,1"
        );
    }

    /// Servidor que acepta TLS en la negociación y después calla.
    #[tokio::test]
    async fn un_tls_que_no_contesta_caduca() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf).await.unwrap();
            // Confirmación X.224 con `RDP_NEG_RSP` y CredSSP (HYBRID).
            let _ = s
                .write_all(&[3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0, 2, 0, 0, 0])
                .await;
            while s.read(&mut buf).await.unwrap_or(0) > 0 {}
        });
        let d = tempfile::tempdir().unwrap();
        let p = Params {
            host: "127.0.0.1".into(),
            port,
            known_hosts: d.path().join("known_rdp_hosts"),
            ..params()
        };
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let r = tokio::time::timeout(Duration::from_secs(10), run(p, Guardar, &mut rx, |_| true))
            .await
            .expect("sin plazo en el TLS");
        assert!(matches!(r, Err(Error::Connect(_))), "{:?}", r.err());
    }

    #[tokio::test(start_paused = true)]
    async fn una_escritura_que_nadie_lee_caduca() {
        let (a, _b) = tokio::io::duplex(1);
        let mut framed = TokioFramed::new(a);
        let r = tokio::time::timeout(Duration::from_secs(300), send(&mut framed, b"datos"))
            .await
            .expect("sin plazo en la escritura");
        assert!(matches!(r, Err(Error::Protocol(_))));
    }
}
