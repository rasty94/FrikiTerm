//! SFTP sobre `friki_ssh::Connection::open_subsystem("sftp")` (cliente `russh-sftp`).

use std::io::SeekFrom;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{Config, SftpSession};
use russh_sftp::protocol::{FileAttributes, FileType, OpenFlags, StatusCode};
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWrite};

use crate::{Entry, Error, Kind, Reader, RemoteFs, Result, Writer, join, safe_name};

/// Abre SFTP sobre una conexión SSH; la etiqueta es `sftp://user@host` (con `:puerto` si no es 22).
pub async fn open(conn: &friki_ssh::Connection) -> Result<Box<dyn RemoteFs>> {
    let stream = conn.open_subsystem("sftp").await?;
    let (user, host, port) = conn.target();
    let port = if port == 22 {
        String::new()
    } else {
        format!(":{port}")
    };
    open_stream(stream, &format!("sftp://{user}@{host}{port}")).await
}

/// SFTP sobre cualquier flujo bidireccional ya conectado al servidor SFTP.
pub async fn open_stream<S>(stream: S, label: &str) -> Result<Box<dyn RemoteFs>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    // 2 MB en vuelo por fichero en los dos sentidos, como la ventana SSH: más solo haría cola.
    let cfg = Config {
        max_concurrent_reads: 8,
        max_concurrent_writes: 64,
        // En una línea lenta, lo que ya está en vuelo tarda bastante más de 10 s en llegar.
        request_timeout_secs: 60,
        ..Config::default()
    };
    let session = SftpSession::new_with_config(stream, cfg)
        .await
        .map_err(map_err)?;
    Ok(Box::new(Sftp {
        session,
        label: label.to_string(),
    }))
}

struct Sftp {
    session: SftpSession,
    label: String,
}

pub(crate) fn map_err(e: SftpError) -> Error {
    use std::io::{Error as IoError, ErrorKind as K};
    match e {
        SftpError::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => Error::NotFound(s.error_message),
            StatusCode::PermissionDenied => Error::PermissionDenied(s.error_message),
            StatusCode::NoConnection | StatusCode::ConnectionLost => Error::Io(IoError::new(
                K::ConnectionAborted,
                s.status_code.to_string(),
            )),
            _ => Error::Protocol(format!("{}: {}", s.status_code, s.error_message)),
        },
        SftpError::IO(m) => Error::Io(IoError::new(K::BrokenPipe, m)),
        SftpError::Timeout => Error::Io(K::TimedOut.into()),
        e => Error::Protocol(e.to_string()),
    }
}

fn entry(name: String, path: String, a: &FileAttributes) -> Entry {
    Entry {
        name,
        path,
        kind: match a.file_type() {
            FileType::File => Kind::File,
            FileType::Dir => Kind::Dir,
            FileType::Symlink => Kind::Symlink,
            FileType::Other => Kind::Other,
        },
        size: a.size.unwrap_or(0),
        mtime: a.mtime.map(i64::from),
        mode: a.permissions.map(|m| m & 0o7777),
    }
}

fn found(path: &str, r: std::result::Result<FileAttributes, SftpError>) -> Result<Option<Entry>> {
    match r {
        Ok(a) => {
            let name = path.rsplit('/').next().unwrap_or(path).to_string();
            Ok(Some(entry(name, path.to_string(), &a)))
        }
        Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
        Err(e) => Err(map_err(e)),
    }
}

#[async_trait::async_trait]
impl RemoteFs for Sftp {
    async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let dir = self.session.read_dir(path).await.map_err(map_err)?;
        // Un servidor hostil podría devolver nombres con `/` o `..`: se descartan.
        Ok(dir
            .filter_map(|e| {
                let name = e.file_name();
                safe_name(&name).then(|| entry(name.clone(), join(path, &name), &e.metadata()))
            })
            .collect())
    }

    async fn stat(&self, path: &str) -> Result<Option<Entry>> {
        found(path, self.session.symlink_metadata(path).await)
    }

    async fn target(&self, path: &str) -> Result<Option<Entry>> {
        found(path, self.session.metadata(path).await)
    }

    async fn home(&self) -> Result<String> {
        self.session.canonicalize(".").await.map_err(map_err)
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        self.session.create_dir(path).await.map_err(map_err)
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        self.session.remove_file(path).await.map_err(map_err)
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        self.session.remove_dir(path).await.map_err(map_err)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.session.rename(from, to).await.map_err(map_err)
    }

    async fn replace(&self, from: &str, to: &str) -> Result<()> {
        // `posix-rename@openssh.com` sustituye de forma atómica.
        if self.session.posix_rename(from, to).await.map_err(map_err)? {
            return Ok(());
        }
        crate::replace_by_move(self, from, to).await
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<Reader> {
        let mut f = self.session.open(path).await.map_err(map_err)?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset)).await?;
        }
        Ok(Box::new(f))
    }

    async fn open_write(&self, path: &str, offset: u64) -> Result<Writer> {
        if offset == 0 {
            let f = self.session.create(path).await.map_err(map_err)?;
            return Ok(Box::new(f));
        }
        let mut f = self
            .session
            .open_with_flags(path, OpenFlags::WRITE | OpenFlags::CREATE)
            .await
            .map_err(map_err)?;
        f.seek(SeekFrom::Start(offset)).await?;
        Ok(Box::new(f))
    }

    async fn set_mtime(&self, path: &str, mtime: i64) -> Result<()> {
        // SFTP v3 fija atime y mtime juntos, en 32 bits: fuera de 1970-2106 el fichero se copia
        // igual, con la fecha de la subida.
        let Ok(t) = u32::try_from(mtime) else {
            return Ok(());
        };
        let attrs = FileAttributes {
            atime: Some(t),
            mtime: Some(t),
            ..FileAttributes::empty()
        };
        self.session
            .set_metadata(path, attrs)
            .await
            .map_err(map_err)
    }

    async fn set_mode(&self, path: &str, mode: u32) -> Result<()> {
        let attrs = FileAttributes {
            permissions: Some(mode),
            ..FileAttributes::empty()
        };
        self.session
            .set_metadata(path, attrs)
            .await
            .map_err(map_err)
    }

    fn parallel_files(&self) -> usize {
        16
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_errors_are_io() {
        assert!(matches!(map_err(SftpError::Timeout), Error::Io(_)));
        assert!(matches!(map_err(SftpError::IO("x".into())), Error::Io(_)));
        assert!(matches!(
            map_err(SftpError::UnexpectedPacket),
            Error::Protocol(_)
        ));
    }
}
