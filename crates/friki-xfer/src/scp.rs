//! SCP (protocolo `scp -t` / `scp -f`) sobre `Connection::open_exec_stream`.
//! Todo lo que llega del remoto se valida: nombres (`crate::safe_name`), tamaños y modos.

use crate::i18n::{CATALOG, t};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::time::{Duration, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::{Error, Result, local_target, safe_name};

/// Tope de un tamaño anunciado (1 TiB): por encima se trata como mensaje corrupto.
const MAX_FILE_SIZE: u64 = 1 << 40;
/// Longitud máxima de una línea de control.
const MAX_LINE: usize = 4096;
/// Profundidad máxima de directorios anidados.
const MAX_DEPTH: usize = 64;

fn proto(msg: impl Into<String>) -> Error {
    Error::Protocol(msg.into())
}

/// Comillas simples seguras para el shell remoto.
fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// Sube un fichero o, con `recursive`, un directorio.
pub async fn upload(
    conn: &friki_ssh::Connection,
    local: &Path,
    remote: &str,
    recursive: bool,
) -> Result<u64> {
    let flags = if recursive { "-r -p -t" } else { "-p -t" };
    let mut s = conn
        .open_exec_stream(&format!("scp {flags} -- {}", quote(remote)))
        .await?;
    upload_stream(&mut s, local, recursive).await
}

/// Descarga en `local_dir`. Nunca escribe fuera de `local_dir`.
pub async fn download(
    conn: &friki_ssh::Connection,
    remote: &str,
    local_dir: &Path,
    recursive: bool,
) -> Result<u64> {
    let flags = if recursive { "-r -p -f" } else { "-p -f" };
    let mut s = conn
        .open_exec_stream(&format!("scp {flags} -- {}", quote(remote)))
        .await?;
    // Nombre que debe anunciar el servidor: el último componente de la ruta pedida.
    let expected = remote
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if !safe_name(expected) {
        return Err(proto(t!(
            CATALOG,
            "xfer.scp.cannot_download",
            remote = format!("{remote:?}")
        )));
    }
    download_stream_named(&mut s, local_dir, recursive, expected).await
}

// ---------------------------------------------------------------- subida (lado fuente)

async fn read_ack<S: AsyncRead + Unpin>(s: &mut S) -> Result<()> {
    match s.read_u8().await? {
        0 => Ok(()),
        1 | 2 => {
            let msg = read_line(s).await.unwrap_or_default();
            Err(proto(t!(CATALOG, "xfer.scp.remote", msg = msg)))
        }
        b => Err(proto(t!(
            CATALOG,
            "xfer.scp.unexpected_reply",
            b = format!("{b:#x}")
        ))),
    }
}

async fn read_line<S: AsyncRead + Unpin>(s: &mut S) -> Result<String> {
    let mut buf = Vec::new();
    loop {
        let b = s.read_u8().await?;
        if b == b'\n' {
            return Ok(String::from_utf8_lossy(&buf).into_owned());
        }
        if buf.len() >= MAX_LINE {
            return Err(proto(t!(CATALOG, "xfer.scp.line_too_long")));
        }
        buf.push(b);
    }
}

/// Sube sobre un flujo ya abierto hacia `scp -t`.
pub async fn upload_stream<S>(s: &mut S, local: &Path, recursive: bool) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    read_ack(s).await?;
    let n = send_path(s, local, recursive, 0).await?;
    s.shutdown().await?;
    Ok(n)
}

fn send_path<'a, S>(
    s: &'a mut S,
    path: &'a Path,
    recursive: bool,
    depth: usize,
) -> Pin<Box<dyn Future<Output = Result<u64>> + Send + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    Box::pin(async move {
        if depth > MAX_DEPTH {
            return Err(proto(t!(CATALOG, "xfer.scp.too_deep")));
        }
        let meta = tokio::fs::symlink_metadata(path).await?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| safe_name(n) && !n.contains('\n'))
            .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.unsendable", name = path.display())))?
            .to_string();
        let (mtime, mode) = mtime_mode(&meta);
        s.write_all(format!("T{mtime} 0 {mtime} 0\n").as_bytes())
            .await?;
        read_ack(s).await?;
        if meta.is_dir() {
            if !recursive {
                return Err(proto(t!(CATALOG, "xfer.scp.is_dir")));
            }
            s.write_all(format!("D{mode:04o} 0 {name}\n").as_bytes())
                .await?;
            read_ack(s).await?;
            let mut total = 0;
            let mut rd = tokio::fs::read_dir(path).await?;
            while let Some(e) = rd.next_entry().await? {
                // Enlaces y ficheros especiales se omiten (no se siguen enlaces).
                let t = e.file_type().await?;
                if t.is_file() || t.is_dir() {
                    total += send_path(s, &e.path(), recursive, depth + 1).await?;
                }
            }
            s.write_all(b"E\n").await?;
            read_ack(s).await?;
            Ok(total)
        } else if meta.is_file() {
            let size = meta.len();
            s.write_all(format!("C{mode:04o} {size} {name}\n").as_bytes())
                .await?;
            read_ack(s).await?;
            let mut f = tokio::fs::File::open(path).await?;
            let mut left = size;
            let mut buf = vec![0u8; 32 * 1024];
            while left > 0 {
                let want = buf.len().min(usize::try_from(left).unwrap_or(buf.len()));
                let n = f.read(&mut buf[..want]).await?;
                if n == 0 {
                    return Err(proto(t!(CATALOG, "xfer.scp.changed")));
                }
                s.write_all(&buf[..n]).await?;
                left -= n as u64;
            }
            s.write_all(&[0]).await?;
            read_ack(s).await?;
            Ok(size)
        } else {
            Err(proto(t!(
                CATALOG,
                "xfer.scp.not_file_or_dir",
                path = path.display()
            )))
        }
    })
}

fn mtime_mode(m: &std::fs::Metadata) -> (u64, u32) {
    let t = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o777
    };
    #[cfg(not(unix))]
    let mode = if m.is_dir() { 0o755 } else { 0o644 };
    (t, mode)
}

// ---------------------------------------------------------------- descarga (lado sumidero)

/// Parsea `<modo-octal> <tamaño> <nombre>` (lo que sigue a `C`/`D`).
fn parse_header(line: &str) -> Result<(u32, u64, &str)> {
    let mut it = line.splitn(3, ' ');
    let (m, sz, name) = match (it.next(), it.next(), it.next()) {
        (Some(m), Some(s), Some(n)) => (m, s, n),
        _ => {
            return Err(proto(t!(
                CATALOG,
                "xfer.scp.bad_header",
                line = format!("{line:?}")
            )));
        }
    };
    let mode = u32::from_str_radix(m, 8)
        .ok()
        .filter(|v| m.len() <= 5 && *v <= 0o7777)
        .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.bad_mode", m = format!("{m:?}"))))?;
    let size: u64 = sz
        .parse()
        .map_err(|_| proto(t!(CATALOG, "xfer.scp.bad_size", sz = format!("{sz:?}"))))?;
    if !safe_name(name) {
        return Err(proto(t!(
            CATALOG,
            "xfer.scp.name_rejected_q",
            name = format!("{name:?}")
        )));
    }
    Ok((mode, size, name))
}

/// Descarga desde un flujo ya abierto hacia `scp -f` aceptando cualquier nombre de nivel
/// superior que anuncie el servidor. Solo para servidores de confianza: prefiere
/// [`download_stream_named`], que evita que un servidor hostil escriba otros ficheros
/// (CVE-2019-6111).
pub async fn download_stream<S>(s: &mut S, local_dir: &Path, recursive: bool) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    download_impl(s, local_dir, recursive, None).await
}

/// Como [`download_stream`], pero el único `C`/`D` de nivel superior debe llamarse
/// `expected` (nombre base de lo pedido); cualquier otra cosa es un error sin escribir nada.
pub async fn download_stream_named<S>(
    s: &mut S,
    local_dir: &Path,
    recursive: bool,
    expected: &str,
) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    download_impl(s, local_dir, recursive, Some(expected)).await
}

/// Comprueba el nombre de una entrada de nivel superior (una sola, con el nombre esperado).
fn check_top(expected: Option<&str>, depth: usize, seen: &mut bool, name: &str) -> Result<()> {
    let (Some(exp), 1) = (expected, depth) else {
        return Ok(());
    };
    if name != exp || std::mem::replace(seen, true) {
        return Err(proto(t!(
            CATALOG,
            "xfer.scp.wrong_name",
            name = format!("{name:?}"),
            exp = format!("{exp:?}")
        )));
    }
    Ok(())
}

async fn download_impl<S>(
    s: &mut S,
    local_dir: &Path,
    recursive: bool,
    expected: Option<&str>,
) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let mut top_seen = false;
    let mut dirs = vec![local_dir.to_path_buf()];
    let mut total = 0u64;
    let mut mtime: Option<u64> = None;
    s.write_all(&[0]).await?;
    loop {
        let tag = match s.read_u8().await {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        match tag {
            b'T' => {
                let line = read_line(s).await?;
                let t = line.split(' ').next().and_then(|v| v.parse::<u64>().ok());
                mtime = Some(t.ok_or_else(|| {
                    proto(t!(CATALOG, "xfer.scp.bad_t", line = format!("{line:?}")))
                })?);
                s.write_all(&[0]).await?;
            }
            b'C' => {
                let line = read_line(s).await?;
                let (mode, size, name) = parse_header(&line)?;
                if size > MAX_FILE_SIZE {
                    return Err(proto(t!(CATALOG, "xfer.scp.absurd_size", size = size)));
                }
                check_top(expected, dirs.len(), &mut top_seen, name)?;
                // dirs nunca está vacío: siempre contiene `local_dir`.
                let base = dirs
                    .last()
                    .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.empty_stack")))?;
                let dest = local_target(base, name)
                    .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.name_rejected")))?;
                refuse_symlink(&dest).await?;
                s.write_all(&[0]).await?;
                let mut f = {
                    let mut o = tokio::fs::OpenOptions::new();
                    o.write(true).create(true).truncate(true);
                    #[cfg(unix)]
                    o.mode(0o600);
                    o.open(&dest).await?
                };
                let mut left = size;
                let mut buf = vec![0u8; 32 * 1024];
                while left > 0 {
                    let want = buf.len().min(usize::try_from(left).unwrap_or(buf.len()));
                    s.read_exact(&mut buf[..want]).await?;
                    f.write_all(&buf[..want]).await?;
                    left -= want as u64;
                }
                f.flush().await?;
                let std_f = f.into_std().await;
                finish_file(&std_f, mode, mtime.take())?;
                read_ack(s).await?;
                s.write_all(&[0]).await?;
                total += size;
            }
            b'D' => {
                if !recursive {
                    return Err(proto(t!(CATALOG, "xfer.scp.dir_without_recursive")));
                }
                if dirs.len() > MAX_DEPTH {
                    return Err(proto(t!(CATALOG, "xfer.scp.too_deep")));
                }
                let line = read_line(s).await?;
                let (_, _, name) = parse_header(&line)?;
                check_top(expected, dirs.len(), &mut top_seen, name)?;
                let base = dirs
                    .last()
                    .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.empty_stack")))?;
                let dest = local_target(base, name)
                    .ok_or_else(|| proto(t!(CATALOG, "xfer.scp.name_rejected")))?;
                refuse_symlink(&dest).await?;
                match tokio::fs::create_dir(&dest).await {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        if !tokio::fs::metadata(&dest).await?.is_dir() {
                            return Err(proto(t!(CATALOG, "xfer.scp.exists_not_dir", name = name)));
                        }
                    }
                    Err(e) => return Err(e.into()),
                }
                dirs.push(dest);
                mtime = None;
                s.write_all(&[0]).await?;
            }
            b'E' => {
                let _ = read_line(s).await?;
                if dirs.len() <= 1 {
                    return Err(proto(t!(CATALOG, "xfer.scp.e_without_dir")));
                }
                dirs.pop();
                s.write_all(&[0]).await?;
            }
            1 | 2 => {
                let msg = read_line(s).await.unwrap_or_default();
                return Err(proto(t!(CATALOG, "xfer.scp.remote", msg = msg)));
            }
            b => {
                return Err(proto(t!(
                    CATALOG,
                    "xfer.scp.unexpected_msg",
                    b = format!("{b:#x}")
                )));
            }
        }
    }
    if dirs.len() > 1 {
        return Err(proto(t!(CATALOG, "xfer.scp.cut_open_dirs")));
    }
    Ok(total)
}

/// No se escribe a través de un enlace simbólico preexistente.
async fn refuse_symlink(p: &Path) -> Result<()> {
    // ponytail: comprobar-y-crear no es atómico; un atacante local que compita no entra en el modelo.
    match tokio::fs::symlink_metadata(p).await {
        Ok(m) if m.file_type().is_symlink() => {
            Err(proto(t!(CATALOG, "xfer.local.symlink", path = p.display())))
        }
        _ => Ok(()),
    }
}

fn finish_file(f: &std::fs::File, mode: u32, mtime: Option<u64>) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Sin setuid/setgid/sticky ni escritura para grupo/otros.
        f.set_permissions(std::fs::Permissions::from_mode(mode & 0o755))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    // La fecha la manda el servidor: si no cabe, se ignora (sumar sin comprobar entra en pánico).
    if let Some(t) = mtime.and_then(|t| UNIX_EPOCH.checked_add(Duration::from_secs(t))) {
        f.set_modified(t)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    /// Servidor `scp -f` simulado: envía `script` tal cual y acepta cualquier respuesta.
    async fn run_download(script: Vec<u8>, dir: &Path, rec: bool) -> Result<u64> {
        let (mut c, mut srv) = duplex(1 << 16);
        let h = tokio::spawn(async move {
            let _ = srv.write_all(&script).await;
            let _ = srv.shutdown().await;
            // Drena lo que envíe el cliente (acks) hasta cerrar.
            let mut sink = Vec::new();
            let _ = srv.read_to_end(&mut sink).await;
        });
        let r = download_stream(&mut c, dir, rec).await;
        drop(c);
        let _ = h.await;
        r
    }

    fn file_msg(name: &str, data: &[u8]) -> Vec<u8> {
        let mut v = format!("C0644 {} {name}\n", data.len()).into_bytes();
        v.extend_from_slice(data);
        v.push(0);
        v
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote("$(x);`y`"), "'$(x);`y`'");
    }

    #[tokio::test]
    async fn download_file_and_dir() {
        let d = tempfile::tempdir().unwrap();
        let mut sc = b"T1700000000 0 1700000000 0\n".to_vec();
        sc.extend(file_msg("a.txt", b"hola"));
        sc.extend(b"D0755 0 sub\n");
        sc.extend(file_msg("b.txt", b"mundo"));
        sc.extend(b"E\n");
        let n = run_download(sc, d.path(), true).await.unwrap();
        assert_eq!(n, 9);
        assert_eq!(std::fs::read(d.path().join("a.txt")).unwrap(), b"hola");
        assert_eq!(std::fs::read(d.path().join("sub/b.txt")).unwrap(), b"mundo");
        let m = std::fs::metadata(d.path().join("a.txt"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(m, UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    }

    #[tokio::test]
    async fn enormous_time_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        let mut script = format!("T{} 0 0 0\n", u64::MAX).into_bytes();
        script.extend(file_msg("f", b"x"));
        run_download(script, d.path(), false).await.unwrap();
        assert_eq!(std::fs::read(d.path().join("f")).unwrap(), b"x");
    }

    #[tokio::test]
    async fn rejects_malicious_names() {
        for name in ["../x", "a/b", "..", ".", "a\\b"] {
            let d = tempfile::tempdir().unwrap();
            let parent = d.path().join("in");
            std::fs::create_dir(&parent).unwrap();
            let r = run_download(file_msg(name, b"x"), &parent, true).await;
            assert!(matches!(r, Err(Error::Protocol(_))), "{name}: {r:?}");
            assert!(!d.path().join("x").exists());
            assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 0);
            let r = run_download(format!("D0755 0 {name}\n").into_bytes(), &parent, true).await;
            assert!(matches!(r, Err(Error::Protocol(_))), "{name}: {r:?}");
        }
    }

    #[tokio::test]
    async fn rejects_bad_sizes_modes_and_messages() {
        let d = tempfile::tempdir().unwrap();
        for bad in [
            "C0644 99999999999999999999 f\n",
            "C0644 1099511627777 f\n",
            "C0644 -1 f\n",
            "C0644 abc f\n",
            "C0999 1 f\n",
            "C17777 1 f\n",
            "C0644 1\n",
            "X0644 1 f\n",
            "\x01boom\n",
            "E\n",
        ] {
            let r = run_download(bad.as_bytes().to_vec(), d.path(), true).await;
            assert!(matches!(r, Err(Error::Protocol(_))), "{bad:?}: {r:?}");
        }
        // Directorio sin -r, y transferencia truncada.
        let r = run_download(b"D0755 0 d\n".to_vec(), d.path(), false).await;
        assert!(matches!(r, Err(Error::Protocol(_))));
        let r = run_download(b"D0755 0 d\n".to_vec(), d.path(), true).await;
        assert!(
            matches!(r, Err(Error::Protocol(_))),
            "directorio sin cerrar"
        );
        let r = run_download(b"C0644 10 f\nabc".to_vec(), d.path(), true).await;
        assert!(r.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_symlink_destination() {
        let d = tempfile::tempdir().unwrap();
        let outside = d.path().join("outside");
        std::fs::write(&outside, "intacto").unwrap();
        let dir = d.path().join("in");
        std::fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("f")).unwrap();
        let r = run_download(file_msg("f", b"pwn"), &dir, true).await;
        assert!(matches!(r, Err(Error::Protocol(_))));
        assert_eq!(std::fs::read(&outside).unwrap(), b"intacto");
    }

    /// `scp -t` simulado: acks de todo y registra lo recibido.
    async fn run_upload(path: &Path, rec: bool) -> (Result<u64>, Vec<u8>) {
        let (mut c, mut srv) = duplex(1 << 16);
        let h = tokio::spawn(async move {
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            let _ = srv.write_all(&[0]).await;
            loop {
                match srv.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        got.extend_from_slice(&buf[..n]);
                        // Un ack por cada escritura del cliente (cada mensaje es una escritura).
                        for _ in 0..buf[..n].iter().filter(|b| **b == b'\n').count().max(1) {
                            let _ = srv.write_all(&[0]).await;
                        }
                    }
                }
            }
            got
        });
        let r = upload_stream(&mut c, path, rec).await;
        drop(c);
        (r, h.await.unwrap())
    }

    #[tokio::test]
    async fn upload_file_sends_c_message() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.txt");
        std::fs::write(&p, "abc").unwrap();
        let (r, got) = run_upload(&p, false).await;
        assert_eq!(r.unwrap(), 3);
        let s = String::from_utf8_lossy(&got).into_owned();
        assert!(s.contains(" f.txt\nabc\0"), "{s:?}");
        let (r, _) = run_upload(d.path(), false).await;
        assert!(r.is_err(), "directorio sin recursive");
    }

    async fn run_named(script: Vec<u8>, dir: &Path, rec: bool, name: &str) -> Result<u64> {
        let (mut c, mut srv) = duplex(1 << 16);
        let h = tokio::spawn(async move {
            let _ = srv.write_all(&script).await;
            let _ = srv.shutdown().await;
            let mut sink = Vec::new();
            let _ = srv.read_to_end(&mut sink).await;
        });
        let r = download_stream_named(&mut c, dir, rec, name).await;
        drop(c);
        let _ = h.await;
        r
    }

    #[tokio::test]
    async fn hostile_server_cannot_pick_names() {
        let d = tempfile::tempdir().unwrap();
        let d2 = tempfile::tempdir().unwrap();
        // Pedimos `a.txt`; el servidor envía `.bashrc`.
        assert!(
            run_named(file_msg(".bashrc", b"x"), d.path(), false, "a.txt")
                .await
                .is_err()
        );
        // Dos ficheros de nivel superior, aunque uno sea el esperado.
        let mut two = file_msg("a.txt", b"1");
        two.extend(file_msg("b.txt", b"2"));
        assert!(run_named(two, d2.path(), false, "a.txt").await.is_err());
        // Con -r el directorio de nivel superior tampoco puede ser otro.
        let mut dir = b"D0755 0 .ssh\n".to_vec();
        dir.extend(file_msg("authorized_keys", b"k"));
        dir.extend(b"E\n");
        assert!(run_named(dir, d.path(), true, "sub").await.is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        // Lo legítimo funciona, también anidado.
        assert_eq!(
            run_named(file_msg("a.txt", b"ok"), d.path(), false, "a.txt")
                .await
                .unwrap(),
            2
        );
        let mut dir = b"D0755 0 sub\n".to_vec();
        dir.extend(file_msg("a.txt", b"ok"));
        dir.extend(b"E\n");
        assert_eq!(run_named(dir, d.path(), true, "sub").await.unwrap(), 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn downloaded_mode_is_bounded() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let msg = b"C4777 1 x\nZ\0".to_vec();
        run_named(msg, d.path(), false, "x").await.unwrap();
        let m = std::fs::metadata(d.path().join("x"))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(m, 0o755);
    }
}
