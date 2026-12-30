//! SFTP, sistema de ficheros (local y remoto) y transferencias.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, MutexGuard, PoisonError};

use friki_xfer::local::LocalFs;
use friki_xfer::queue::{Direction as QDir, Job, Queue, QueueEvent, Resume};
use friki_xfer::{Entry, Kind, RemoteFs, join, safe_name};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, FilePath};
use tokio::sync::{mpsc, oneshot};

use crate::dto::{
    AppEvent, ConnId, Direction, EntryDto, EntryKind, FsRef, JobId, SftpId, TransferEvent, XferJob,
};
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;
use crate::state::{AppState, QueueHandle, SftpHandle};

/// Tope de trabajos por llamada y de longitud de ruta (IPC no confiable).
const MAX_BATCH: usize = 1000;
const MAX_PATH: usize = 4096;
/// Enlaces que se consultan a la vez al listar.
const MAX_LINKS: usize = 64;

fn queues(state: &AppState) -> MutexGuard<'_, HashMap<(SftpId, String), QueueHandle>> {
    state.queues.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Directorio personal del usuario.
pub(crate) fn home() -> Result<PathBuf, CmdError> {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("sftp.no_home")))
}

/// Diálogo nativo (lo abre Rust: el webview no tiene `dialog`). `None` = cancelado.
pub(crate) async fn pick(app: &AppHandle, folder: bool) -> Option<PathBuf> {
    let (tx, rx) = oneshot::channel();
    let cb = move |p: Option<FilePath>| {
        let _ = tx.send(p.and_then(|p| p.into_path().ok()));
    };
    let dialog = app.dialog().file();
    #[cfg(desktop)]
    if folder {
        dialog.pick_folder(cb);
    } else {
        dialog.pick_file(cb);
    }
    // shortcut: en móvil el plugin no elige carpetas; se responde como cancelado. Resolver con la UI móvil (TODO §16).
    #[cfg(mobile)]
    if folder {
        cb(None);
    } else {
        dialog.pick_file(cb);
    }
    rx.await.ok().flatten()
}

fn check_path(p: &str) -> Result<(), CmdError> {
    if p.is_empty() || p.len() > MAX_PATH || p.contains('\0') {
        return Err(CmdError::invalid(t!("sftp.bad_path")));
    }
    Ok(())
}

/// Ruta local relativa a su raíz (LocalFs la vuelve a comprobar al ejecutarla).
fn check_rel(p: &str) -> Result<(), CmdError> {
    check_path(p)?;
    if Path::new(p)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(CmdError::invalid(t!("sftp.outside_root")));
    }
    Ok(())
}

/// Raíz local válida: absoluta y directorio existente.
fn local_fs(root: &str) -> Result<LocalFs, CmdError> {
    let p = Path::new(root);
    if root.is_empty() || !p.is_absolute() || !p.is_dir() {
        return Err(CmdError::invalid(t!("sftp.bad_root")));
    }
    Ok(LocalFs::new(p))
}

/// En local, las rutas son relativas a la raíz (`""` o `"."` = la raíz). Las absolutas se rechazan
/// con un mensaje claro, y la raíz no se puede modificar. En remoto no cambia nada.
fn check_fs_path(fs: &FsRef, path: &str, modifies: bool) -> Result<(), CmdError> {
    if !matches!(fs, FsRef::Local { .. }) {
        return Ok(());
    }
    let p = Path::new(path);
    if p.has_root() {
        return Err(CmdError::invalid(t!("sftp.absolute")));
    }
    if modifies && p.components().all(|c| c == Component::CurDir) {
        return Err(CmdError::invalid(t!("sftp.root_readonly")));
    }
    Ok(())
}

fn remote_fs(state: &AppState, sftp: SftpId) -> Result<Arc<dyn RemoteFs>, CmdError> {
    state
        .sftps
        .with(sftp, |h| h.fs.clone())
        .ok_or_else(|| CmdError::new(ErrorKind::Notfound, t!("sftp.session_unknown")))
}

fn fs_for(state: &AppState, fs: &FsRef) -> Result<Arc<dyn RemoteFs>, CmdError> {
    match fs {
        FsRef::Local { root } => Ok(Arc::new(local_fs(root)?)),
        FsRef::Remote { sftp } => remote_fs(state, *sftp),
    }
}

fn kind_dto(k: Kind) -> EntryKind {
    match k {
        Kind::File => EntryKind::File,
        Kind::Dir => EntryKind::Dir,
        Kind::Symlink => EntryKind::Symlink,
        Kind::Other => EntryKind::Other,
    }
}

fn entry_dto(e: Entry) -> EntryDto {
    EntryDto {
        name: e.name,
        path: e.path,
        kind: kind_dto(e.kind),
        target: None,
        size: e.size,
        mtime: e.mtime,
        mode: e.mode,
    }
}

/// Averigua a qué apuntan los enlaces de un listado, por tandas en paralelo: en SFTP cada uno
/// cuesta un viaje al servidor.
async fn resolve_links(fs: &Arc<dyn RemoteFs>, list: &mut [EntryDto]) {
    let mut links: Vec<&mut EntryDto> = list
        .iter_mut()
        .filter(|e| e.kind == EntryKind::Symlink)
        .collect();
    for batch in links.chunks_mut(MAX_LINKS) {
        let mut set = tokio::task::JoinSet::new();
        for (i, e) in batch.iter().enumerate() {
            let (fs, path) = (fs.clone(), e.path.clone());
            set.spawn(async move { (i, fs.target(&path).await) });
        }
        while let Some(r) = set.join_next().await {
            if let Ok((i, Ok(Some(t)))) = r {
                batch[i].target = Some(kind_dto(t.kind));
                if t.kind == Kind::File {
                    batch[i].size = t.size;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ sesión SFTP

#[tauri::command]
pub async fn sftp_open(state: State<'_, AppState>, conn: ConnId) -> Result<SftpId, CmdError> {
    sftp_open_op(&state, conn).await
}

pub async fn sftp_open_op(state: &AppState, conn: ConnId) -> Result<SftpId, CmdError> {
    if state.conns.with(conn, |c| c.conn.is_none()) == Some(true) {
        // FTP: la sesión de ficheros se abrió al conectar.
        return state
            .sftps
            .find(|s| s.conn == Some(conn))
            .ok_or_else(|| CmdError::new(ErrorKind::Notfound, t!("sftp.session_unknown")));
    }
    let c = state.conn(conn)?;
    let fs: Arc<dyn RemoteFs> = Arc::from(friki_xfer::sftp::open(&c).await?);
    Ok(state.sftps.insert(SftpHandle {
        fs,
        paused: AtomicBool::new(false),
        conn: Some(conn),
    }))
}

/// Carpeta en la que empieza el panel remoto: la personal, o `/` si el servidor no la da.
#[tauri::command]
pub async fn sftp_home(state: State<'_, AppState>, sftp: SftpId) -> Result<String, CmdError> {
    sftp_home_op(&state, sftp).await
}

pub async fn sftp_home_op(state: &AppState, sftp: SftpId) -> Result<String, CmdError> {
    let home = remote_fs(state, sftp)?.home().await;
    Ok(home
        .ok()
        .filter(|h| h.starts_with('/') && check_path(h).is_ok())
        .unwrap_or_else(|| "/".into()))
}

/// Raíz inicial del panel local. En Android, `FrikiTerm/` dentro de la carpeta de descargas de la app
/// (`Android/data/<app>/files/Download`, sin permisos); en escritorio, el directorio personal.
#[tauri::command]
pub async fn local_root(app: AppHandle, _state: State<'_, AppState>) -> Result<String, CmdError> {
    if cfg!(target_os = "android") {
        // shortcut: solo el directorio de la app; para elegir cualquier carpeta hace falta SAF (content://).
        let dir = app
            .path()
            .download_dir()
            .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?
            .join("FrikiTerm");
        std::fs::create_dir_all(&dir)
            .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?;
        return Ok(dir.to_string_lossy().into_owned());
    }
    Ok(home()?.to_string_lossy().into_owned())
}

/// El diálogo lo abre Rust con tauri-plugin-dialog. En Android la UI no lo ofrece (ver `local_root`).
#[tauri::command]
pub async fn local_pick_root(app: AppHandle) -> Result<Option<String>, CmdError> {
    if cfg!(target_os = "android") {
        return crate::error::not_on_android(&t!("sftp.pick_folder"));
    }
    Ok(pick(&app, true)
        .await
        .map(|p| p.to_string_lossy().into_owned()))
}

// ------------------------------------------------------------------ sistema de ficheros

pub async fn fs_list_op(
    state: &AppState,
    fs: &FsRef,
    path: &str,
) -> Result<Vec<EntryDto>, CmdError> {
    // "" = raíz (o cwd en SFTP): se pide como ".".
    let path = if path.is_empty() { "." } else { path };
    check_path(path)?;
    check_fs_path(fs, path, false)?;
    let r = fs_for(state, fs)?;
    let mut list: Vec<_> = r.list(path).await?.into_iter().map(entry_dto).collect();
    resolve_links(&r, &mut list).await;
    Ok(list)
}

pub async fn fs_mkdir_op(state: &AppState, fs: &FsRef, path: &str) -> Result<(), CmdError> {
    check_path(path)?;
    check_fs_path(fs, path, true)?;
    Ok(fs_for(state, fs)?.mkdir(path).await?)
}

pub async fn fs_rename_op(
    state: &AppState,
    fs: &FsRef,
    from: &str,
    to: &str,
) -> Result<(), CmdError> {
    check_path(from)?;
    check_path(to)?;
    check_fs_path(fs, from, true)?;
    check_fs_path(fs, to, true)?;
    Ok(fs_for(state, fs)?.rename(from, to).await?)
}

/// Borra `path`; con `recursive`, vacía primero los directorios. Los enlaces no se siguen.
pub async fn fs_remove_op(
    state: &AppState,
    fs: &FsRef,
    path: &str,
    recursive: bool,
) -> Result<(), CmdError> {
    check_path(path)?;
    check_fs_path(fs, path, true)?;
    let r = fs_for(state, fs)?;
    let st = r
        .stat(path)
        .await?
        .ok_or_else(|| CmdError::new(ErrorKind::Notfound, t!("sftp.not_exists")))?;
    match (st.kind, recursive) {
        (Kind::Dir, true) => remove_tree(r.as_ref(), path).await?,
        (Kind::Dir, false) => r.remove_dir(path).await?,
        _ => r.remove_file(path).await?,
    }
    Ok(())
}

fn remove_tree<'a>(
    fs: &'a dyn RemoteFs,
    path: &'a str,
) -> Pin<Box<dyn Future<Output = friki_xfer::Result<()>> + Send + 'a>> {
    Box::pin(async move {
        for e in fs.list(path).await? {
            if e.kind == Kind::Dir {
                remove_tree(fs, &e.path).await?;
            } else {
                fs.remove_file(&e.path).await?;
            }
        }
        fs.remove_dir(path).await
    })
}

#[tauri::command]
pub async fn fs_list(
    state: State<'_, AppState>,
    fs: FsRef,
    path: String,
) -> Result<Vec<EntryDto>, CmdError> {
    fs_list_op(&state, &fs, &path).await
}

#[tauri::command]
pub async fn fs_mkdir(state: State<'_, AppState>, fs: FsRef, path: String) -> Result<(), CmdError> {
    fs_mkdir_op(&state, &fs, &path).await
}

#[tauri::command]
pub async fn fs_rename(
    state: State<'_, AppState>,
    fs: FsRef,
    from: String,
    to: String,
) -> Result<(), CmdError> {
    fs_rename_op(&state, &fs, &from, &to).await
}

#[tauri::command]
pub async fn fs_remove(
    state: State<'_, AppState>,
    fs: FsRef,
    path: String,
    recursive: bool,
) -> Result<(), CmdError> {
    fs_remove_op(&state, &fs, &path, recursive).await
}

// ------------------------------------------------------------------ transferencias

/// Id de trabajo global: la cola (`seq`) en lo alto y su id local abajo.
fn gid(seq: u64, local: JobId) -> JobId {
    (seq << 32) | (local & 0xffff_ffff)
}

fn map_event(seq: u64, ev: QueueEvent) -> TransferEvent {
    match ev {
        QueueEvent::Started {
            id,
            file,
            total,
            offset,
        } => TransferEvent::Started {
            id: gid(seq, id),
            file,
            total,
            offset,
        },
        QueueEvent::Progress { id, file, done } => TransferEvent::Progress {
            id: gid(seq, id),
            file,
            done,
        },
        QueueEvent::Retrying { id, attempt, error } => TransferEvent::Retrying {
            id: gid(seq, id),
            attempt,
            error,
        },
        QueueEvent::Finished { id, bytes } => TransferEvent::Finished {
            id: gid(seq, id),
            bytes,
        },
        QueueEvent::Failed { id, error, kind } => TransferEvent::Failed {
            id: gid(seq, id),
            error,
            error_kind: match kind {
                friki_xfer::ErrorKind::Network => ErrorKind::Network,
                friki_xfer::ErrorKind::NotFound => ErrorKind::Notfound,
                friki_xfer::ErrorKind::PermissionDenied => ErrorKind::Denied,
                friki_xfer::ErrorKind::Protocol
                | friki_xfer::ErrorKind::Cancelled
                | friki_xfer::ErrorKind::Other => ErrorKind::Other,
            },
        },
        QueueEvent::Cancelled { id } => TransferEvent::Cancelled { id: gid(seq, id) },
    }
}

async fn forward_events(
    state: AppState,
    key: (SftpId, String),
    seq: u64,
    mut rx: mpsc::UnboundedReceiver<QueueEvent>,
) {
    while let Some(ev) = rx.recv().await {
        let terminal = matches!(
            ev,
            QueueEvent::Finished { .. } | QueueEvent::Failed { .. } | QueueEvent::Cancelled { .. }
        );
        state.emit(AppEvent::Transfer {
            sftp: key.0,
            ev: map_event(seq, ev),
        });
        if terminal {
            job_done(&state, &key, seq);
        }
    }
}

/// Un trabajo de la cola acabó. Si era el último pendiente, la cola se libera: su bucle de eventos
/// termina al soltarse (no quedan colas por cada carpeta subida).
fn job_done(state: &AppState, key: &(SftpId, String), seq: u64) {
    let mut qs = queues(state);
    let Some(h) = qs.get_mut(key).filter(|h| h.seq == seq) else {
        return;
    };
    h.pending = h.pending.saturating_sub(1);
    if h.pending == 0 {
        qs.remove(key);
    }
}

/// Crea la cola de (sftp, raíz local) si no existe. Requiere runtime de tokio.
fn ensure_queue(state: &AppState, sftp: SftpId, root: &str) -> Result<(), CmdError> {
    let mut qs = queues(state);
    let key = (sftp, root.to_string());
    if qs.contains_key(&key) {
        return Ok(());
    }
    let handle = state
        .sftps
        .with(sftp, |h| (h.fs.clone(), h.paused.load(Relaxed), h.conn))
        .ok_or_else(|| CmdError::new(ErrorKind::Notfound, t!("sftp.session_unknown")))?;
    let local: Arc<dyn RemoteFs> = Arc::new(local_fs(root)?);
    let seq = state.queue_seq.fetch_add(1, Relaxed) + 1;
    let (tx, rx) = mpsc::unbounded_channel();
    let mut queue = Queue::new(
        local,
        handle.0,
        super::settings::current().queue_options(),
        tx,
    );
    // FTP rehace sus conexiones solo; reabrir sobre la misma conexión es cosa de SSH.
    if let Some(conn) = handle.2.filter(|c| state.conn(*c).is_ok()) {
        // Tras un corte de red reabre SFTP sobre la misma conexión (si ya no existe, el trabajo falla).
        let st = state.clone();
        queue = queue.with_reconnect(Arc::new(move || {
            let st = st.clone();
            Box::pin(async move {
                let c = st
                    .conn(conn)
                    .map_err(|e| friki_xfer::Error::Protocol(e.message))?;
                Ok(Arc::from(friki_xfer::sftp::open(&c).await?))
            })
        }));
    }
    queue.pause(handle.1);
    tokio::spawn(forward_events(state.clone(), key.clone(), seq, rx));
    qs.insert(
        key,
        QueueHandle {
            seq,
            queue,
            pending: 0,
        },
    );
    Ok(())
}

fn to_job(j: XferJob) -> Job {
    Job {
        direction: match j.direction {
            Direction::Upload => QDir::Upload,
            Direction::Download => QDir::Download,
        },
        src: j.src,
        dst: j.dst,
        recursive: j.recursive,
        // ponytail: reanudación siempre automática; sin opción en el contrato.
        resume: Resume::Auto,
        preserve_mtime: true,
    }
}

fn push_jobs(
    state: &AppState,
    sftp: SftpId,
    root: &str,
    jobs: Vec<Job>,
) -> Result<Vec<JobId>, CmdError> {
    ensure_queue(state, sftp, root)?;
    let mut qs = queues(state);
    let h = qs
        .get_mut(&(sftp, root.to_string()))
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("sftp.queue_lost")))?;
    h.pending += jobs.len();
    let (seq, queue) = (h.seq, &h.queue);
    Ok(jobs.into_iter().map(|j| gid(seq, queue.push(j))).collect())
}

pub fn xfer_enqueue_op(
    state: &AppState,
    sftp: SftpId,
    local_root: &str,
    jobs: Vec<XferJob>,
) -> Result<Vec<JobId>, CmdError> {
    local_fs(local_root)?;
    if jobs.is_empty() || jobs.len() > MAX_BATCH {
        return Err(CmdError::invalid(t!("sftp.bad_jobs")));
    }
    for j in &jobs {
        let (local, remote) = match j.direction {
            Direction::Upload => (&j.src, &j.dst),
            Direction::Download => (&j.dst, &j.src),
        };
        check_rel(local)?;
        check_path(remote)?;
    }
    let jobs = jobs.into_iter().map(to_job).collect();
    push_jobs(state, sftp, local_root, jobs)
}

/// Sube rutas absolutas existentes. Cada una usa como raíz su carpeta padre.
pub fn xfer_upload_paths_op(
    state: &AppState,
    sftp: SftpId,
    paths: &[String],
    remote_dir: &str,
) -> Result<Vec<JobId>, CmdError> {
    if paths.is_empty() || paths.len() > MAX_BATCH {
        return Err(CmdError::invalid(t!("sftp.bad_paths")));
    }
    check_path(remote_dir)?;
    let mut out = Vec::new();
    for p in paths {
        let abs = Path::new(p);
        let Some(name) = abs.file_name() else {
            return Err(CmdError::invalid(t!("sftp.bad_path")));
        };
        let name = name
            .to_str()
            .filter(|n| safe_name(n))
            .ok_or_else(|| CmdError::invalid(t!("sftp.bad_name")))?;
        if !abs.is_absolute() || !abs.exists() {
            return Err(CmdError::invalid(t!("sftp.not_absolute")));
        }
        // Un enlace elegido por el usuario se sube con su nombre y el contenido de su destino,
        // que suele estar en otra carpeta: la raíz es la del destino.
        let real = if abs.is_symlink() {
            abs.canonicalize()
                .map_err(|_| CmdError::invalid(t!("sftp.not_absolute")))?
        } else {
            abs.to_path_buf()
        };
        let (Some(parent), Some(src)) = (real.parent(), real.file_name()) else {
            return Err(CmdError::invalid(t!("sftp.bad_path")));
        };
        let (Some(root), Some(src)) = (parent.to_str(), src.to_str()) else {
            return Err(CmdError::invalid(t!("sftp.not_utf8")));
        };
        let job = Job {
            direction: QDir::Upload,
            src: src.to_string(),
            dst: join(remote_dir, name),
            recursive: abs.is_dir(),
            resume: Resume::Auto,
            preserve_mtime: true,
        };
        out.extend(push_jobs(state, sftp, root, vec![job])?);
    }
    Ok(out)
}

pub fn xfer_cancel_op(state: &AppState, sftp: SftpId, job: JobId) -> Result<(), CmdError> {
    remote_fs(state, sftp)?;
    let (seq, local) = (job >> 32, job & 0xffff_ffff);
    if let Some((_, h)) = queues(state)
        .iter()
        .find(|((s, _), h)| *s == sftp && h.seq == seq)
    {
        h.queue.cancel(local);
    }
    Ok(())
}

pub fn xfer_pause_op(state: &AppState, sftp: SftpId, paused: bool) -> Result<(), CmdError> {
    remote_fs(state, sftp)?;
    state.sftps.with(sftp, |h| h.paused.store(paused, Relaxed));
    for ((s, _), h) in queues(state).iter() {
        if *s == sftp {
            h.queue.pause(paused);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn xfer_enqueue(
    state: State<'_, AppState>,
    sftp: SftpId,
    local_root: String,
    jobs: Vec<XferJob>,
) -> Result<Vec<JobId>, CmdError> {
    xfer_enqueue_op(&state, sftp, &local_root, jobs)
}

/// Diálogo nativo para elegir ficheros que subir. Vacío = cancelado.
#[tauri::command]
pub async fn pick_upload_files(app: AppHandle) -> Vec<String> {
    let (tx, rx) = oneshot::channel();
    app.dialog().file().pick_files(move |p| {
        let _ = tx.send(p.unwrap_or_default());
    });
    rx.await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok()?.into_os_string().into_string().ok())
        .collect()
}

#[tauri::command]
pub async fn xfer_upload_paths(
    state: State<'_, AppState>,
    sftp: SftpId,
    paths: Vec<String>,
    remote_dir: String,
) -> Result<Vec<JobId>, CmdError> {
    xfer_upload_paths_op(&state, sftp, &paths, &remote_dir)
}

#[tauri::command]
pub async fn xfer_cancel(
    state: State<'_, AppState>,
    sftp: SftpId,
    job: JobId,
) -> Result<(), CmdError> {
    xfer_cancel_op(&state, sftp, job)
}

#[tauri::command]
pub async fn xfer_pause(
    state: State<'_, AppState>,
    sftp: SftpId,
    paused: bool,
) -> Result<(), CmdError> {
    xfer_pause_op(&state, sftp, paused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// Directorio temporal único; se borra al salir del test.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let p = std::env::temp_dir()
                .join(format!("friki-sftp-{tag}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn s(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn local(root: &Tmp) -> FsRef {
        FsRef::Local { root: root.s() }
    }

    #[tokio::test]
    async fn fs_crud_en_directorio_temporal() {
        let t = Tmp::new("crud");
        let st = AppState::default();
        let fs = local(&t);
        fs_mkdir_op(&st, &fs, "a").await.unwrap();
        fs_mkdir_op(&st, &fs, "a/b").await.unwrap();
        std::fs::write(t.0.join("a/b/f.txt"), b"hola").unwrap();
        let names: Vec<_> = fs_list_op(&st, &fs, "a")
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["b"]);
        fs_rename_op(&st, &fs, "a/b/f.txt", "a/g.txt")
            .await
            .unwrap();
        assert!(t.0.join("a/g.txt").is_file());
        // No vacío y sin recursivo: falla.
        assert!(fs_remove_op(&st, &fs, "a", false).await.is_err());
        fs_remove_op(&st, &fs, "a", true).await.unwrap();
        assert!(!t.0.join("a").exists());
    }

    #[tokio::test]
    async fn traversal_y_absolutas_se_rechazan() {
        let t = Tmp::new("trav");
        let st = AppState::default();
        let fs = local(&t);
        for bad in ["../x", "a/../../x", "/etc", "a/..", "\0"] {
            let e = fs_mkdir_op(&st, &fs, bad).await.unwrap_err();
            assert!(
                matches!(e.kind, ErrorKind::Denied | ErrorKind::Invalid),
                "{bad:?}: {e:?}"
            );
        }
        let e = fs_list_op(&st, &FsRef::Local { root: "rel".into() }, "")
            .await
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        let e = fs_remove_op(&st, &fs, "../etc", true).await.unwrap_err();
        assert!(matches!(e.kind, ErrorKind::Denied | ErrorKind::Invalid));
        assert!(
            fs_list_op(&st, &FsRef::Remote { sftp: 99 }, "/")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn local_raiz_y_absolutas_con_mensaje_claro() {
        let t = Tmp::new("raiz");
        let st = AppState::default();
        let fs = local(&t);
        fs_mkdir_op(&st, &fs, "a").await.unwrap();
        for raiz in ["", "."] {
            let names: Vec<_> = fs_list_op(&st, &fs, raiz)
                .await
                .unwrap()
                .into_iter()
                .map(|e| e.name)
                .collect();
            assert_eq!(names, ["a"], "raíz {raiz:?}");
        }
        let e = fs_list_op(&st, &fs, &t.s()).await.unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert!(e.message.contains("relativas"), "{}", e.message);
        // La raíz local no se borra ni se renombra.
        let e = fs_remove_op(&st, &fs, ".", true).await.unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert!(t.0.join("a").is_dir());
    }

    #[test]
    fn enqueue_valida_antes_de_encolar() {
        let t = Tmp::new("enq");
        let st = AppState::default();
        let job = |src: &str| XferJob {
            direction: Direction::Upload,
            src: src.into(),
            dst: "x".into(),
            recursive: false,
        };
        // Sin runtime: la validación falla antes de tocar tokio.
        let e = xfer_enqueue_op(&st, 1, &t.s(), vec![job("../fuera")]).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        let e = xfer_enqueue_op(&st, 1, "relativa", vec![job("a")]).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        let e = xfer_enqueue_op(&st, 1, &t.s(), vec![]).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        let e = xfer_upload_paths_op(&st, 1, &["relativa".into()], "/").unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
    }

    #[test]
    fn job_ids_codifican_la_cola() {
        assert_eq!(gid(3, 7), (3 << 32) | 7);
        assert_eq!(gid(3, 7) >> 32, 3);
        assert!(gid(1 << 20, 1) < (1u64 << 53));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn listado_dice_a_que_apunta_cada_enlace() {
        use std::os::unix::fs::symlink;
        let (dir, fuera) = (Tmp::new("links"), Tmp::new("fuera"));
        std::fs::create_dir(dir.0.join("d")).unwrap();
        std::fs::write(dir.0.join("f"), b"1234").unwrap();
        for (to, name) in [("d", "a-dir"), ("f", "a-file"), ("nada", "roto")] {
            symlink(to, dir.0.join(name)).unwrap();
        }
        symlink(&fuera.0, dir.0.join("fuera")).unwrap();
        let fs = FsRef::Local { root: dir.s() };
        let list = fs_list_op(&AppState::default(), &fs, "").await.unwrap();
        let get = |n: &str| list.iter().find(|e| e.name == n).unwrap();
        assert_eq!(get("a-dir").target, Some(EntryKind::Dir));
        assert_eq!(get("a-file").target, Some(EntryKind::File));
        assert_eq!(get("a-file").size, 4);
        // Roto, o fuera de la carpeta elegida: no se sigue.
        assert_eq!(get("roto").target, None);
        assert_eq!(get("fuera").target, None);
        assert_eq!(get("d").target, None);
    }

    /// Cola de extremo a extremo con LocalFs como «remoto»: sube un fichero y comprueba el destino.
    #[tokio::test]
    async fn sube_fichero_por_la_cola() {
        let src = Tmp::new("qsrc");
        let dst = Tmp::new("qdst");
        std::fs::write(src.0.join("f.txt"), b"contenido").unwrap();
        let st = AppState::default();
        let remote = SftpHandle {
            fs: Arc::new(LocalFs::new(&dst.0)),
            paused: AtomicBool::new(false),
            conn: None,
        };
        let sftp = st.sftps.insert(remote);
        let ids = xfer_enqueue_op(
            &st,
            sftp,
            &src.s(),
            vec![XferJob {
                direction: Direction::Upload,
                src: "f.txt".into(),
                dst: "g.txt".into(),
                recursive: false,
            }],
        )
        .unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0] >> 32, 1);
        let target = dst.0.join("g.txt");
        for _ in 0..200 {
            if target.is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"contenido");
        // Sin trabajos pendientes la cola se libera (antes quedaba para siempre).
        for _ in 0..200 {
            if st.queues.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(st.queues.lock().unwrap().is_empty());
        xfer_cancel_op(&st, sftp, ids[0]).unwrap();
        xfer_pause_op(&st, sftp, true).unwrap();
    }
}
