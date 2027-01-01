//! FTP y FTPS (explícito, `AUTH TLS`, o implícito) con verificación de certificado obligatoria.
//!
//! Una conexión de control (tras un `Mutex`) atiende los comandos de metadatos; cada
//! `open_read`/`open_write` usa otra, así las transferencias no bloquean el resto de operaciones
//! ni se pisan entre sí. Las de transferencia que acaban bien se reutilizan: con muchos ficheros
//! pequeños, conectar e identificarse cuesta más que copiarlos.

use crate::i18n::{CATALOG, t};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, UNIX_EPOCH};

use friki_core::config::{FtpSecurity, TlsRevocation};
use friki_core::tls::{Degraded, revocation_verifier, soft_notice};
use suppaftp::list::{File, ListParser, PosixPexQuery};
use suppaftp::tokio::{AsyncRustlsConnector, ImplAsyncFtpStream, TransferStream};
use suppaftp::types::FileType as TransferType;
use suppaftp::{FtpError, Mode, Status};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Mutex;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::client::{Resumption, WebPkiServerVerifier};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::version::{TLS12, TLS13};
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore,
    SignatureScheme,
};

use crate::{Entry, Error, Kind, Reader, RemoteFs, Result, Writer, join, safe_name};

type Stream = ImplAsyncFtpStream<suppaftp::tokio::AsyncRustlsStream>;
type Transfer = TransferStream<suppaftp::tokio::AsyncRustlsStream>;

const TIMEOUT: Duration = Duration::from_secs(20);
/// Sin uso más de esto, la conexión de control se comprueba antes de mandarle una orden.
const PROBE_AFTER: Duration = Duration::from_secs(15);
/// Una conexión de transferencia parada más de esto no se reutiliza.
const REUSE_WITHIN: Duration = Duration::from_secs(10);
/// Muchos equipos admiten pocas conexiones por cliente (con dos trabajos a la vez son cuatro).
const PARALLEL_FILES: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpOptions {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub security: FtpSecurity,
    /// Modo pasivo (por defecto).
    pub passive: bool,
    /// Juego de caracteres de nombres y órdenes (etiqueta de `SessionConfig::encoding`). Los
    /// servidores antiguos no usan UTF-8.
    pub encoding: String,
    /// Revocación por CRL (desactivada por defecto).
    pub tls_revocation: TlsRevocation,
    /// Certificado (DER) que el usuario aceptó por su huella: vale aunque no lo firme una autoridad
    /// conocida. Cualquier otro que no pase la verificación da [`Error::UntrustedCert`].
    pub trusted_cert: Option<Vec<u8>>,
}

/// Conecta. La contraseña solo se manda con el certificado ya verificado.
pub async fn open(opts: &FtpOptions, password: &str) -> Result<Box<dyn RemoteFs>> {
    let tls = match opts.security {
        FtpSecurity::Plain => None,
        _ => Some(Tls::new(opts)?),
    };
    let dial = Dial {
        opts: opts.clone(),
        password: friki_ssh::Zeroizing::new(password.to_string()),
        tls,
    };
    let mut ctl = dial.connect().await?;
    let feat = ctl.feat().await.unwrap_or_default();
    let has = |name: &str| feat.keys().any(|k| k.eq_ignore_ascii_case(name));
    Ok(Box::new(Ftp {
        // MLSD solo si el servidor lo anuncia en FEAT (MLST); si no, LIST.
        mlsd: has("MLST"),
        mfmt: has("MFMT"),
        dial,
        ctl: Mutex::new(Ctl {
            s: ctl,
            clean: true,
            used: Instant::now(),
        }),
        idle: Pool::default(),
    }))
}

/// Raíces de confianza del sistema; error si no hay ninguna.
fn native_roots() -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    let (added, _) = roots.add_parsable_certificates(native.certs);
    if added == 0 {
        return Err(Error::Protocol(t!(CATALOG, "xfer.ftp.no_roots")));
    }
    Ok(roots)
}

type Rejected = Arc<StdMutex<Option<(Vec<u8>, String)>>>;

/// Verificación normal (cadena y nombre) y, si falla, el certificado que aceptó el usuario. El
/// rechazado se guarda para poder enseñar su huella. Uno revocado no se acepta nunca.
#[derive(Debug)]
struct Verifier {
    inner: Arc<dyn ServerCertVerifier>,
    trusted: Option<Vec<u8>>,
    rejected: Rejected,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let e =
            match self
                .inner
                .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            {
                Err(e) if e != TlsError::InvalidCertificate(CertificateError::Revoked) => e,
                r => return r,
            };
        if self.trusted.as_deref() == Some(end_entity.as_ref()) {
            return Ok(ServerCertVerified::assertion());
        }
        *self.rejected.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((end_entity.to_vec(), e.to_string()));
        Err(e)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

struct Tls {
    /// TLS 1.2 y TLS 1.3, en el orden en que se prueban. Hay servidores (vsftpd, ProFTPD) que exigen
    /// que cada canal de datos reanude la sesión del control. En 1.3 eso gasta un billete, y ProFTPD
    /// da dos por conexión: se quedaba en dos ficheros. En 1.2 la sesión se reutiliza sin límite.
    configs: [ClientConfig; 2],
    /// El servidor no aceptó TLS 1.2.
    tls13: AtomicBool,
    degraded: Option<Degraded>,
    rejected: Rejected,
}

impl Tls {
    fn new(opts: &FtpOptions) -> Result<Self> {
        Self::with_roots(native_roots()?, opts)
    }

    /// SNI lo envía rustls para nombres DNS (con IP no hay SNI). ALPN `ftp`: identificador
    /// registrado en IANA (RFC 959/4217).
    fn with_roots(roots: RootCertStore, opts: &FtpOptions) -> Result<Self> {
        let err = |e: &dyn std::fmt::Display| Error::Protocol(e.to_string());
        let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
        let (inner, degraded) =
            match revocation_verifier(roots.clone(), provider.clone(), &opts.tls_revocation)
                .map_err(|e| err(&e))?
            {
                Some((v, d)) => (v, Some(d)),
                None => {
                    let v = WebPkiServerVerifier::builder_with_provider(
                        Arc::new(roots),
                        provider.clone(),
                    )
                    .build()
                    .map_err(|e| err(&e))?;
                    (v as Arc<dyn ServerCertVerifier>, None)
                }
            };
        let rejected = Rejected::default();
        let verifier = Arc::new(Verifier {
            inner,
            trusted: opts.trusted_cert.clone(),
            rejected: rejected.clone(),
        });
        let config = |version| {
            let mut c = ClientConfig::builder_with_provider(provider.clone())
                .with_protocol_versions(&[version])
                .map_err(|e| err(&e))?
                .dangerous()
                .with_custom_certificate_verifier(verifier.clone())
                .with_no_client_auth();
            c.alpn_protocols = vec![b"ftp".to_vec()];
            Ok::<_, Error>(c)
        };
        Ok(Self {
            configs: [config(&TLS12)?, config(&TLS13)?],
            tls13: AtomicBool::new(false),
            degraded,
            rejected,
        })
    }

    /// Cada conexión lleva su propia caché de sesiones TLS: algunos servidores (vsftpd, ProFTPD)
    /// exigen que el canal de datos reanude la sesión de su canal de control, no la de otro.
    fn connector(&self) -> AsyncRustlsConnector {
        let mut config = self.configs[usize::from(self.tls13.load(Relaxed))].clone();
        config.resumption = Resumption::in_memory_sessions(8);
        AsyncRustlsConnector::from(TlsConnector::from(Arc::new(config)))
    }

    /// Si el fallo viene de un certificado no reconocido, el error lo lleva dentro.
    fn explain(&self, e: FtpError) -> Error {
        let rejected = self
            .rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match rejected {
            Some((der, reason)) => Error::UntrustedCert { der, reason },
            None => {
                // Quizá no comparten versión: el siguiente intento, con la otra.
                self.tls13.fetch_xor(true, Relaxed);
                map_err(e)
            }
        }
    }
}

/// `iso-8859-1` es aquí windows-1252 (WHATWG), que cubre los 256 bytes: ningún nombre se pierde.
#[derive(Debug)]
struct Names(&'static encoding_rs::Encoding);

impl suppaftp::Encoding for Names {
    fn decode(&self, bytes: &[u8]) -> String {
        self.0.decode_without_bom_handling(bytes).0.into_owned()
    }

    fn encode(&self, text: &str) -> std::io::Result<Vec<u8>> {
        // Sin esto, `encoding_rs` pondría «&#1234;» en el nombre.
        match self.0.encode(text) {
            (bytes, _, false) => Ok(bytes.into_owned()),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                t!(
                    CATALOG,
                    "xfer.ftp.not_in_charset",
                    name = text,
                    charset = self.0.name()
                ),
            )),
        }
    }
}

/// Lo necesario para abrir otra conexión al mismo servidor.
struct Dial {
    opts: FtpOptions,
    password: friki_ssh::Zeroizing<String>,
    tls: Option<Tls>,
}

fn timed_out<E>(_: E) -> Error {
    Error::Io(std::io::ErrorKind::TimedOut.into())
}

impl Dial {
    /// Con plazo para todo: un servidor que acepta la conexión y calla no deja la sesión colgada.
    async fn connect(&self) -> Result<Stream> {
        let tls13 = || self.tls.as_ref().is_some_and(|t| t.tls13.load(Relaxed));
        let once = || async {
            tokio::time::timeout(TIMEOUT, self.connect_inner())
                .await
                .map_err(timed_out)?
        };
        let before = tls13();
        match once().await {
            Err(_) if !before && tls13() => once().await,
            r => r,
        }
    }

    async fn connect_inner(&self) -> Result<Stream> {
        let opts = &self.opts;
        let names = match opts.encoding.as_str() {
            "utf-8" => None,
            label => Some(Names(friki_core::config::encoding_for(label).ok_or_else(
                || Error::Protocol(t!(CATALOG, "xfer.ftp.bad_charset", charset = label)),
            )?)),
        };
        let tcp = tokio::net::TcpStream::connect((opts.host.as_str(), opts.port)).await?;
        let _ = tcp.set_nodelay(true);
        let ipv6 = tcp.peer_addr()?.is_ipv6();
        let mut s = match &self.tls {
            None => Stream::connect_with_stream(tcp).await.map_err(map_err)?,
            Some(tls) if opts.security == FtpSecurity::Implicit => {
                Stream::connect_secure_implicit_with_stream(tcp, tls.connector(), &opts.host)
                    .await
                    .map_err(|e| tls.explain(e))?
            }
            Some(tls) => Stream::connect_with_stream(tcp)
                .await
                .map_err(map_err)?
                .into_secure(tls.connector(), &opts.host)
                .await
                .map_err(|e| match e {
                    // El servidor contesta que no a AUTH TLS: no se sigue en claro.
                    FtpError::UnexpectedResponse(_) => {
                        Error::Protocol(t!(CATALOG, "xfer.ftp.no_tls"))
                    }
                    e => tls.explain(e),
                })?,
        };
        // Nada se degrada en silencio (TODO.md §14); no hay logger en la biblioteca, va a stderr.
        if let Some(d) = self.tls.as_ref().and_then(|t| t.degraded.as_ref())
            && d.load(Relaxed)
        {
            eprintln!("[friki] {}", soft_notice());
        }
        if opts.security == FtpSecurity::Implicit {
            // Sin PROT P, el servidor puede esperar los datos en claro (RFC 4217). Los que son solo
            // implícitos no siempre conocen la orden y cifran siempre.
            for (cmd, ok) in [("PBSZ 0", Status::CommandOk), ("PROT P", Status::CommandOk)] {
                match s.custom_command(cmd, &[ok]).await {
                    Ok(_) | Err(FtpError::UnexpectedResponse(_)) => {}
                    Err(e) => return Err(map_err(e)),
                }
            }
        }
        if let Some(names) = names {
            s.set_encoding(names).await;
        }
        s.login(opts.user.as_str(), self.password.as_str())
            .await
            .map_err(map_err)?;
        s.transfer_type(TransferType::Binary)
            .await
            .map_err(map_err)?;
        if opts.passive {
            // Conectar a la IP del servidor de control, no a la que dicte la respuesta PASV.
            s.set_passive_nat_workaround(true);
            if ipv6 {
                s.set_mode(Mode::ExtendedPassive); // PASV solo sabe de IPv4.
            }
            s = s.passive_stream_builder(|addr| {
                Box::pin(async move {
                    tokio::time::timeout(TIMEOUT, tokio::net::TcpStream::connect(addr))
                        .await
                        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
                        .map_err(FtpError::ConnectionError)
                })
            });
        } else {
            s = s.active_mode(TIMEOUT);
        }
        Ok(s)
    }
}

/// Conexión de control para metadatos.
struct Ctl {
    s: Stream,
    /// `false` mientras hay una orden a medias: si se cancela o falla la red, la respuesta que
    /// quede por leer se confundiría con la de la orden siguiente, así que se conecta de nuevo.
    clean: bool,
    used: Instant,
}

/// Conexiones de transferencia que acabaron bien, con la hora a la que quedaron libres.
type Pool = Arc<StdMutex<Vec<(Stream, Instant)>>>;

struct Ftp {
    dial: Dial,
    ctl: Mutex<Ctl>,
    idle: Pool,
    mlsd: bool,
    mfmt: bool,
}

/// Una orden por la conexión de control.
macro_rules! ctl {
    ($self:ident, $c:ident => $cmd:expr) => {{
        let mut guard = $self.ready().await?;
        guard.clean = false;
        let $c = &mut guard.s;
        let r = $cmd.await.map_err(map_err);
        guard.clean = !matches!(r, Err(Error::Io(_)));
        guard.used = Instant::now();
        r
    }};
}

impl Ftp {
    /// Conexión de control lista para usar: los servidores cortan a los pocos minutos sin actividad.
    async fn ready(&self) -> Result<tokio::sync::MutexGuard<'_, Ctl>> {
        let mut g = self.ctl.lock().await;
        if g.clean && g.used.elapsed() > PROBE_AFTER {
            g.clean = false;
            g.clean = matches!(
                tokio::time::timeout(Duration::from_secs(5), g.s.noop()).await,
                Ok(Ok(()))
            );
        }
        if !g.clean {
            g.s = self.dial.connect().await?;
            g.clean = true;
        }
        Ok(g)
    }

    /// Conexión para una transferencia: una libre reciente o una nueva.
    async fn data(&self) -> Result<Stream> {
        if self
            .dial
            .tls
            .as_ref()
            .is_some_and(|t| t.tls13.load(Relaxed))
        {
            return self.dial.connect().await; // Los billetes de sesión van contados: ver `Tls`.
        }
        let free = {
            let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
            idle.retain(|(_, t)| t.elapsed() < REUSE_WITHIN);
            idle.pop()
        };
        match free {
            Some((s, _)) => Ok(s),
            None => self.dial.connect().await,
        }
    }

    async fn list_with(&self, path: &str) -> Result<Vec<Entry>> {
        let mut retried = false;
        loop {
            let r = if self.mlsd {
                ctl!(self, c => c.mlsd(Some(path)))
            } else {
                ctl!(self, c => c.list(Some(path)))
            };
            match r {
                // La conexión se cayó sin avisar: `ready` abre otra y listar no cambia nada.
                Err(Error::Io(_)) if !retried => retried = true,
                r => return Ok(parse_listing(path, &r?, self.mlsd)),
            }
        }
    }
}

async fn resume(c: &mut Stream, offset: u64) -> Result<()> {
    if offset == 0 {
        return Ok(()); // Algunos servidores rechazan hasta `REST 0`.
    }
    c.resume_transfer(usize::try_from(offset).map_err(|_| Error::Protocol("offset".into()))?)
        .await
        .map_err(map_err)
}

fn map_err(e: FtpError) -> Error {
    match e {
        FtpError::UnexpectedResponse(r) => {
            let body = String::from_utf8_lossy(&r.body).trim().to_string();
            match r.status {
                Status::NotLoggedIn => Error::PermissionDenied(body),
                // 421: demasiadas conexiones o cierre por inactividad; 425: no hay canal de datos.
                // Con una conexión nueva suelen salir: la cola los reintenta.
                Status::NotAvailable | Status::CannotOpenDataConnection => Error::Io(
                    std::io::Error::new(std::io::ErrorKind::ConnectionAborted, body),
                ),
                Status::FileUnavailable => {
                    let l = body.to_ascii_lowercase();
                    if l.contains("denied") || l.contains("permission") {
                        Error::PermissionDenied(body)
                    } else if l.contains("file exists") || l.contains("already exists") {
                        // Rechazo de `rename` sobre un destino existente (la cola lo reintenta).
                        Error::Protocol(body)
                    } else {
                        Error::NotFound(body)
                    }
                }
                s => Error::Protocol(format!("{}: {body}", s.code())),
            }
        }
        // Un nombre que no cabe en el juego de caracteres: no se llegó a mandar nada.
        FtpError::ConnectionError(e) if e.kind() == std::io::ErrorKind::InvalidInput => {
            Error::Protocol(e.to_string())
        }
        FtpError::ConnectionError(e) => Error::Io(e),
        e => Error::Protocol(e.to_string()),
    }
}

/// CR/LF en una ruta permitiría inyectar comandos FTP.
fn check(path: &str) -> Result<()> {
    if path.contains(['\r', '\n', '\0']) {
        return Err(Error::Protocol(t!(
            CATALOG,
            "xfer.ftp.bad_path",
            path = format!("{path:?}")
        )));
    }
    Ok(())
}

/// Convierte líneas de `MLSD` (o `LIST` estilo Unix/DOS) en entradas.
/// Las líneas que no se entienden (`total N`, líneas vacías) se omiten, igual que los
/// nombres inseguros (`..`, con `/`).
pub fn parse_listing(dir: &str, lines: &[String], mlsd: bool) -> Vec<Entry> {
    lines
        .iter()
        .filter_map(|l| {
            let f = if mlsd {
                ListParser::parse_mlsd(l)
            } else {
                ListParser::parse_posix(l).or_else(|_| ListParser::parse_dos(l))
            }
            .ok()?;
            safe_name(f.name()).then(|| to_entry(dir, &f))
        })
        .collect()
}

/// Respuesta de `MLST`: los mismos datos que `MLSD`, con la ruta (entera o no) al final.
fn parse_mlst(path: &str, name: &str, line: &str) -> Option<Entry> {
    let (facts, _) = line.trim_start().split_once(' ')?;
    let f = ListParser::parse_mlsd(&format!("{facts} {name}")).ok()?;
    let mut e = to_entry("", &f);
    e.name = name.to_string();
    e.path = path.to_string();
    Some(e)
}

fn to_entry(dir: &str, f: &File) -> Entry {
    let bit = |q, r, w, x| {
        (u32::from(f.can_read(q)) * r)
            | (u32::from(f.can_write(q)) * w)
            | (u32::from(f.can_execute(q)) * x)
    };
    let mode = bit(PosixPexQuery::Owner, 0o400, 0o200, 0o100)
        | bit(PosixPexQuery::Group, 0o040, 0o020, 0o010)
        | bit(PosixPexQuery::Others, 0o004, 0o002, 0o001);
    Entry {
        name: f.name().to_string(),
        path: join(dir, f.name()),
        kind: if f.is_directory() {
            Kind::Dir
        } else if f.is_symlink() {
            Kind::Symlink
        } else if f.is_file() {
            Kind::File
        } else {
            Kind::Other
        },
        size: f.size() as u64,
        mtime: f
            .modified()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok()),
        mode: Some(mode),
    }
}

/// `YYYYMMDDHHMMSS` en UTC para `MFMT`.
fn mfmt_time(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Fecha civil desde días (algoritmo de Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[async_trait::async_trait]
impl RemoteFs for Ftp {
    async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        check(path)?;
        self.list_with(path).await
    }

    async fn home(&self) -> Result<String> {
        ctl!(self, c => c.pwd())
    }

    fn parallel_files(&self) -> usize {
        PARALLEL_FILES
    }

    async fn stat(&self, path: &str) -> Result<Option<Entry>> {
        check(path)?;
        let trimmed = path.trim_end_matches('/');
        let Some((parent, name)) = trimmed.rsplit_once('/') else {
            return Ok(None);
        };
        if name.is_empty() {
            return Ok(None);
        }
        if self.mlsd {
            // Pregunta solo por esta ruta: listar la carpeta entera por cada fichero no escala.
            return match ctl!(self, c => c.mlst(Some(path))) {
                Ok(l) => Ok(parse_mlst(path, name, &l)),
                Err(Error::NotFound(_)) => Ok(None),
                Err(e) => Err(e),
            };
        }
        let parent = if parent.is_empty() { "/" } else { parent };
        match self.list(parent).await {
            Ok(v) => Ok(v.into_iter().find(|e| e.name == name)),
            Err(Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        check(path)?;
        ctl!(self, c => c.mkdir(path))
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        check(path)?;
        ctl!(self, c => c.rm(path))
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        check(path)?;
        ctl!(self, c => c.rmdir(path))
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        check(from)?;
        check(to)?;
        ctl!(self, c => c.rename(from, to))
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<Reader> {
        check(path)?;
        let mut c = self.data().await?;
        resume(&mut c, offset).await?;
        let t = c.retr_as_stream(path).await.map_err(map_err)?;
        Ok(Box::new(Rd {
            c: Some(c),
            idle: self.idle.clone(),
            t: Some(t),
            fin: None,
            path: path.to_string(),
            got: offset,
            unclosed: false,
        }))
    }

    async fn open_write(&self, path: &str, offset: u64) -> Result<Writer> {
        check(path)?;
        let mut c = self.data().await?;
        resume(&mut c, offset).await?;
        let t = c.put_with_stream(path).await.map_err(map_err)?;
        Ok(Box::new(Wr {
            c: Some(c),
            idle: self.idle.clone(),
            t: Some(t),
            fin: None,
        }))
    }

    async fn set_mtime(&self, path: &str, mtime: i64) -> Result<()> {
        check(path)?;
        // MFMT es un borrador y muchos servidores (vsftpd) no lo tienen: el fichero se copia igual,
        // con la fecha de la subida.
        if !self.mfmt {
            return Ok(());
        }
        let cmd = format!("MFMT {} {path}", mfmt_time(mtime));
        ctl!(self, c => c.custom_command(cmd, &[Status::File])).map(|_| ())
    }

    fn label(&self) -> String {
        let o = &self.dial.opts;
        let scheme = match o.security {
            FtpSecurity::Plain => "ftp",
            _ => "ftps",
        };
        format!("{scheme}://{}@{}", o.user, o.host)
    }
}

/// Transferencia cerrada con éxito: su conexión queda libre para la siguiente.
fn release(c: &mut Option<Stream>, idle: &Pool) {
    if let Some(s) = c.take() {
        idle.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((s, Instant::now()));
    }
}

type Fin = Pin<Box<dyn Future<Output = std::result::Result<(), FtpError>> + Send>>;

type ReadFin = Pin<Box<dyn Future<Output = std::io::Result<Stream>> + Send>>;

/// Lector: conserva el cliente (conexión de control) mientras dura la transferencia. Al
/// llegar a EOF espera la respuesta final: un 426 (aborto del servidor) es un error, no un
/// fichero truncado dado por bueno.
struct Rd {
    c: Option<Stream>,
    idle: Pool,
    t: Option<Transfer>,
    fin: Option<ReadFin>,
    path: String,
    /// Posición alcanzada en el fichero.
    got: u64,
    /// El canal de datos TLS se cerró sin `close_notify`.
    unclosed: bool,
}

/// Espera la respuesta final. Sin `close_notify`, alguien en la red puede haber cortado el canal
/// de datos y el servidor contestar 226 igualmente: además se compara con `SIZE`.
// shortcut: si el servidor no tiene `SIZE`, se acepta el 226.
async fn finish_read(
    t: Transfer,
    mut c: Stream,
    path: String,
    got: u64,
    unclosed: bool,
) -> std::io::Result<Stream> {
    t.finish().await.map_err(std::io::Error::other)?;
    if unclosed {
        match c.size(&path).await {
            Ok(size) if got < size as u64 => {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            Ok(_) | Err(FtpError::UnexpectedResponse(_) | FtpError::BadResponse) => {}
            Err(e) => return Err(std::io::Error::other(e)),
        }
    }
    Ok(c)
}

impl AsyncRead for Rd {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = &mut *self;
        if this.fin.is_none() {
            let Some(t) = this.t.as_mut() else {
                return Poll::Ready(Ok(()));
            };
            let before = buf.filled().len();
            let r = Pin::new(t).poll_read(cx, buf);
            let read = buf.filled().len() - before;
            this.got += read as u64;
            match r {
                Poll::Ready(Ok(())) if read == 0 && buf.remaining() > 0 => {}
                // Muchos servidores cierran el canal de datos sin `close_notify`: se comprueba
                // en `finish_read`.
                Poll::Ready(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    this.unclosed = true;
                }
                r => return r,
            }
            if let (Some(t), Some(c)) = (this.t.take(), this.c.take()) {
                let path = std::mem::take(&mut this.path);
                this.fin = Some(Box::pin(finish_read(t, c, path, this.got, this.unclosed)));
            }
        }
        match this.fin.as_mut() {
            Some(f) => match f.as_mut().poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(r) => {
                    this.fin = None;
                    Poll::Ready(r.map(|c| release(&mut Some(c), &this.idle)))
                }
            },
            None => Poll::Ready(Ok(())),
        }
    }
}

/// Escritor: `shutdown` cierra la conexión de datos y espera la respuesta final (226).
struct Wr {
    c: Option<Stream>,
    idle: Pool,
    t: Option<Transfer>,
    fin: Option<Fin>,
}

impl AsyncWrite for Wr {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.t.as_mut() {
            Some(t) => Pin::new(t).poll_write(cx, buf),
            None => Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into())),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.t.as_mut() {
            Some(t) => Pin::new(t).poll_flush(cx),
            None => Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = &mut *self;
        if this.fin.is_none() {
            let Some(t) = this.t.as_mut() else {
                return Poll::Ready(Ok(()));
            };
            match Pin::new(t).poll_shutdown(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(())) => {}
            }
            if let Some(t) = this.t.take() {
                this.fin = Some(Box::pin(t.finish()));
            }
        }
        match this.fin.as_mut() {
            Some(f) => match f.as_mut().poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(r) => {
                    this.fin = None;
                    if r.is_ok() {
                        release(&mut this.c, &this.idle);
                    }
                    Poll::Ready(r.map_err(std::io::Error::other))
                }
            },
            None => Poll::Ready(Ok(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_unix_list() {
        let l = lines(&[
            "total 12",
            "drwxr-xr-x    2 ftp      ftp          4096 Oct 19  2020 docs",
            "-rw-r--r--    1 ftp      ftp          1234 Oct 19  2020 a b.txt",
            "lrwxrwxrwx    1 ftp      ftp             5 Oct 19  2020 ln -> a b.txt",
            "-rw-r--r--    1 ftp      ftp             1 Oct 19  2020 ..",
            "",
        ]);
        let v = parse_listing("/pub", &l, false);
        assert_eq!(v.len(), 3, "{v:?}");
        assert_eq!(v[0].kind, Kind::Dir);
        assert_eq!(v[0].path, "/pub/docs");
        assert_eq!(v[0].mode, Some(0o755));
        assert_eq!(
            (v[1].name.as_str(), v[1].size, v[1].kind),
            ("a b.txt", 1234, Kind::File)
        );
        assert_eq!(v[1].mode, Some(0o644));
        assert_eq!(v[2].kind, Kind::Symlink);
        assert_eq!(v[2].name, "ln");
    }

    #[test]
    fn parses_mlsd_and_dos() {
        let l = lines(&[
            "type=dir;modify=20201019151930;UNIX.mode=0755; sub",
            "type=file;size=42;modify=20201019151930; f.txt",
            "type=cdir;modify=20201019151930; .",
            "type=pdir;modify=20201019151930; ..",
        ]);
        let v = parse_listing("/", &l, true);
        assert_eq!(
            v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["sub", "f.txt"]
        );
        assert_eq!(v[1].size, 42);
        assert_eq!(v[1].mtime, Some(1_603_120_770));
        let d = parse_listing(
            "/",
            &lines(&["10-19-20  03:19PM <DIR> pub", "10-19-20  03:19PM 12 x.txt"]),
            false,
        );
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!(d[0].kind, Kind::Dir);
    }

    #[test]
    fn mfmt_and_check() {
        assert_eq!(mfmt_time(0), "19700101000000");
        assert_eq!(mfmt_time(1_603_120_770), "20201019151930");
        assert_eq!(mfmt_time(951_782_400), "20000229000000");
        assert!(check("a\r\nDELE x").is_err());
        assert!(check("/ok/path").is_ok());
    }

    /// SNI y ALPN `ftp` llegan al servidor en el ClientHello (handshake real en local).
    #[tokio::test]
    async fn tls_sends_sni_and_ftp_alpn() {
        use tokio_rustls::TlsAcceptor;
        use tokio_rustls::rustls::ServerConfig;
        use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

        let ck = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
        let mut srv = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![ck.cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der())),
            )
            .unwrap();
        srv.alpn_protocols = vec![b"ftp".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(srv));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let t = acceptor.accept(s).await.unwrap();
            let c = t.get_ref().1;
            (
                c.server_name().map(str::to_owned),
                c.alpn_protocol().map(<[u8]>::to_vec),
            )
        });
        let mut roots = RootCertStore::empty();
        roots.add(ck.cert.der().clone()).unwrap();
        let opts = FtpOptions {
            host: "localhost".into(),
            port,
            user: "u".into(),
            security: FtpSecurity::Tls,
            passive: true,
            encoding: "utf-8".into(),
            tls_revocation: TlsRevocation::default(),
            trusted_cert: None,
        };
        let tls = Tls::with_roots(roots, &opts).unwrap();
        assert!(tls.degraded.is_none());
        let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let _t = TlsConnector::from(Arc::new(tls.configs[1].clone()))
            .connect(name, tcp)
            .await
            .unwrap();
        assert_eq!(
            seen.await.unwrap(),
            (Some("localhost".to_owned()), Some(b"ftp".to_vec()))
        );
    }
}
