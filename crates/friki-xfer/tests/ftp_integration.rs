//! FTP y FTPS contra vsftpd, ProFTPD y Pure-FTPd de Docker (`eval "$(scripts/test-ftpd.sh up)"`):
//! `cargo test -p friki-xfer --test ftp_integration -- --include-ignored`. Sin `FRIKI_TEST_FTP` la
//! prueba avisa y termina; con `FRIKI_TEST_REQUIRED=1` esa falta es un fallo.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use friki_core::config::FtpSecurity::{self, Implicit, Plain, Tls};
use friki_xfer::ftp::{FtpOptions, open};
use friki_xfer::local::LocalFs;
use friki_xfer::queue::{Direction, Job, Queue, QueueEvent, QueueOptions, Resume};
use friki_xfer::{Error, RemoteFs};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PASSWORD: &str = "friki-prueba";

fn servers_up() -> bool {
    let up = std::env::var("FRIKI_TEST_FTP").is_ok_and(|v| !v.is_empty());
    if !up {
        assert!(
            std::env::var("FRIKI_TEST_REQUIRED").as_deref() != Ok("1"),
            "falta FRIKI_TEST_FTP: eval \"$(scripts/test-ftpd.sh up)\""
        );
        eprintln!("omitida: falta FRIKI_TEST_FTP");
    }
    up
}

fn opts(port: u16, security: FtpSecurity) -> FtpOptions {
    FtpOptions {
        host: "127.0.0.1".into(),
        port,
        user: "friki".into(),
        security,
        passive: true,
        encoding: "utf-8".into(),
        tls_revocation: Default::default(),
        trusted_cert: None,
    }
}

/// Conecta aceptando el certificado autofirmado como lo haría el usuario: por su huella.
async fn connect(port: u16, security: FtpSecurity) -> Arc<dyn RemoteFs> {
    let mut o = opts(port, security);
    if security != Plain {
        let Err(Error::UntrustedCert { der, .. }) = open(&o, PASSWORD).await else {
            panic!("{port}: un certificado autofirmado no puede pasar sin preguntar");
        };
        o.trusted_cert = Some(vec![1, 2, 3]);
        assert!(
            matches!(open(&o, PASSWORD).await, Err(Error::UntrustedCert { .. })),
            "{port}: aceptó un certificado distinto del recordado"
        );
        o.trusted_cert = Some(der);
    }
    assert!(
        matches!(open(&o, "mala").await, Err(Error::PermissionDenied(_))),
        "{port}: contraseña mala"
    );
    open(&o, PASSWORD).await.unwrap().into()
}

async fn copy(fs: &Arc<dyn RemoteFs>, root: &Path, direction: Direction, src: &str, dst: &str) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let q = Queue::new(
        Arc::new(LocalFs::new(root)),
        fs.clone(),
        QueueOptions::default(),
        tx,
    );
    q.push(Job {
        direction,
        src: src.into(),
        dst: dst.into(),
        recursive: true,
        resume: Resume::Auto,
        preserve_mtime: true,
    });
    let r = q.wait().await;
    while let Ok(e) = rx.try_recv() {
        if matches!(e, QueueEvent::Failed { .. }) {
            eprintln!("{e:?}");
        }
    }
    assert_eq!(r, (1, 0), "{direction:?} {src}");
}

fn same(a: &Path, b: &Path) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(a).unwrap() {
        let e = e.unwrap();
        let other = b.join(e.file_name());
        if e.path().is_dir() {
            n += same(&e.path(), &other);
        } else {
            assert_eq!(
                std::fs::read(e.path()).unwrap(),
                std::fs::read(&other).unwrap(),
                "{other:?}"
            );
            n += 1;
        }
    }
    n
}

async fn round_trip(name: &str, port: u16, security: FtpSecurity) {
    let fs = connect(port, security).await;
    let home = fs.home().await.unwrap();
    let dir = format!("{}/{name}", home.trim_end_matches('/'));

    if fs.stat(&dir).await.unwrap().is_some() {
        remove_all(&fs, &dir).await; // Restos de una ejecución fallida.
    }

    let guard = tempfile::tempdir().unwrap();
    let tmp = guard.path();
    let src = tmp.join("origen");
    std::fs::create_dir_all(src.join("sub carpeta/año")).unwrap();
    for i in 0..60 {
        std::fs::write(src.join(format!("f{i}.txt")), format!("fichero {i}")).unwrap();
    }
    std::fs::write(src.join("vacio"), "").unwrap();
    std::fs::write(src.join("sub carpeta/año/niño [1].txt"), "ñ").unwrap();
    let big: Vec<u8> = (0..6_000_000u32).map(|i| (i / 7) as u8).collect();
    std::fs::write(src.join("grande.bin"), &big).unwrap();

    let t = Instant::now();
    copy(&fs, tmp, Direction::Upload, "origen", &dir).await;
    let up = t.elapsed();
    let back = tmp.join("vuelta");
    let t = Instant::now();
    copy(&fs, tmp, Direction::Download, &dir, "vuelta").await;
    eprintln!("{name}: subida {up:?}, bajada {:?}", t.elapsed());
    assert_eq!(same(&src, &back), 63);

    // Metadatos y cambios.
    let big_path = format!("{dir}/grande.bin");
    let st = fs.stat(&big_path).await.unwrap().unwrap();
    assert_eq!((st.size, st.name.as_str()), (6_000_000, "grande.bin"));
    assert!(
        fs.stat(&format!("{dir}/no-existe"))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(fs.list(&dir).await.unwrap().len(), 63);

    // A trozos: leer desde la mitad y continuar una escritura.
    let mut tail = Vec::new();
    let mut r = fs.open_read(&big_path, 5_999_000).await.unwrap();
    r.read_to_end(&mut tail).await.unwrap();
    assert_eq!(tail, big[5_999_000..]);
    let part = format!("{dir}/a-trozos");
    for (from, to) in [(0usize, 1000usize), (1000, 3000)] {
        let mut w = fs.open_write(&part, from as u64).await.unwrap();
        w.write_all(&big[from..to]).await.unwrap();
        w.shutdown().await.unwrap();
    }
    assert_eq!(fs.stat(&part).await.unwrap().unwrap().size, 3000);

    // Una lectura abandonada a medias no estropea lo siguiente.
    let mut r = fs.open_read(&big_path, 0).await.unwrap();
    r.read_exact(&mut [0u8; 1000]).await.unwrap();
    drop(r);
    fs.rename(&part, &format!("{dir}/otro nombre"))
        .await
        .unwrap();

    remove_all(&fs, &dir).await;
    assert!(fs.stat(&dir).await.unwrap().is_none());
}

async fn remove_all(fs: &Arc<dyn RemoteFs>, dir: &str) {
    for e in fs.list(dir).await.unwrap() {
        if e.kind == friki_xfer::Kind::Dir {
            Box::pin(remove_all(fs, &e.path)).await;
        } else {
            fs.remove_file(&e.path).await.unwrap();
        }
    }
    fs.remove_dir(dir).await.unwrap();
}

macro_rules! servers {
    ($($name:ident $port:literal $sec:ident;)*) => {$(
        #[tokio::test]
        #[ignore = "necesita los servidores de scripts/test-ftpd.sh"]
        async fn $name() {
            if servers_up() {
                round_trip(stringify!($name), $port, $sec).await;
            }
        }
    )*};
}

servers! {
    vsftpd_en_claro 22121 Plain;
    vsftpd_que_exige_reanudar_tls 22221 Tls;
    vsftpd_implicito 22321 Implicit;
    proftpd 22421 Tls;
    pure_ftpd 22521 Tls;
}

#[tokio::test]
#[ignore = "necesita los servidores de scripts/test-ftpd.sh"]
async fn anonimo_y_corte_por_inactividad() {
    if !servers_up() {
        return;
    }
    let mut o = opts(22121, Plain);
    o.user = "anonymous".into();
    let fs = open(&o, "").await.unwrap();
    let names = |v: Vec<friki_xfer::Entry>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
    assert_eq!(names(fs.list("/").await.unwrap()), ["publico.txt"]);
    // El servidor corta a los 3 s; pasados 15 la conexión se comprueba y se rehace sola.
    tokio::time::sleep(Duration::from_secs(16)).await;
    assert_eq!(names(fs.list("/").await.unwrap()), ["publico.txt"]);
}

/// Nombres en Latin-1: en el disco del servidor quedan esos bytes, y se leen, se bajan y se borran.
#[tokio::test]
#[ignore = "necesita los servidores de scripts/test-ftpd.sh"]
async fn nombres_en_latin1() {
    if !servers_up() {
        return;
    }
    let mut o = opts(22121, Plain);
    let utf8: Arc<dyn RemoteFs> = open(&o, PASSWORD).await.unwrap().into();
    o.encoding = "iso-8859-1".into();
    let fs: Arc<dyn RemoteFs> = open(&o, PASSWORD).await.unwrap().into();
    let dir = format!("latin1-{}", std::process::id());
    fs.mkdir(&dir).await.unwrap();
    let path = format!("{dir}/año ü.txt");
    let mut w = fs.open_write(&path, 0).await.unwrap();
    w.write_all(b"hola").await.unwrap();
    w.shutdown().await.unwrap();
    drop(w);
    let names = |v: Vec<friki_xfer::Entry>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
    assert_eq!(names(fs.list(&dir).await.unwrap()), ["año ü.txt"]);
    assert_eq!(
        names(utf8.list(&dir).await.unwrap()),
        ["a\u{fffd}o \u{fffd}.txt"]
    );
    let mut out = String::new();
    let mut r = fs.open_read(&path, 0).await.unwrap();
    r.read_to_string(&mut out).await.unwrap();
    assert_eq!(out, "hola");
    // Lo que no cabe en Latin-1 se dice, no se cambia por otra cosa, y la conexión sigue valiendo.
    let e = fs.mkdir(&format!("{dir}/日本")).await.unwrap_err();
    assert!(e.to_string().contains("日本"), "{e}");
    remove_all(&fs, &dir).await;
}

/// Un servidor sin TLS no puede hacer que la contraseña salga en claro.
#[tokio::test]
#[ignore = "necesita los servidores de scripts/test-ftpd.sh"]
async fn sin_tls_no_se_sigue_en_claro() {
    if servers_up() {
        assert!(matches!(
            open(&opts(22121, Tls), PASSWORD).await,
            Err(Error::Protocol(_))
        ));
    }
}
