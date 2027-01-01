//! Cola de transferencias: paralelismo, reintentos, reanudación, pausa, cancelación y
//! límite de ancho de banda (TODO.md §5).
//!
//! Reconexión opcional: con [`Queue::with_reconnect`], un error de red o de E/S pide un
//! `remote` nuevo antes de reintentar (y la copia se reanuda desde lo ya escrito).

use crate::i18n::{CATALOG, t};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc::UnboundedSender, watch};
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Instant, sleep, sleep_until};

use crate::{Entry, Error, ErrorKind, Kind, RemoteFs, Result, join, safe_name};

/// Sufijo del fichero temporal en el que se escribe cada copia hasta que termina bien.
pub const PART_SUFFIX: &str = ".friki-part";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    /// Continuar un `<destino>.friki-part` propio más corto que el origen (y omitir el
    /// destino si ya es idéntico).
    Auto,
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub direction: Direction,
    pub src: String,
    pub dst: String,
    pub recursive: bool,
    pub resume: Resume,
    /// Conservar la fecha de modificación.
    pub preserve_mtime: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueOptions {
    pub parallel: usize,
    /// Ficheros de una misma carpeta a la vez, hasta lo que admita el remoto
    /// ([`RemoteFs::parallel_files`]).
    pub files: usize,
    pub retries: u32,
    /// Bytes por segundo en total; `None` = sin límite.
    pub bandwidth: Option<u64>,
}

impl Default for QueueOptions {
    fn default() -> Self {
        Self {
            parallel: 2,
            files: 8,
            retries: 3,
            bandwidth: None,
        }
    }
}

pub type JobId = u64;

/// Fábrica de un `remote` nuevo tras perder la conexión.
pub type Reconnect =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<Arc<dyn RemoteFs>>> + Send>> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueEvent {
    Started {
        id: JobId,
        file: String,
        total: Option<u64>,
        /// Bytes que ya estaban en el destino (reanudación): `done` empieza aquí.
        offset: u64,
    },
    Progress {
        id: JobId,
        file: String,
        done: u64,
    },
    Retrying {
        id: JobId,
        attempt: u32,
        error: String,
    },
    Finished {
        id: JobId,
        bytes: u64,
    },
    Failed {
        id: JobId,
        error: String,
        kind: ErrorKind,
    },
    Cancelled {
        id: JobId,
    },
}

const CHUNK: usize = 32 * 1024;
/// A partir de este tamaño un fichero ya llena la conexión él solo: no se copian dos a la vez.
const BIG: u64 = 1024 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const POLL: Duration = Duration::from_millis(25);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Solo errores de E/S o de red merecen reintento.
fn retryable(e: &Error) -> bool {
    matches!(e, Error::Io(_) | Error::Ssh(_))
}

/// Resultado de una copia lanzada aparte; un pánico cuenta como fallo del trabajo.
fn copied(r: std::result::Result<Result<u64>, JoinError>) -> Result<u64> {
    r.unwrap_or_else(|e| Err(Error::Protocol(e.to_string())))
}

/// Clave de los ficheros que toca una copia (`<dst>` y su parcial). Dos nombres que en disco pueden
/// ser el mismo (mayúsculas en macOS y Windows, tildes compuestas o sueltas en macOS) comparten clave.
/// shortcut: solo tildes latinas; usar una normalización Unicode completa si hiciera falta otra escritura.
fn claim_key(dir: Direction, dst: &str) -> String {
    let mut k = format!("{dir:?}:");
    for c in dst.to_lowercase().chars() {
        match c {
            '\u{300}'..='\u{36f}' => drop(k.pop()),
            '\u{c0}'..='\u{24f}' => {}
            _ => k.push(c),
        }
    }
    k.truncate(k.trim_end_matches(PART_SUFFIX).len());
    k
}

/// Reserva de una clave: se suelta al acabar la copia, también si se corta.
struct Claim<'a>(&'a Mutex<HashSet<String>>, String);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        lock(self.0).remove(&self.1);
    }
}

struct Inner {
    local: Arc<dyn RemoteFs>,
    remote: Mutex<Arc<dyn RemoteFs>>,
    reconnect: Mutex<Option<Reconnect>>,
    /// Una sola reconexión a la vez: varias copias ven caer la misma conexión.
    reconnecting: tokio::sync::Mutex<()>,
    opts: QueueOptions,
    events: UnboundedSender<QueueEvent>,
    paused: AtomicBool,
    cancels: Mutex<HashMap<JobId, Arc<AtomicBool>>>,
    slots: Semaphore,
    /// Destinos que se están escribiendo: dos copias a la vez en el mismo parcial lo mezclarían.
    busy: Mutex<HashSet<String>>,
    /// Cubo de fichas compartido: instante a partir del cual cabe el siguiente bloque.
    bucket: Mutex<Instant>,
    pending: watch::Sender<usize>,
    ok: AtomicUsize,
    failed: AtomicUsize,
    next_id: AtomicU64,
}

pub struct Queue {
    inner: Arc<Inner>,
}

struct Ctx {
    id: JobId,
    cancel: Arc<AtomicBool>,
    /// Un fichero del trabajo ha fallado: los que van a la vez paran también.
    stop: AtomicBool,
}

impl Inner {
    fn emit(&self, ev: QueueEvent) {
        let _ = self.events.send(ev);
    }

    /// Punto de control entre bloques: cancelación y pausa.
    async fn gate(&self, ctx: &Ctx) -> Result<()> {
        loop {
            if ctx.cancel.load(SeqCst) || ctx.stop.load(SeqCst) {
                return Err(Error::Cancelled);
            }
            if !self.paused.load(SeqCst) {
                return Ok(());
            }
            sleep(POLL).await;
        }
    }

    fn remote(&self) -> Arc<dyn RemoteFs> {
        lock(&self.remote).clone()
    }

    /// (origen, destino) con el `remote` vigente en este momento.
    fn ends(&self, dir: Direction) -> (Arc<dyn RemoteFs>, Arc<dyn RemoteFs>) {
        match dir {
            Direction::Upload => (self.local.clone(), self.remote()),
            Direction::Download => (self.remote(), self.local.clone()),
        }
    }

    /// Cambia el `remote` si nadie lo ha hecho ya (`used` es el que falló).
    async fn reconnect(&self, used: &Arc<dyn RemoteFs>) -> Result<()> {
        let Some(f) = lock(&self.reconnect).clone() else {
            return Ok(());
        };
        let _one = self.reconnecting.lock().await;
        if Arc::ptr_eq(used, &self.remote()) {
            let new = f().await?;
            *lock(&self.remote) = new;
        }
        Ok(())
    }

    async fn throttle(&self, n: usize) {
        let Some(rate) = self.opts.bandwidth.filter(|r| *r > 0) else {
            return;
        };
        let until = {
            let mut next = lock(&self.bucket);
            let start = (*next).max(Instant::now());
            *next = start + Duration::from_secs_f64(n as f64 / rate as f64);
            *next
        };
        sleep_until(until).await;
    }

    /// Reintenta con espera exponencial (100 ms, 200 ms, ... máx. 5 s).
    async fn retry<T, F, Fut>(&self, ctx: &Ctx, mut f: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let mut attempt = 0u32;
        loop {
            self.gate(ctx).await?;
            let used = self.remote();
            match f().await {
                Err(e) if retryable(&e) && attempt < self.opts.retries => {
                    attempt += 1;
                    self.emit(QueueEvent::Retrying {
                        id: ctx.id,
                        attempt,
                        error: e.to_string(),
                    });
                    let ms = (100u64 << (attempt - 1).min(6)).min(5000);
                    sleep(Duration::from_millis(ms)).await;
                    // Si la reconexión falla, el siguiente intento fallará y gastará reintentos.
                    if let Err(e) = self.reconnect(&used).await {
                        self.emit(QueueEvent::Retrying {
                            id: ctx.id,
                            attempt,
                            error: t!(CATALOG, "xfer.queue.reconnect", e = e),
                        });
                    }
                }
                r => return r,
            }
        }
    }

    /// Copia un fichero reanudando si procede. Devuelve los bytes copiados en este intento.
    async fn copy_file(
        &self,
        ctx: &Ctx,
        job: &Job,
        src: &str,
        dst: &str,
        s: &Entry,
    ) -> Result<u64> {
        let (sfs, dfs) = self.ends(job.direction);
        // Se escribe en `<dst>.friki-part` y se renombra al terminar: un fallo no destruye
        // el destino anterior. Un destino atómico (multipart de S3) escribe directo.
        let direct = dfs.atomic_writes();
        let part = if direct {
            dst.to_string()
        } else {
            format!("{dst}{PART_SUFFIX}")
        };
        let mut offset = 0;
        if job.resume == Resume::Auto {
            let (d, p) = if direct {
                (dfs.stat(dst).await?, None)
            } else {
                tokio::try_join!(dfs.stat(dst), dfs.stat(&part))?
            };
            if let Some(d) = d.filter(|d| d.kind == Kind::File)
                && d.size == s.size
                && s.mtime.is_some()
                && d.mtime == s.mtime
            {
                return Ok(0);
            }
            // Solo se continúa si el origen no ha cambiado desde que se escribió el parcial: si
            // no, quedarían mezcladas dos versiones. Se vuelve a mirar porque `s` puede ser de
            // antes de un reintento.
            // shortcut: compara los relojes de los dos lados; un origen sustituido por otro con
            // fecha antigua no se nota. Comparar contenido si hiciera falta.
            if let Some(p) = p.filter(|p| p.kind == Kind::File)
                && p.size < s.size
                && matches!((p.mtime, s.mtime), (Some(p), Some(s)) if p > s)
                && sfs
                    .target(src)
                    .await?
                    .is_some_and(|n| n.size == s.size && n.mtime == s.mtime)
            {
                offset = p.size;
            }
        }
        let mut reader = sfs.open_read(src, offset).await?;
        let mut writer = dfs.open_write(&part, offset).await?;
        self.emit(QueueEvent::Started {
            id: ctx.id,
            file: src.to_string(),
            total: Some(s.size),
            offset,
        });
        let mut done = offset;
        let mut last = Instant::now();
        let mut buf = vec![0u8; CHUNK];
        let copied: Result<()> = async {
            loop {
                self.gate(ctx).await?;
                let n = reader.read(&mut buf).await?;
                if n == 0 {
                    return Ok(());
                }
                self.throttle(n).await;
                writer.write_all(&buf[..n]).await?;
                done += n as u64;
                if last.elapsed() >= PROGRESS_EVERY {
                    last = Instant::now();
                    self.emit(QueueEvent::Progress {
                        id: ctx.id,
                        file: src.to_string(),
                        done,
                    });
                }
            }
        }
        .await;
        // Vaciar siempre, para que lo escrito hasta aquí sirva de base a una reanudación.
        let closed = async {
            writer.flush().await?;
            writer.shutdown().await
        }
        .await;
        copied?;
        closed?;
        self.emit(QueueEvent::Progress {
            id: ctx.id,
            file: src.to_string(),
            done,
        });
        let mtime = async {
            match s.mtime.filter(|_| job.preserve_mtime) {
                Some(m) => dfs.set_mtime(&part, m).await,
                None => Ok(()),
            }
        };
        let mode = async {
            match s.mode {
                // Sin escritura para grupo/otros ni setuid/setgid/sticky.
                Some(m) => dfs.set_mode(&part, m & 0o755).await,
                None => Ok(()),
            }
        };
        tokio::try_join!(mtime, mode)?;
        if !direct {
            dfs.replace(&part, dst).await?;
        }
        Ok(done - offset)
    }

    async fn claim(&self, ctx: &Ctx, key: String) -> Result<Claim<'_>> {
        loop {
            self.gate(ctx).await?;
            if lock(&self.busy).insert(key.clone()) {
                return Ok(Claim(&self.busy, key));
            }
            sleep(POLL).await;
        }
    }

    /// Copia un fichero con reintentos. `st` es `None` si solo se conoce por el listado.
    async fn copy_with_retry(
        self: Arc<Self>,
        ctx: Arc<Ctx>,
        job: Arc<Job>,
        (s, d): (String, String),
        st: Option<Entry>,
    ) -> Result<u64> {
        let dir = job.direction;
        let st = match st {
            Some(st) => st,
            None => self
                .retry(&ctx, || async { self.ends(dir).0.stat(&s).await })
                .await?
                .ok_or_else(|| Error::NotFound(s.clone()))?,
        };
        if st.kind != Kind::File {
            return Ok(0); // Ha cambiado desde el listado.
        }
        let _claim = self.claim(&ctx, claim_key(dir, &d)).await?;
        let res = self
            .retry(&ctx, || self.copy_file(&ctx, &job, &s, &d, &st))
            .await;
        if res.is_err() {
            // Cancelado o sin reintentos: el parcial no se deja huérfano.
            let _ = self
                .ends(dir)
                .1
                .remove_file(&format!("{d}{PART_SUFFIX}"))
                .await;
        }
        res
    }

    async fn exec(self: &Arc<Self>, ctx: &Arc<Ctx>, job: &Arc<Job>) -> Result<u64> {
        let mut copies = JoinSet::new();
        let mut bytes = 0;
        let mut res = self.walk(ctx, job, &mut copies, &mut bytes).await;
        // Se espera a todas aunque algo falle, para que cada una borre su parcial.
        loop {
            if res.is_err() {
                ctx.stop.store(true, SeqCst);
            }
            let Some(r) = copies.join_next().await else {
                return res.map(|()| bytes);
            };
            match copied(r) {
                Ok(n) => bytes += n,
                Err(e) => res = res.and(Err(e)),
            }
        }
    }

    /// Recorre el origen creando carpetas y lanza en `copies` la copia de cada fichero.
    async fn walk(
        self: &Arc<Self>,
        ctx: &Arc<Ctx>,
        job: &Arc<Job>,
        copies: &mut JoinSet<Result<u64>>,
        bytes: &mut u64,
    ) -> Result<()> {
        let dir = job.direction;
        let mut root = self
            .retry(ctx, || async { self.ends(dir).0.stat(&job.src).await })
            .await?
            .ok_or_else(|| Error::NotFound(job.src.clone()))?;
        // Un enlace pedido expresamente se sigue; los de dentro de un árbol no (bucles).
        if root.kind == Kind::Symlink {
            root = self
                .retry(ctx, || async { self.ends(dir).0.target(&job.src).await })
                .await?
                .ok_or_else(|| Error::NotFound(job.src.clone()))?;
        }
        let parallel = self.opts.files.min(self.remote().parallel_files()).max(1);
        let mut stack = vec![(job.src.clone(), job.dst.clone(), root, true)];
        while let Some((s, d, st, is_root)) = stack.pop() {
            match st.kind {
                Kind::Dir => {
                    if !job.recursive {
                        return Err(Error::Protocol(t!(CATALOG, "xfer.queue.is_dir", s = s)));
                    }
                    if self
                        .retry(ctx, || async { self.ends(dir).1.stat(&d).await })
                        .await?
                        .is_none()
                    {
                        self.retry(ctx, || async { self.ends(dir).1.mkdir(&d).await })
                            .await?;
                    }
                    let mut list = self
                        .retry(ctx, || async { self.ends(dir).0.list(&s).await })
                        .await?;
                    list.sort_by(|a, b| b.name.cmp(&a.name)); // pop → orden alfabético
                    for e in list {
                        if safe_name(&e.name) && matches!(e.kind, Kind::File | Kind::Dir) {
                            stack.push((join(&s, &e.name), join(&d, &e.name), e, false));
                        }
                    }
                }
                Kind::File => {
                    let room = if st.size > BIG { 1 } else { parallel };
                    while copies.len() >= room {
                        if let Some(r) = copies.join_next().await {
                            *bytes += copied(r)?;
                        }
                    }
                    copies.spawn(self.clone().copy_with_retry(
                        ctx.clone(),
                        job.clone(),
                        (s, d),
                        is_root.then_some(st),
                    ));
                }
                _ => {} // enlaces y especiales no se transfieren
            }
        }
        Ok(())
    }

    async fn run(self: Arc<Self>, ctx: Ctx, job: Job) {
        let (ctx, job) = (Arc::new(ctx), Arc::new(job));
        let res = match self.slots.acquire().await {
            Ok(_permit) => match self.gate(&ctx).await {
                Ok(()) => self.exec(&ctx, &job).await,
                Err(e) => Err(e),
            },
            Err(_) => Err(Error::Cancelled),
        };
        match res {
            Ok(bytes) => {
                self.ok.fetch_add(1, SeqCst);
                self.emit(QueueEvent::Finished { id: ctx.id, bytes });
            }
            Err(Error::Cancelled) => self.emit(QueueEvent::Cancelled { id: ctx.id }),
            Err(e) => {
                self.failed.fetch_add(1, SeqCst);
                self.emit(QueueEvent::Failed {
                    id: ctx.id,
                    error: e.to_string(),
                    kind: e.kind(),
                });
            }
        }
        lock(&self.cancels).remove(&ctx.id);
        self.pending.send_modify(|n| *n -= 1);
    }
}

impl Queue {
    /// `local` y `remote` son los dos extremos. Hay que construirla dentro de un runtime
    /// de tokio (`push` lanza tareas).
    pub fn new(
        local: Arc<dyn RemoteFs>,
        remote: Arc<dyn RemoteFs>,
        opts: QueueOptions,
        events: UnboundedSender<QueueEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                local,
                remote: Mutex::new(remote),
                reconnect: Mutex::new(None),
                reconnecting: tokio::sync::Mutex::new(()),
                slots: Semaphore::new(opts.parallel.max(1)),
                opts,
                events,
                paused: AtomicBool::new(false),
                cancels: Mutex::new(HashMap::new()),
                busy: Mutex::default(),
                bucket: Mutex::new(Instant::now()),
                pending: watch::channel(0).0,
                ok: AtomicUsize::new(0),
                failed: AtomicUsize::new(0),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    /// Activa la reconexión: ante un error de red/E/S se pide un `remote` nuevo con `f`.
    #[must_use]
    pub fn with_reconnect(self, f: Reconnect) -> Self {
        *lock(&self.inner.reconnect) = Some(f);
        self
    }

    pub fn push(&self, job: Job) -> JobId {
        let i = &self.inner;
        let id = i.next_id.fetch_add(1, SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&i.cancels).insert(id, cancel.clone());
        i.pending.send_modify(|n| *n += 1);
        tokio::spawn(i.clone().run(
            Ctx {
                id,
                cancel,
                stop: AtomicBool::new(false),
            },
            job,
        ));
        id
    }

    /// Con `true`, los trabajos en curso se detienen en el siguiente bloque.
    pub fn pause(&self, paused: bool) {
        self.inner.paused.store(paused, SeqCst);
    }

    pub fn cancel(&self, id: JobId) {
        if let Some(c) = lock(&self.inner.cancels).get(&id) {
            c.store(true, SeqCst);
        }
    }

    /// Espera a que se vacíe la cola. Devuelve (correctos, fallidos) acumulados.
    pub async fn wait(&self) -> (usize, usize) {
        let mut rx = self.inner.pending.subscribe();
        let _ = rx.wait_for(|n| *n == 0).await;
        (self.inner.ok.load(SeqCst), self.inner.failed.load(SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_que_en_disco_pueden_ser_el_mismo() {
        let k = |d: &str| claim_key(Direction::Download, d);
        assert_eq!(k("d/INFORME.pdf"), k("D/informe.PDF"));
        assert_eq!(k("d/x"), k("d/x.friki-part"));
        assert_eq!(k("d/x"), k("d/X.FRIKI-PART.friki-part"));
        assert_eq!(k("caf\u{e9}"), k("cafe\u{301}"));
        assert_eq!(k("caf\u{c9}"), k("CAFE\u{301}"));
        assert_ne!(k("d/x"), k("d/y"));
        assert_ne!(k("d/\u{65e5}"), k("d/\u{672c}"));
        assert_ne!(k("x"), claim_key(Direction::Upload, "x"));
    }

    #[test]
    fn transport_errors_are_retryable() {
        use russh_sftp::client::error::Error as E;
        assert!(retryable(&crate::sftp::map_err(E::Timeout)));
        assert!(retryable(&crate::sftp::map_err(E::IO("roto".into()))));
        assert!(!retryable(&Error::NotFound("x".into())));
    }
}
