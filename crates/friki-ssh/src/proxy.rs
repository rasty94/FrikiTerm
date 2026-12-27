//! Proxy de salida (HTTP CONNECT o SOCKS5 sin autenticación) para el primer TCP de la sesión.

use std::net::IpAddr;
use std::time::Duration;

use friki_core::config::{ProxyKind, parse_proxy};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Tope de la respuesta HTTP del proxy (línea de estado y cabeceras).
const MAX_HEADERS: usize = 8 * 1024;

/// Abre el TCP al proxy `spec` y lo deja conectado a `host:port`. `limit` cubre todo el proceso.
pub(crate) async fn connect(
    spec: &str,
    host: &str,
    port: u16,
    limit: Duration,
) -> Result<TcpStream> {
    let (kind, phost, pport) = parse_proxy(spec).map_err(Error::Other)?;
    let fail = |e: String| Error::Network(format!("proxy {phost}:{pport}: {e}"));
    let work = async {
        let mut s = TcpStream::connect((phost.as_str(), pport))
            .await
            .map_err(|e| e.to_string())?;
        let _ = s.set_nodelay(true);
        match kind {
            ProxyKind::Http => http_connect(&mut s, host, port).await,
            ProxyKind::Socks5 => socks5_connect(&mut s, host, port).await,
        }?;
        Ok::<_, String>(s)
    };
    match tokio::time::timeout(limit, work).await {
        Ok(r) => r.map_err(fail),
        Err(_) => Err(fail(t!(
            CATALOG,
            "proxy.timeout",
            secs = limit.as_secs(),
            host = host,
            port = port
        ))),
    }
}

fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// `CONNECT host:port` y comprobación del 2xx. Lee byte a byte para no tragarse el banner SSH
/// que el servidor puede mandar pegado a la respuesta.
async fn http_connect<S>(s: &mut S, host: &str, port: u16) -> std::result::Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(t!(CATALOG, "proxy.bad_target", host = format!("{host:?}")));
    }
    let a = authority(host, port);
    s.write_all(format!("CONNECT {a} HTTP/1.1\r\nHost: {a}\r\n\r\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEADERS {
            return Err(t!(CATALOG, "proxy.headers_too_big", max = MAX_HEADERS));
        }
        if s.read(&mut b).await.map_err(|e| e.to_string())? == 0 {
            return Err(t!(CATALOG, "proxy.closed"));
        }
        head.push(b[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next().unwrap_or_default();
    let mut it = line.split_whitespace();
    let ok = it.next().is_some_and(|v| v.starts_with("HTTP/1."))
        && it
            .next()
            .is_some_and(|c| c.len() == 3 && c.starts_with('2'));
    if ok {
        Ok(())
    } else {
        Err(t!(
            CATALOG,
            "proxy.connect_rejected",
            line = line.chars().take(120).collect::<String>()
        ))
    }
}

/// SOCKS5 (RFC 1928) sin autenticación, orden CONNECT. Un nombre se manda como dominio para
/// que lo resuelva el proxy; una IP literal, como dirección.
async fn socks5_connect<S>(s: &mut S, host: &str, port: u16) -> std::result::Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let io = |e: std::io::Error| e.to_string();
    s.write_all(&[5, 1, 0]).await.map_err(io)?;
    let mut r = [0u8; 2];
    s.read_exact(&mut r).await.map_err(io)?;
    if r[0] != 5 {
        return Err(t!(CATALOG, "proxy.not_socks5"));
    }
    if r[1] != 0 {
        return Err(t!(CATALOG, "proxy.auth_required"));
    }
    let mut req = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => req.extend([1].into_iter().chain(a.octets())),
        Ok(IpAddr::V6(a)) => req.extend([4].into_iter().chain(a.octets())),
        Err(_) => {
            let n = u8::try_from(host.len()).ok().filter(|n| *n > 0);
            let n = n.ok_or_else(|| t!(CATALOG, "proxy.bad_host_len"))?;
            req.extend([3, n]);
            req.extend(host.as_bytes());
        }
    }
    req.extend(port.to_be_bytes());
    s.write_all(&req).await.map_err(io)?;
    let mut h = [0u8; 4];
    s.read_exact(&mut h).await.map_err(io)?;
    if h[0] != 5 {
        return Err(t!(CATALOG, "proxy.not_socks5"));
    }
    if h[1] != 0 {
        let why = match h[1] {
            1 => t!(CATALOG, "proxy.socks_err.general"),
            2 => t!(CATALOG, "proxy.socks_err.not_allowed"),
            3 => t!(CATALOG, "proxy.socks_err.net_unreachable"),
            4 => t!(CATALOG, "proxy.socks_err.host_unreachable"),
            5 => t!(CATALOG, "proxy.socks_err.refused"),
            6 => t!(CATALOG, "proxy.socks_err.ttl"),
            7 => t!(CATALOG, "proxy.socks_err.command"),
            8 => t!(CATALOG, "proxy.socks_err.atyp"),
            _ => t!(CATALOG, "proxy.socks_err.unknown"),
        };
        return Err(t!(CATALOG, "proxy.socks_rejected", why = why, code = h[1]));
    }
    // Dirección enlazada + puerto: se lee entera para no dejar bytes en el flujo.
    let extra = match h[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut n = [0u8; 1];
            s.read_exact(&mut n).await.map_err(io)?;
            n[0] as usize
        }
        _ => return Err(t!(CATALOG, "proxy.bad_atyp")),
    };
    let mut rest = vec![0u8; extra + 2];
    s.read_exact(&mut rest).await.map_err(io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Proxy falso: lee hasta `\r\n\r\n` (HTTP) o `n` bytes y responde `reply`; devuelve lo recibido.
    async fn fake(reply: Vec<u8>, hold: bool) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut c, _) = l.accept().await.unwrap();
            let mut got = vec![0u8; 512];
            let n = c.read(&mut got).await.unwrap();
            got.truncate(n);
            c.write_all(&reply).await.unwrap();
            if hold {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            got
        });
        (port, h)
    }

    const T: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn http_200_y_no_traga_el_banner() {
        let (p, srv) = fake(
            b"HTTP/1.1 200 Connection established\r\nX: y\r\n\r\nSSH-2.0-x\r\n".to_vec(),
            false,
        )
        .await;
        let mut s = connect(&format!("http://127.0.0.1:{p}"), "dest.example", 22, T)
            .await
            .unwrap();
        let mut b = [0u8; 9];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"SSH-2.0-x");
        let got = String::from_utf8(srv.await.unwrap()).unwrap();
        assert!(
            got.starts_with("CONNECT dest.example:22 HTTP/1.1\r\n"),
            "{got}"
        );
    }

    #[tokio::test]
    async fn http_407_y_403_fallan() {
        for (code, txt) in [(407, "Proxy Authentication Required"), (403, "Forbidden")] {
            let (p, _) = fake(format!("HTTP/1.1 {code} {txt}\r\n\r\n").into_bytes(), false).await;
            let e = connect(&format!("http://127.0.0.1:{p}"), "d", 22, T)
                .await
                .unwrap_err();
            assert!(e.to_string().contains(&code.to_string()), "{e}");
        }
    }

    #[tokio::test]
    async fn http_cabecera_enorme_se_corta() {
        let mut r = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
        r.extend(vec![b'a'; MAX_HEADERS * 2]);
        let (p, _) = fake(r, true).await;
        let e = connect(&format!("http://127.0.0.1:{p}"), "d", 22, T)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("cabeceras"), "{e}");
    }

    #[tokio::test]
    async fn http_sin_respuesta_agota_el_plazo() {
        let (p, _) = fake(Vec::new(), true).await;
        let e = connect(
            &format!("http://127.0.0.1:{p}"),
            "d",
            22,
            Duration::from_millis(300),
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("tiempo agotado"), "{e}");
    }

    #[tokio::test]
    async fn http_rechaza_destino_con_saltos_de_linea() {
        let (mut a, _b) = tokio::io::duplex(64);
        assert!(http_connect(&mut a, "x\r\nInjected: 1", 22).await.is_err());
    }

    /// Servidor SOCKS5 falso de una sola conexión; `rep` es el código de la respuesta.
    async fn socks(auth: u8, rep: u8) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut c, _) = l.accept().await.unwrap();
            let mut g = [0u8; 3];
            c.read_exact(&mut g).await.unwrap();
            c.write_all(&[5, auth]).await.unwrap();
            let mut req = vec![0u8; 512];
            let n = c.read(&mut req).await.unwrap_or(0);
            req.truncate(n);
            c.write_all(&[5, rep, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
            c.write_all(b"SSH-2.0-x").await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            req
        });
        (port, h)
    }

    #[tokio::test]
    async fn socks5_ok_manda_el_nombre_al_proxy() {
        let (p, srv) = socks(0, 0).await;
        let mut s = connect(&format!("socks5://127.0.0.1:{p}"), "dest.example", 22, T)
            .await
            .unwrap();
        let mut b = [0u8; 9];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"SSH-2.0-x");
        let mut esperado = vec![5, 1, 0, 3, 12];
        esperado.extend(b"dest.example");
        esperado.extend(22u16.to_be_bytes());
        assert_eq!(srv.await.unwrap(), esperado);
    }

    #[tokio::test]
    async fn socks5_fallos() {
        let (p, _) = socks(0, 5).await;
        let e = connect(&format!("socks5://127.0.0.1:{p}"), "d", 22, T)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("rechazada por el destino"), "{e}");
        let (p, _) = socks(2, 0).await;
        let e = connect(&format!("socks5://127.0.0.1:{p}"), "d", 22, T)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("autenticación"), "{e}");
    }
}
