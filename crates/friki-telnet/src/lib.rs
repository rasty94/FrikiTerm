//! Telnet (RFC 854 y opciones NAWS 1073, TTYPE 1091, SGA 858, ECHO 857, LFLOW 1372),
//! Telnet sobre TLS y TCP en crudo (TODO.md §4 y §9).

#[doc(hidden)]
pub mod proto; // pub solo para los objetivos de fuzzing

mod i18n;
use i18n::{CATALOG, t};

use std::io;
use std::sync::Arc;
use std::time::Duration;

use friki_core::config::TlsRevocation;
use friki_core::tls::{SOFT_NOTICE, revocation_verifier};
use friki_core::transport::{Stream, StreamEvent, StreamReader, StreamWriter};
use proto::{Parser, Session};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetOptions {
    /// TLS con verificación de certificado y nombre de host obligatoria (rustls).
    pub tls: bool,
    /// Sin negociación Telnet: bytes tal cual (sesión RAW).
    pub raw: bool,
    /// Tipo de terminal anunciado por TTYPE.
    pub term: String,
    pub connect_timeout_secs: u64,
    /// Revocación por CRL (desactivada por defecto).
    pub tls_revocation: TlsRevocation,
}

/// Conecta y devuelve el flujo. `resize` envía NAWS si el servidor lo aceptó.
pub async fn connect(
    host: &str,
    port: u16,
    opts: &TelnetOptions,
    cols: u16,
    rows: u16,
) -> io::Result<Stream> {
    let roots = if opts.tls {
        Some(native_roots()?)
    } else {
        None
    };
    connect_with(host, port, opts, cols, rows, roots).await
}

fn native_roots() -> io::Result<RootCertStore> {
    let mut store = RootCertStore::empty();
    let loaded = rustls_native_certs::load_native_certs();
    store.add_parsable_certificates(loaded.certs);
    if store.is_empty() {
        return Err(io::Error::other(t!(CATALOG, "telnet.no_roots")));
    }
    Ok(store)
}

/// `roots` solo lo varían las pruebas; la verificación de nombre siempre está activa.
async fn connect_with(
    host: &str,
    port: u16,
    opts: &TelnetOptions,
    cols: u16,
    rows: u16,
    roots: Option<RootCertStore>,
) -> io::Result<Stream> {
    let limit = Duration::from_secs(opts.connect_timeout_secs.max(1));
    let tcp = tokio::time::timeout(limit, TcpStream::connect((host, port)))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                t!(CATALOG, "telnet.connect_timeout"),
            )
        })??;
    let _ = tcp.set_nodelay(true);
    match roots {
        // Sin TLS, todo (incluidas contraseñas) viaja en claro: se avisa en la propia sesión.
        // En RAW y TN3270 no: el aviso se mezclaría con los datos (en TN3270, binarios).
        None => {
            let notice = (!opts.raw).then(|| t!(CATALOG, "telnet.plain_notice"));
            Ok(start(tcp, opts, cols, rows, notice))
        }
        Some(roots) => {
            // rustls >= 0.23.47 marca `ring::default_provider` como obsoleto (sin criptografía
            // post-cuántica); sspi (friki-rdp) obliga a esa versión. Se sigue usando ring a propósito.
            #[allow(deprecated)]
            let provider = Arc::new(ring::default_provider());
            let builder = ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .map_err(io::Error::other)?;
            // SNI: lo envía rustls con `ServerName::DnsName` (con IP no hay SNI, RFC 6066).
            // ALPN: Telnet no tiene identificador registrado en IANA; no se anuncia ninguno.
            let (cfg, degraded) =
                match revocation_verifier(roots.clone(), provider, &opts.tls_revocation)
                    .map_err(io::Error::other)?
                {
                    Some((v, d)) => (
                        builder
                            .dangerous()
                            .with_custom_certificate_verifier(v)
                            .with_no_client_auth(),
                        Some(d),
                    ),
                    None => (
                        builder.with_root_certificates(roots).with_no_client_auth(),
                        None,
                    ),
                };
            let name = ServerName::try_from(host.to_owned())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            let tls =
                tokio::time::timeout(limit, TlsConnector::from(Arc::new(cfg)).connect(name, tcp))
                    .await
                    .map_err(|_| {
                        io::Error::new(io::ErrorKind::TimedOut, t!(CATALOG, "telnet.tls_timeout"))
                    })??;
            // Nada se degrada en silencio: el modo suave deja constancia en la propia sesión.
            let notice = degraded
                .is_some_and(|d| d.load(std::sync::atomic::Ordering::Relaxed))
                .then(|| SOFT_NOTICE.to_string());
            Ok(start(tls, opts, cols, rows, notice))
        }
    }
}

/// `None` en modo RAW. Mutex síncrono: nunca se mantiene a través de un `await`.
type Shared = Arc<std::sync::Mutex<Option<Session>>>;

/// Las escrituras solo se encolan; una tarea propia las vuelca al socket (cola llena = `WouldBlock`).
struct Writer {
    session: Shared,
    queue: mpsc::Sender<Vec<u8>>,
}

fn poisoned() -> io::Error {
    io::Error::other(t!(CATALOG, "telnet.poisoned"))
}

impl Writer {
    fn push(&self, d: Vec<u8>) -> io::Result<()> {
        self.queue.try_send(d).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                io::Error::new(io::ErrorKind::WouldBlock, t!(CATALOG, "telnet.queue_full"))
            }
            mpsc::error::TrySendError::Closed(_) => {
                io::Error::new(io::ErrorKind::BrokenPipe, t!(CATALOG, "telnet.closed"))
            }
        })
    }
}

#[async_trait::async_trait]
impl StreamWriter for Writer {
    async fn write(&self, data: &[u8]) -> io::Result<()> {
        let out = match self.session.lock().map_err(|_| poisoned())?.as_ref() {
            Some(s) => s.encode(data),
            None => data.to_vec(),
        };
        self.push(out)
    }

    async fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let sb = self
            .session
            .lock()
            .map_err(|_| poisoned())?
            .as_mut()
            .and_then(|s| s.resize(cols, rows));
        sb.map_or(Ok(()), |sb| self.push(sb))
    }
}

struct Reader(mpsc::Receiver<StreamEvent>);

#[async_trait::async_trait]
impl StreamReader for Reader {
    async fn next_event(&mut self) -> Option<StreamEvent> {
        self.0.recv().await
    }
}

fn start<S>(sock: S, opts: &TelnetOptions, cols: u16, rows: u16, notice: Option<String>) -> Stream
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut r, mut w) = tokio::io::split(sock);
    let session: Shared = Arc::new(std::sync::Mutex::new(
        (!opts.raw).then(|| Session::new(&opts.term, cols, rows)),
    ));
    let (wq, mut wrx) = mpsc::channel::<Vec<u8>>(256);
    // La lectora solo guarda un sender débil: al soltar el `Writer` la cola se cierra y
    // esta tarea termina, soltando la mitad de escritura.
    let replies = wq.downgrade();
    tokio::spawn(async move {
        while let Some(d) = wrx.recv().await {
            if w.write_all(&d).await.is_err() {
                return;
            }
        }
        let _ = w.shutdown().await;
    });
    let (tx, rx) = mpsc::channel(64);
    if let Some(n) = notice {
        let _ = tx.try_send(StreamEvent::Data(format!("[friki] {n}\r\n").into_bytes()));
    }
    let shared = session.clone();
    tokio::spawn(async move {
        let mut parser = Parser::default();
        let mut buf = vec![0u8; 8192];
        loop {
            let n = tokio::select! {
                // Se soltó el lector: cerrar la mitad de lectura sin esperar datos.
                _ = tx.closed() => return,
                n = r.read(&mut buf) => match n {
                    Ok(0) => {
                        let _ = tx.send(StreamEvent::Closed).await;
                        return;
                    }
                    Ok(n) => n,
                    Err(e) => {
                        let _ = tx.send(StreamEvent::Lost(e.to_string())).await;
                        return;
                    }
                },
            };
            let (data, reply) = match shared.lock() {
                Ok(mut g) => match g.as_mut() {
                    None => (buf[..n].to_vec(), Vec::new()),
                    Some(s) => s.process(parser.feed(&buf[..n])),
                },
                Err(_) => return,
            };
            if !reply.is_empty()
                && let Some(q) = replies.upgrade()
                && q.send(reply).await.is_err()
            {
                let _ = tx
                    .send(StreamEvent::Lost(t!(CATALOG, "telnet.closed")))
                    .await;
                return;
            }
            if !data.is_empty() && tx.send(StreamEvent::Data(data)).await.is_err() {
                return;
            }
        }
    });
    (
        Arc::new(Writer { session, queue: wq }),
        Box::new(Reader(rx)),
    )
}

#[cfg(test)]
mod tests;
