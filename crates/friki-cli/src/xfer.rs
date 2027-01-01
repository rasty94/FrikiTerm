//! `ls`, `get`, `put`, `cp`, `sync` y `ftp`: transferencias sin TUI sobre `friki-xfer`.

use std::collections::{HashMap, HashSet};
use std::io::IsTerminal;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use friki_cli::cli::{CpArgs, FtpAction, FtpConn, GetArgs, LsArgs, PutArgs, SyncArgs};
use friki_core::config::FtpSecurity;
use friki_ssh::{Connection, Zeroizing};
use friki_xfer::cache::DirCache;
use friki_xfer::ftp::{self, FtpOptions};
use friki_xfer::local::LocalFs;
use friki_xfer::queue::{Direction, Job, Queue, QueueEvent, QueueOptions, Resume};
use friki_xfer::sync::{Action, Filters, SyncMode, SyncOptions, plan, record};
use friki_xfer::{Entry, Kind, RemoteFs, join, safe_name, scp, sftp};
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::net::split_host_port;
use crate::{CodedError, EXIT_OTHER, UsageError, connect_target, failure_code, sanitize_remote};
use friki_xfer::ErrorKind;

type Fs = Arc<dyn RemoteFs>;

fn usage(msg: impl Into<String>) -> anyhow::Error {
    UsageError(msg.into()).into()
}

/// Separa `destino:ruta` (como scp: los `:` tras un `/` o dentro de `[..]` no cuentan).
/// Una letra y `:` seguidos de `\`, `/` o el fin (`C:\x`, `c:/x`, `C:`) es una unidad de
/// Windows, es decir una ruta local, en cualquier plataforma; un host de una letra se
/// escribe con usuario (`u@c:ruta`).
pub fn split_remote(spec: &str) -> Option<(&str, &str)> {
    let b = spec.as_bytes();
    if b.len() >= 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b.get(2), None | Some(b'\\' | b'/'))
    {
        return None;
    }
    let start = spec.find('@').map_or(0, |i| i + 1);
    let host_end = if spec[start..].starts_with('[') {
        start + spec[start..].find(']')? + 1
    } else {
        start
    };
    let colon = host_end + spec[host_end..].find(':')?;
    (!spec[..colon].contains('/') && colon > 0).then(|| (&spec[..colon], &spec[colon + 1..]))
}

fn need_remote(spec: &str) -> anyhow::Result<(&str, &str)> {
    split_remote(spec).ok_or_else(|| usage(m!("expected_target_path", spec = spec)))
}

/// Ruta remota vacía = directorio de entrada.
fn remote_path(p: &str) -> &str {
    if p.is_empty() { "." } else { p }
}

fn base_name(path: &str) -> anyhow::Result<&str> {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if safe_name(name) {
        Ok(name)
    } else {
        Err(usage(m!("no_name_for", path = path)))
    }
}

/// `https://…`, `http://…` o `s3://bucket/prefijo` (antes que `destino:ruta`).
fn is_url(spec: &str) -> bool {
    spec.starts_with("s3://") || spec.starts_with("http://") || spec.starts_with("https://")
}

/// Backend de una URL y la ruta dentro de él. HTTP/S es solo lectura.
fn url_fs(spec: &str, write: bool) -> anyhow::Result<(Fs, String)> {
    if let Some(rest) = spec.strip_prefix("s3://") {
        #[cfg(feature = "s3")]
        {
            let (bucket, key) = rest.split_once('/').unwrap_or((rest, ""));
            let o = friki_xfer::s3::S3Options::from_env(bucket);
            let fs = friki_xfer::s3::S3Fs::new(&o, friki_xfer::s3::credentials_from_env()?)?;
            let fs: Fs = Arc::new(fs);
            return Ok((fs, key.to_string()));
        }
        #[cfg(not(feature = "s3"))]
        {
            let _ = rest;
            return Err(usage(m!("s3_not_built")));
        }
    }
    if write {
        return Err(usage(m!("http_read_only")));
    }
    #[cfg(feature = "http")]
    {
        // Origen (`https://host:puerto`) y ruta con query; la ruta vacía es `/`.
        let i = spec.find("://").map_or(0, |i| i + 3);
        let end = spec[i..].find('/').map_or(spec.len(), |j| i + j);
        let path = if end == spec.len() { "/" } else { &spec[end..] };
        let fs: Fs = Arc::new(friki_xfer::http::HttpFs::new(&spec[..end])?);
        Ok((fs, path.to_string()))
    }
    #[cfg(not(feature = "http"))]
    Err(usage(m!("http_not_built")))
}

async fn open_sftp(conn: &Connection) -> anyhow::Result<Fs> {
    Ok(Arc::from(sftp::open(conn).await?))
}

// ------------------------------------------------------------------ rutas locales

/// Ruta absoluta y normalizada léxicamente (sin tocar el disco).
fn absolute(p: &Path) -> anyhow::Result<PathBuf> {
    let full = std::env::current_dir()?.join(p);
    let mut out = PathBuf::new();
    for c in full.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    Ok(out)
}

/// Raíz del sistema de ficheros de `p` (en Windows, su unidad) y la ruta relativa a ella
/// con `/` como separador (la que entiende `LocalFs`).
fn local_rel(p: &Path) -> anyhow::Result<(PathBuf, String)> {
    let abs = absolute(p)?;
    let root = abs.ancestors().last().unwrap_or(&abs).to_path_buf();
    let rel = abs
        .strip_prefix(&root)?
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    Ok((root, rel))
}

/// Un `LocalFs` sirve una sola raíz: todas las rutas locales deben compartirla.
fn same_root(root: &mut Option<PathBuf>, r: PathBuf) -> anyhow::Result<()> {
    match root {
        Some(prev) if *prev != r => Err(usage(m!("local_paths_different_drives"))),
        Some(_) => Ok(()),
        None => {
            *root = Some(r);
            Ok(())
        }
    }
}

// ------------------------------------------------------------------ cola y progreso

fn bar(file: &str, done: u64, total: Option<u64>) -> String {
    let file = sanitize_remote(file);
    match total.filter(|t| *t > 0) {
        Some(t) => {
            let pct = (done.min(t) * 100 / t) as usize;
            let n = pct / 5;
            format!("[{}{}] {pct:3}% {file}", "#".repeat(n), ".".repeat(20 - n))
        }
        None => format!("{done} bytes {file}"),
    }
}

/// Pinta los eventos de la cola (barra en stderr si es un TTY, JSON si se pide).
/// Devuelve el primer fallo.
async fn progress(
    mut rx: UnboundedReceiver<QueueEvent>,
    json: bool,
) -> Option<(String, ErrorKind)> {
    let tty = !json && std::io::stderr().is_terminal();
    // Una carpeta puede llevar varios ficheros a la vez en el mismo trabajo.
    let mut totals: HashMap<(u64, String), Option<u64>> = HashMap::new();
    let mut first = None;
    while let Some(ev) = rx.recv().await {
        match ev {
            QueueEvent::Started {
                id, file, total, ..
            } => {
                if json {
                    println!("{}", json!({"event":"started","file":file,"total":total}));
                }
                totals.insert((id, file), total);
            }
            QueueEvent::Progress { id, file, done } => {
                if json {
                    println!("{}", json!({"event":"progress","file":file,"done":done}));
                } else if tty {
                    let key = (id, file);
                    let total = totals.get(&key).copied().flatten();
                    eprint!("\r\x1b[K{}", bar(&key.1, done, total));
                }
            }
            QueueEvent::Retrying { attempt, error, .. } => {
                if json {
                    println!(
                        "{}",
                        json!({"event":"retrying","attempt":attempt,"error":error})
                    );
                } else {
                    eprintln!(
                        "\r\x1b[K{}",
                        m!(
                            "retrying",
                            attempt = attempt,
                            error = sanitize_remote(&error)
                        )
                    );
                }
            }
            QueueEvent::Finished { id, bytes } => {
                totals.retain(|k, _| k.0 != id);
                if json {
                    println!("{}", json!({"event":"finished","bytes":bytes}));
                } else if tty {
                    eprintln!("\r\x1b[K{}", m!("bytes_transferred", bytes = bytes));
                }
            }
            QueueEvent::Failed { id, error, kind } => {
                totals.retain(|k, _| k.0 != id);
                if json {
                    println!("{}", json!({"event":"failed","error":error}));
                } else {
                    eprintln!(
                        "\r\x1b[K{}",
                        m!("transfer_error", error = sanitize_remote(&error))
                    );
                }
                first.get_or_insert((error, kind));
            }
            QueueEvent::Cancelled { .. } => {}
        }
    }
    first
}

async fn run_jobs(local: Fs, remote: Fs, jobs: Vec<Job>, json: bool) -> anyhow::Result<()> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let queue = Queue::new(local, remote, QueueOptions::default(), tx);
    let printer = tokio::spawn(progress(rx, json));
    for job in jobs {
        queue.push(job);
    }
    let (ok, failed) = queue.wait().await;
    drop(queue);
    let first = printer.await.unwrap_or(None);
    if json {
        println!("{}", json!({"event":"done","ok":ok,"failed":failed}));
    }
    if failed > 0 {
        let (msg, kind) = first.unwrap_or_else(|| (m!("transfer_failed"), ErrorKind::Other));
        return Err(CodedError(
            failure_code(kind),
            m!(
                "transfers_failed",
                failed = failed,
                msg = sanitize_remote(&msg)
            ),
        )
        .into());
    }
    Ok(())
}

fn job(direction: Direction, src: String, dst: String, recursive: bool) -> Job {
    Job {
        direction,
        src,
        dst,
        recursive,
        // ponytail: sin reanudación; un destino parcial se reescribe entero.
        resume: Resume::Never,
        preserve_mtime: true,
    }
}

// ------------------------------------------------------------------ get / put

async fn download_fs(
    remote: Fs,
    rpaths: &[&str],
    local: Option<&Path>,
    recursive: bool,
    json: bool,
) -> anyhow::Result<()> {
    let into_dir = local.is_none_or(Path::is_dir);
    if rpaths.len() > 1 && !into_dir {
        return Err(usage(m!(
            "must_be_directory",
            path = local.map_or_else(String::new, |l| l.display().to_string())
        )));
    }
    let mut jobs = Vec::new();
    let mut root = None;
    let mut destinos = HashSet::new();
    for rpath in rpaths {
        let rpath = remote_path(rpath);
        let dest = match local {
            Some(l) if l.is_dir() => l.join(base_name(rpath)?),
            Some(l) => l.to_path_buf(),
            None => PathBuf::from(base_name(rpath)?),
        };
        // Dos orígenes con el mismo nombre base escribirían el mismo `.friki-part` a la vez.
        if !destinos.insert(dest.clone()) {
            return Err(usage(m!("duplicate_dest", path = dest.display())));
        }
        let (r, dst) = local_rel(&dest)?;
        same_root(&mut root, r)?;
        jobs.push(job(Direction::Download, rpath.to_string(), dst, recursive));
    }
    let Some(root) = root else { return Ok(()) };
    let fs: Fs = Arc::new(LocalFs::new(root));
    run_jobs(fs, remote, jobs, json).await
}

async fn upload_fs(
    remote: Fs,
    locals: &[PathBuf],
    rpath: &str,
    recursive: bool,
    json: bool,
) -> anyhow::Result<()> {
    let rpath = remote_path(rpath);
    let is_dir = rpath.ends_with('/')
        || remote
            .stat(rpath)
            .await?
            .is_some_and(|e| e.kind == Kind::Dir);
    if locals.len() > 1 && !is_dir {
        return Err(usage(m!("must_be_remote_directory", path = rpath)));
    }
    let mut jobs = Vec::new();
    let mut root = None;
    for l in locals {
        let dst = if is_dir {
            let name = l
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| safe_name(n))
                .ok_or_else(|| usage(m!("cannot_upload", path = l.display())))?;
            join(rpath, name)
        } else {
            rpath.to_string()
        };
        let (r, src) = local_rel(l)?;
        same_root(&mut root, r)?;
        jobs.push(job(Direction::Upload, src, dst, recursive));
    }
    let Some(root) = root else { return Ok(()) };
    let fs: Fs = Arc::new(LocalFs::new(root));
    run_jobs(fs, remote, jobs, json).await
}

/// SCP: sin cola ni progreso por fichero; informa del total.
async fn scp_up(
    conn: &Connection,
    locals: &[PathBuf],
    rpath: &str,
    recursive: bool,
    json: bool,
) -> anyhow::Result<()> {
    let mut total = 0;
    for l in locals {
        total += scp::upload(conn, l, remote_path(rpath), recursive).await?;
    }
    scp_done(total, json);
    Ok(())
}

async fn scp_down(
    conn: &Connection,
    rpaths: &[&str],
    local: Option<&Path>,
    recursive: bool,
    json: bool,
) -> anyhow::Result<()> {
    let dir = match local {
        None => PathBuf::from("."),
        Some(l) if l.is_dir() => l.to_path_buf(),
        Some(_) => return Err(usage(m!("scp_dest_must_be_dir"))),
    };
    let mut total = 0;
    for r in rpaths {
        total += scp::download(conn, remote_path(r), &dir, recursive).await?;
    }
    scp_done(total, json);
    Ok(())
}

fn scp_done(bytes: u64, json: bool) {
    if json {
        println!(
            "{}",
            json!({"event":"done","ok":1,"failed":0,"bytes":bytes})
        );
    } else if std::io::stderr().is_terminal() {
        eprintln!("{}", m!("bytes_transferred", bytes = bytes));
    }
}

async fn finish(conn: Connection, res: anyhow::Result<()>) -> anyhow::Result<i32> {
    let _ = conn.disconnect().await;
    res.map(|()| 0)
}

pub async fn get(args: GetArgs) -> anyhow::Result<i32> {
    if is_url(&args.remote) {
        let (fs, rpath) = url_fs(&args.remote, false)?;
        download_fs(
            fs,
            &[rpath.as_str()],
            args.local.as_deref(),
            args.recursive,
            args.json,
        )
        .await?;
        return Ok(0);
    }
    let (target, rpath) = need_remote(&args.remote)?;
    let conn = connect_target(target, args.conn).await?;
    let res = async {
        let fs = open_sftp(&conn).await?;
        download_fs(
            fs,
            &[rpath],
            args.local.as_deref(),
            args.recursive,
            args.json,
        )
        .await
    }
    .await;
    finish(conn, res).await
}

pub async fn put(args: PutArgs) -> anyhow::Result<i32> {
    let Some((remote, locals)) = args.paths.split_last() else {
        return Err(usage(m!("missing_args")));
    };
    if is_url(remote) {
        let (fs, rpath) = url_fs(remote, true)?;
        let locals: Vec<PathBuf> = locals.iter().map(PathBuf::from).collect();
        upload_fs(fs, &locals, &rpath, args.recursive, args.json).await?;
        return Ok(0);
    }
    let (target, rpath) = need_remote(remote)?;
    let locals: Vec<PathBuf> = locals.iter().map(PathBuf::from).collect();
    let conn = connect_target(target, args.conn).await?;
    let res = async {
        let fs = open_sftp(&conn).await?;
        upload_fs(fs, &locals, rpath, args.recursive, args.json).await
    }
    .await;
    finish(conn, res).await
}

pub async fn cp(args: CpArgs) -> anyhow::Result<i32> {
    let Some((dst, srcs)) = args.paths.split_last() else {
        return Err(usage(m!("missing_args")));
    };
    let (rec, json, scp) = (args.recursive, args.json, args.scp);
    if scp && (is_url(dst) || srcs.iter().any(|s| is_url(s))) {
        return Err(usage("--scp no se usa con URLs"));
    }
    if is_url(dst) {
        if srcs.iter().any(|s| split_remote(s).is_some()) {
            return Err(usage(m!("only_one_remote_side")));
        }
        let (fs, rpath) = url_fs(dst, true)?;
        let locals: Vec<PathBuf> = srcs.iter().map(PathBuf::from).collect();
        upload_fs(fs, &locals, &rpath, rec, json).await?;
        return Ok(0);
    }
    if let [src] = srcs
        && is_url(src)
    {
        let (fs, rpath) = url_fs(src, false)?;
        download_fs(fs, &[rpath.as_str()], Some(Path::new(dst)), rec, json).await?;
        return Ok(0);
    }
    if let Some((target, rpath)) = split_remote(dst) {
        if srcs.iter().any(|s| split_remote(s).is_some()) {
            return Err(usage(m!("only_one_remote_side")));
        }
        let locals: Vec<PathBuf> = srcs.iter().map(PathBuf::from).collect();
        let conn = connect_target(target, args.conn).await?;
        let res = async {
            if scp {
                scp_up(&conn, &locals, rpath, rec, json).await
            } else {
                upload_fs(open_sftp(&conn).await?, &locals, rpath, rec, json).await
            }
        }
        .await;
        return finish(conn, res).await;
    }
    // Varios orígenes remotos: todos en el mismo destino (una sola conexión).
    let parsed = srcs
        .iter()
        .map(|s| need_remote(s))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let target = parsed[0].0;
    if parsed.iter().any(|(t, _)| *t != target) {
        return Err(usage(m!("remote_sources_same_target")));
    }
    let rpaths: Vec<&str> = parsed.iter().map(|(_, p)| *p).collect();
    let local = Some(PathBuf::from(dst));
    let conn = connect_target(target, args.conn).await?;
    let res = async {
        if scp {
            scp_down(&conn, &rpaths, local.as_deref(), rec, json).await
        } else {
            download_fs(
                open_sftp(&conn).await?,
                &rpaths,
                local.as_deref(),
                rec,
                json,
            )
            .await
        }
    }
    .await;
    finish(conn, res).await
}

// ------------------------------------------------------------------ ls

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::File => "file",
        Kind::Dir => "dir",
        Kind::Symlink => "symlink",
        Kind::Other => "other",
    }
}

fn print_entries(mut entries: Vec<Entry>, json: bool) {
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if json {
        let list: Vec<_> = entries
            .iter()
            .map(|e| {
                json!({"name":e.name,"path":e.path,"kind":kind_name(e.kind),
                       "size":e.size,"mtime":e.mtime,"mode":e.mode})
            })
            .collect();
        println!("{}", json!(list));
        return;
    }
    for e in entries {
        let k = match e.kind {
            Kind::Dir => 'd',
            Kind::Symlink => 'l',
            Kind::File => '-',
            Kind::Other => '?',
        };
        let mode = e.mode.map_or("----".to_string(), |m| format!("{m:04o}"));
        println!("{k} {mode} {:>12} {}", e.size, sanitize_remote(&e.name));
    }
}

pub async fn ls(args: LsArgs) -> anyhow::Result<i32> {
    if is_url(&args.remote) {
        let (fs, rpath) = url_fs(&args.remote, false)?;
        print_entries(fs.list(remote_path(&rpath)).await?, args.json);
        return Ok(0);
    }
    let (target, rpath) = need_remote(&args.remote)?;
    let conn = connect_target(target, args.conn).await?;
    let res = async {
        let fs = open_sftp(&conn).await?;
        print_entries(fs.list(remote_path(rpath)).await?, args.json);
        Ok(())
    }
    .await;
    finish(conn, res).await
}

// ------------------------------------------------------------------ sync

fn action_parts(a: &Action) -> (&'static str, &str) {
    match a {
        Action::Upload { path } => ("upload", path),
        Action::Download { path } => ("download", path),
        Action::MkdirRemote { path } => ("mkdir-remote", path),
        Action::MkdirLocal { path } => ("mkdir-local", path),
        Action::DeleteRemote { path } => ("delete-remote", path),
        Action::DeleteLocal { path } => ("delete-local", path),
        Action::Conflict { path } => ("conflict", path),
        Action::Skip { path } => ("skip", path),
    }
}

/// `mkdir -p`: crea cada componente que falte.
async fn mkdir_p(fs: &dyn RemoteFs, path: &str) -> friki_xfer::Result<()> {
    let mut cur = String::new();
    for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        cur = if cur.is_empty() && !path.starts_with('/') {
            part.to_string()
        } else {
            format!("{cur}/{part}")
        };
        if fs.stat(&cur).await?.is_none() {
            fs.mkdir(&cur).await?;
        }
    }
    Ok(())
}

/// `false` si es un directorio que se queda porque aún tiene algo dentro (p. ej. excluidos).
async fn remove(fs: &dyn RemoteFs, path: &str) -> friki_xfer::Result<bool> {
    match fs.stat(path).await? {
        None => {}
        Some(e) if e.kind == Kind::Dir => {
            if let Err(e) = fs.remove_dir(path).await {
                return match fs.list(path).await {
                    Ok(l) if !l.is_empty() => Ok(false),
                    _ => Err(e),
                };
            }
        }
        Some(_) => fs.remove_file(path).await?,
    }
    Ok(true)
}

const MAX_DELETES_SIN_CONFIRMAR: usize = 20;

#[derive(Debug, PartialEq)]
enum Gate {
    Go,
    Ask,
    Refuse,
}

/// Más de 20 borrados exigen `--yes` o confirmación en terminal.
fn delete_gate(n: usize, yes: bool, tty: bool) -> Gate {
    match (n > MAX_DELETES_SIN_CONFIRMAR && !yes, tty) {
        (false, _) => Gate::Go,
        (true, true) => Gate::Ask,
        (true, false) => Gate::Refuse,
    }
}

async fn sync_run(args: SyncArgs, remote: Fs, rroot: &str) -> anyhow::Result<()> {
    let mode = if args.both {
        SyncMode::Both
    } else if args.down {
        SyncMode::Download
    } else {
        SyncMode::Upload
    };
    let dir = absolute(&args.local)?;
    if !dir.is_dir() {
        if mode == SyncMode::Upload {
            return Err(friki_xfer::Error::NotFound(dir.display().to_string()).into());
        }
        // Solo `Download` crea la raíz: en `Both` una raíz ausente (disco desmontado) no debe
        // reaparecer vacía y disparar borrados; `plan` lo rechaza si hay caché.
        if mode == SyncMode::Download && !args.dry_run {
            std::fs::create_dir_all(&dir)?;
        }
    }
    // Raíz de origen remota inexistente: error claro antes de planificar (y de borrar nada).
    if mode == SyncMode::Download && remote.stat(rroot).await?.is_none() {
        return Err(friki_xfer::Error::NotFound(m!("remote_source", path = rroot)).into());
    }
    let local: Fs = Arc::new(LocalFs::new(dir));
    let opts = SyncOptions {
        mode,
        delete: args.delete,
        filters: Filters {
            include: args.include,
            exclude: args.exclude,
        },
        mtime_tolerance: 1,
        ..Default::default()
    };
    // Solo `--both` usa caché: sin ella no distingue «borrado» de «nuevo en el otro lado».
    let cache = if mode == SyncMode::Both {
        let path = friki_core::paths::config_dir().join("sync-cache.db");
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Some(DirCache::open(&path)?)
    } else {
        None
    };
    let actions = plan(&*local, "", &*remote, rroot, &opts, cache.as_ref()).await?;
    if args.dry_run {
        for a in &actions {
            let (name, path) = action_parts(a);
            if args.json {
                println!("{}", json!({"action":name,"path":path}));
            } else {
                println!("{name}\t{}", sanitize_remote(path));
            }
        }
        return Ok(());
    }
    let n_del = actions
        .iter()
        .filter(|a| matches!(a, Action::DeleteRemote { .. } | Action::DeleteLocal { .. }))
        .count();
    match delete_gate(n_del, args.yes, std::io::stdin().is_terminal()) {
        Gate::Go => {}
        Gate::Refuse => {
            return Err(usage(m!("plan_deletes_confirm_yes", count = n_del)));
        }
        Gate::Ask => {
            let q = m!("plan_deletes_ask", count = n_del);
            let ok = crate::ask(&q, true).await;
            if !ok.is_some_and(|r| matches!(r.trim(), "s" | "S" | "y" | "Y")) {
                return Err(usage(m!("cancelled_by_user")));
            }
        }
    }
    if mode != SyncMode::Download {
        mkdir_p(&*remote, rroot).await?;
    }
    let (mut jobs, mut deletes, mut conflicts) = (Vec::new(), Vec::new(), Vec::new());
    for a in &actions {
        match a {
            Action::MkdirRemote { path } => remote.mkdir(&join(rroot, path)).await?,
            Action::MkdirLocal { path } => local.mkdir(path).await?,
            Action::Upload { path } => {
                jobs.push(job(
                    Direction::Upload,
                    path.clone(),
                    join(rroot, path),
                    false,
                ));
            }
            Action::Download { path } => {
                jobs.push(job(
                    Direction::Download,
                    join(rroot, path),
                    path.clone(),
                    false,
                ));
            }
            Action::DeleteRemote { .. } | Action::DeleteLocal { .. } => deletes.push(a),
            Action::Conflict { path } => conflicts.push(path.clone()),
            Action::Skip { path } => {
                eprintln!("{}", m!("sync_skipped", path = sanitize_remote(path)))
            }
        }
    }
    let mut res = run_jobs(local.clone(), remote.clone(), jobs, args.json).await;
    // Con alguna copia fallida no se borra nada.
    if res.is_ok() {
        res = delete_all(&*local, &*remote, rroot, &deletes, args.json).await;
    }
    // También tras un fallo: `record` solo apunta lo que ha quedado igual en los dos lados.
    if let Some(c) = cache {
        let saved = record(&*local, "", &*remote, rroot, &opts, &c, &conflicts).await;
        res = res.and(saved.map_err(Into::into));
    }
    res?;
    if !conflicts.is_empty() {
        return Err(CodedError(
            EXIT_OTHER,
            m!("unresolved_conflicts", list = conflicts.join(", ")),
        )
        .into());
    }
    Ok(())
}

async fn delete_all(
    local: &dyn RemoteFs,
    remote: &dyn RemoteFs,
    rroot: &str,
    deletes: &[&Action],
    json: bool,
) -> anyhow::Result<()> {
    for &a in deletes {
        let removed = match a {
            Action::DeleteRemote { path } => remove(remote, &join(rroot, path)).await?,
            Action::DeleteLocal { path } => remove(local, path).await?,
            _ => continue,
        };
        let (name, path) = action_parts(a);
        if !removed {
            eprintln!("{}", m!("dir_kept", path = sanitize_remote(path)));
        } else if json {
            println!("{}", json!({"event":"deleted","action":name,"path":path}));
        } else {
            eprintln!("{name} {}", sanitize_remote(path));
        }
    }
    Ok(())
}

pub async fn sync(args: SyncArgs) -> anyhow::Result<i32> {
    let spec = args.remote.clone();
    let (target, rpath) = need_remote(&spec)?;
    let conn = connect_target(target, args.conn.clone()).await?;
    let res = async {
        let fs = open_sftp(&conn).await?;
        sync_run(args, fs, remote_path(rpath)).await
    }
    .await;
    finish(conn, res).await
}

// ------------------------------------------------------------------ ftp

/// FTP sin TLS: aviso siempre; un usuario no anónimo exige `--insecure-plaintext`.
fn check_plaintext(c: &FtpConn) -> anyhow::Result<()> {
    if c.tls {
        return Ok(());
    }
    crate::warn(&m!("ftp_unencrypted_warning"));
    if c.user != "anonymous" && !c.insecure_plaintext {
        return Err(usage(m!("ftp_plaintext_credentials")));
    }
    Ok(())
}

async fn ftp_open(c: &FtpConn) -> anyhow::Result<Fs> {
    check_plaintext(c)?;
    let (host, port) =
        split_host_port(&c.host).ok_or_else(|| usage(m!("invalid_target", target = c.host)))?;
    let password = match std::env::var("FRIKI_FTP_PASSWORD") {
        Ok(p) => Zeroizing::new(p),
        Err(_) if c.user == "anonymous" => Zeroizing::new("anonymous@".to_string()),
        Err(_) if std::io::stdin().is_terminal() => {
            crate::ask(&format!("{}@{} password: ", c.user, c.host), false)
                .await
                .ok_or_else(|| usage(m!("ftp_password_missing")))?
        }
        Err(_) => {
            return Err(usage(m!("ftp_set_password_env")));
        }
    };
    let opts = FtpOptions {
        host,
        port: port.unwrap_or(21),
        user: c.user.clone(),
        security: if c.tls {
            FtpSecurity::Tls
        } else {
            FtpSecurity::Plain
        },
        passive: true,
        encoding: "utf-8".into(),
        tls_revocation: c.revocation.config(),
        trusted_cert: None,
    };
    Ok(Arc::from(ftp::open(&opts, &password).await?))
}

pub async fn ftp(action: FtpAction) -> anyhow::Result<i32> {
    match action {
        FtpAction::Ls { ftp, path, json } => {
            let fs = ftp_open(&ftp).await?;
            print_entries(fs.list(path.as_deref().unwrap_or(".")).await?, json);
        }
        FtpAction::Get {
            ftp,
            remote,
            local,
            recursive,
            json,
        } => {
            let fs = ftp_open(&ftp).await?;
            download_fs(fs, &[&remote], local.as_deref(), recursive, json).await?;
        }
        FtpAction::Put {
            ftp,
            local,
            remote,
            recursive,
            json,
        } => {
            let fs = ftp_open(&ftp).await?;
            let rpath = remote.as_deref().unwrap_or(".");
            upload_fs(fs, &[local], rpath, recursive, json).await?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_no_es_host() {
        assert!(is_url("https://h/x") && is_url("s3://b/p") && !is_url("host:/x"));
        assert!(url_fs("https://h/x", true).is_err());
    }

    #[cfg(feature = "http")]
    #[test]
    fn url_http_separa_origen_y_ruta() {
        let (_, p) = url_fs("http://127.0.0.1:1/a/b?q=1", false).unwrap();
        assert_eq!(p, "/a/b?q=1");
        let (_, p) = url_fs("https://h", false).unwrap();
        assert_eq!(p, "/");
    }

    #[test]
    fn split_remote_casos() {
        assert_eq!(split_remote("host:/tmp/x"), Some(("host", "/tmp/x")));
        assert_eq!(split_remote("ana@host:"), Some(("ana@host", "")));
        assert_eq!(split_remote("ana@[::1]:ruta"), Some(("ana@[::1]", "ruta")));
        assert_eq!(split_remote("[::1]:r:s"), Some(("[::1]", "r:s")));
        assert_eq!(split_remote("./a:b"), None);
        assert_eq!(split_remote("/tmp/a:b"), None);
        assert_eq!(split_remote("fichero"), None);
        assert_eq!(split_remote(":x"), None);
        assert_eq!(split_remote("C:\\a"), None);
        assert_eq!(split_remote("c:/a"), None);
        assert_eq!(split_remote("C:"), None);
        assert_eq!(split_remote("u@c:ruta"), Some(("u@c", "ruta")));
        assert_eq!(split_remote("c:ruta"), Some(("c", "ruta")));
    }

    #[cfg(windows)]
    #[test]
    fn rutas_locales_se_normalizan() {
        let abs = absolute(Path::new(r"C:\a\b\..\c")).expect("absoluta");
        assert_eq!(abs, PathBuf::from(r"C:\a\c"));
        // La raíz es la unidad de la propia ruta, no la del directorio actual.
        let (root, rel) = local_rel(&abs).expect("relativa");
        assert_eq!((root, rel.as_str()), (PathBuf::from(r"C:\"), "a/c"));
    }

    #[cfg(unix)]
    #[test]
    fn rutas_locales_se_normalizan() {
        let abs = absolute(Path::new("/a/b/../c/./d")).expect("absoluta");
        assert_eq!(abs, PathBuf::from("/a/c/d"));
        let (root, rel) = local_rel(Path::new("/a/b/../c")).expect("relativa");
        assert_eq!((root, rel.as_str()), (PathBuf::from("/"), "a/c"));
    }

    #[test]
    fn ftp_en_claro_exige_flag() {
        let mut c = FtpConn {
            host: "h".into(),
            user: "ana".into(),
            tls: false,
            insecure_plaintext: false,
            revocation: Default::default(),
        };
        assert!(check_plaintext(&c).is_err());
        c.insecure_plaintext = true;
        assert!(check_plaintext(&c).is_ok());
        c.insecure_plaintext = false;
        c.tls = true;
        assert!(check_plaintext(&c).is_ok());
        c.tls = false;
        c.user = "anonymous".into();
        assert!(check_plaintext(&c).is_ok());
    }

    #[tokio::test]
    async fn un_directorio_con_contenido_se_conserva() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("dir")).unwrap();
        std::fs::write(d.path().join("dir/x.log"), b"x").unwrap();
        let fs = LocalFs::new(d.path());
        assert!(!remove(&fs, "dir").await.unwrap());
        assert!(remove(&fs, "dir/x.log").await.unwrap());
        assert!(remove(&fs, "dir").await.unwrap());
        assert!(!d.path().join("dir").exists());
    }

    #[test]
    fn delete_gate_casos() {
        assert_eq!(delete_gate(20, false, false), Gate::Go);
        assert_eq!(delete_gate(21, true, false), Gate::Go);
        assert_eq!(delete_gate(21, false, true), Gate::Ask);
        assert_eq!(delete_gate(21, false, false), Gate::Refuse);
    }

    #[test]
    fn nombre_base() {
        assert_eq!(base_name("/x/y/").ok(), Some("y"));
        assert!(base_name(".").is_err());
        assert!(base_name("/").is_err());
    }

    #[test]
    fn xfer_errores_dan_codigos() {
        assert_eq!(failure_code(ErrorKind::Network), crate::EXIT_NETWORK);
        assert_eq!(failure_code(ErrorKind::PermissionDenied), EXIT_OTHER);
        assert_eq!(failure_code(ErrorKind::NotFound), EXIT_OTHER);
    }

    #[tokio::test]
    async fn get_rechaza_destinos_duplicados_antes_de_encolar() {
        let d = tempfile::tempdir().unwrap();
        let remote: Fs = Arc::new(LocalFs::new(d.path()));
        // Mismo nombre base desde dos carpetas: ambos caerían en `d/app.log`.
        let e = download_fs(
            remote,
            &["a/app.log", "b/app.log"],
            Some(d.path()),
            false,
            false,
        )
        .await
        .unwrap_err();
        assert!(e.downcast_ref::<UsageError>().is_some());
    }
}
