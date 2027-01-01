//! Servidor FTP mínimo: una descarga que el servidor aborta (426) debe ser un error, y el
//! modo pasivo no debe conectar a la IP que dicte la respuesta PASV. En FTPS, un canal de datos
//! cortado no se da por bueno aunque llegue el 226.

use std::sync::Arc;

use friki_core::config::FtpSecurity;
use friki_xfer::ftp::{FtpOptions, open};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::PrivatePkcs8KeyDer;

async fn serve(ctl: tokio::net::TcpStream, final_reply: &'static str) {
    let (rd, mut wr) = ctl.into_split();
    let mut rd = BufReader::new(rd);
    let _ = wr.write_all(b"220 hola\r\n").await;
    let mut data: Option<TcpListener> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if rd.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        let cmd = line.trim().to_ascii_uppercase();
        let reply: String = if cmd.starts_with("USER") {
            "331 pass\r\n".into()
        } else if cmd.starts_with("PASS") {
            "230 ok\r\n".into()
        } else if cmd.starts_with("TYPE") {
            "200 ok\r\n".into()
        } else if cmd.starts_with("REST") {
            "350 ok\r\n".into()
        } else if cmd.starts_with("PASV") {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let p = l.local_addr().unwrap().port();
            data = Some(l);
            // IP no enrutable: solo con el apaño NAT se conecta a 127.0.0.1.
            format!("227 pasivo (192,0,2,1,{},{})\r\n", p >> 8, p & 255)
        } else if cmd.starts_with("RETR") {
            let Some(l) = data.take() else { return };
            let _ = wr.write_all(b"150 enviando\r\n").await;
            if let Ok((mut d, _)) = l.accept().await {
                let _ = d.write_all(b"parcial").await;
            }
            final_reply.into()
        } else {
            "502 no\r\n".into()
        };
        let _ = wr.write_all(reply.as_bytes()).await;
    }
}

async fn download(final_reply: &'static str) -> std::io::Result<Vec<u8>> {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((c, _)) = l.accept().await {
            tokio::spawn(serve(c, final_reply));
        }
    });
    let fs = open(
        &FtpOptions {
            host: "127.0.0.1".into(),
            port,
            user: "u".into(),
            security: FtpSecurity::Plain,
            passive: true,
            encoding: "utf-8".into(),
            tls_revocation: Default::default(),
            trusted_cert: None,
        },
        "p",
    )
    .await
    .unwrap();
    let mut r = fs.open_read("/f", 0).await.unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).await?;
    Ok(out)
}

#[tokio::test]
async fn download_aborted_by_server_is_an_error() {
    assert!(download("426 abortada\r\n").await.is_err());
}

#[tokio::test]
async fn completed_download_is_ok() {
    assert_eq!(download("226 hecho\r\n").await.unwrap(), b"parcial");
}

/// FTPS implícito que manda "parcial" y cierra el canal de datos sin `close_notify`, como un
/// corte en la red, pero contesta 226.
async fn serve_tls(tcp: tokio::net::TcpStream, tls: TlsAcceptor, size_reply: &'static str) {
    let Ok(ctl) = tls.accept(tcp).await else {
        return;
    };
    let mut ctl = BufReader::new(ctl);
    let _ = ctl.write_all(b"220 hola\r\n").await;
    let mut data: Option<TcpListener> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if ctl.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        let reply: String = match line.split_whitespace().next().unwrap_or("") {
            "USER" => "331 pass\r\n".into(),
            "PASS" => "230 ok\r\n".into(),
            "TYPE" | "PBSZ" | "PROT" => "200 ok\r\n".into(),
            "SIZE" => size_reply.into(),
            "PASV" => {
                let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let p = l.local_addr().unwrap().port();
                data = Some(l);
                format!("227 pasivo (127,0,0,1,{},{})\r\n", p >> 8, p & 255)
            }
            "RETR" => {
                let Some(l) = data.take() else { return };
                let _ = ctl.write_all(b"150 enviando\r\n").await;
                let (d, _) = l.accept().await.unwrap();
                let mut d = tls.accept(d).await.unwrap();
                d.write_all(b"parcial").await.unwrap();
                d.flush().await.unwrap();
                // Solo el TCP: sin `close_notify`.
                d.get_mut().0.shutdown().await.unwrap();
                let mut sink = Vec::new();
                let _ = d.get_mut().0.read_to_end(&mut sink).await;
                "226 hecho\r\n".into()
            }
            _ => "502 no\r\n".into(),
        };
        let _ = ctl.write_all(reply.as_bytes()).await;
    }
}

async fn download_tls(size_reply: &'static str) -> std::io::Result<Vec<u8>> {
    let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
    let cert = ck.cert.der().clone();
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.clone()],
        PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()).into(),
    )
    .unwrap();
    let tls = TlsAcceptor::from(Arc::new(config));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((c, _)) = l.accept().await {
            tokio::spawn(serve_tls(c, tls.clone(), size_reply));
        }
    });
    let fs = open(
        &FtpOptions {
            host: "127.0.0.1".into(),
            port,
            user: "u".into(),
            security: FtpSecurity::Implicit,
            passive: true,
            encoding: "utf-8".into(),
            tls_revocation: Default::default(),
            trusted_cert: Some(cert.to_vec()),
        },
        "p",
    )
    .await
    .unwrap();
    let mut r = fs.open_read("/f", 0).await.unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).await?;
    Ok(out)
}

#[tokio::test]
async fn tls_cut_download_is_an_error() {
    let e = download_tls("213 100\r\n").await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof, "{e}");
}

#[tokio::test]
async fn tls_without_close_notify_but_complete_is_ok() {
    assert_eq!(download_tls("213 7\r\n").await.unwrap(), b"parcial");
    assert_eq!(download_tls("502 no\r\n").await.unwrap(), b"parcial");
}
