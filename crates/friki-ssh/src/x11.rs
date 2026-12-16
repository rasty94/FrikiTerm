//! Reenvío de X11 (`ssh -X`, no confiable): cookie falsa hacia el servidor, cookie real
//! hacia el servidor X local. El servidor remoto nunca ve la cookie real de `xauth`.

use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) const PROTO: &str = "MIT-MAGIC-COOKIE-1";
/// Cookie aleatoria de 16 bytes (32 hex), el tamaño que genera OpenSSH.
const COOKIE_LEN: usize = 16;
/// Tope de nombre y datos de autenticación del setup de X11: nada legítimo se acerca.
const MAX_AUTH_FIELD: usize = 256;
/// Canales X11 simultáneos por conexión SSH.
pub(crate) const MAX_X11_CHANNELS: usize = 64;
const XAUTH_TIMEOUT: Duration = Duration::from_secs(5);

/// Cómo llegar al servidor X local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// Socket Unix (`/tmp/.X11-unix/X<n>` o la ruta de un `DISPLAY` tipo launchd de macOS).
    Unix(PathBuf),
    /// `host:6000+n`.
    Tcp(String, u16),
}

/// Valor de `$DISPLAY` ya interpretado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Display {
    pub(crate) target: Target,
    pub(crate) screen: u32,
}

/// Interpreta `$DISPLAY`: `:n[.s]`, `unix:n[.s]`, `host:n[.s]`, `[v6]:n[.s]` y
/// `/ruta/socket[:n[.s]]` (XQuartz).
pub(crate) fn parse_display(s: &str) -> Option<Display> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // XQuartz: `/private/tmp/com.apple.launchd.X/org.xquartz:0` -> el socket es la ruta.
    if s.starts_with('/') {
        let (path, rest) = s.rsplit_once(':').map_or((s, "0"), |(p, r)| (p, r));
        let (_, screen) = split_screen(rest)?;
        return Some(Display {
            target: Target::Unix(PathBuf::from(path)),
            screen,
        });
    }
    let (host, rest) = s.rsplit_once(':')?;
    let (n, screen) = split_screen(rest)?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let target = if host.is_empty() || host == "unix" {
        Target::Unix(PathBuf::from(format!("/tmp/.X11-unix/X{n}")))
    } else {
        Target::Tcp(
            host.to_string(),
            6000u16.checked_add(u16::try_from(n).ok()?)?,
        )
    };
    Some(Display { target, screen })
}

/// `"n"` o `"n.s"` -> (n, s).
fn split_screen(s: &str) -> Option<(u32, u32)> {
    let (n, sc) = s.split_once('.').unwrap_or((s, "0"));
    Some((n.parse().ok()?, sc.parse().ok()?))
}

/// Cookie falsa aleatoria (bytes crudos).
pub(crate) fn fake_cookie() -> Vec<u8> {
    use rand::Rng as _;
    let mut b = vec![0u8; COOKIE_LEN];
    rand::rng().fill_bytes(&mut b);
    b
}

pub(crate) fn hex(b: &[u8]) -> String {
    use std::fmt::Write as _;
    b.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Cookie `MIT-MAGIC-COOKIE-1` de una línea de `xauth list`: `host/unix:0  MIT-MAGIC-COOKIE-1  <hex>`.
pub(crate) fn parse_xauth_line(out: &str) -> Option<Vec<u8>> {
    out.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (_, proto, data) = (it.next()?, it.next()?, it.next()?);
        (proto == PROTO).then(|| unhex(data)).flatten()
    })
}

/// Cookie real del display local según `xauth`. `None` si no hay `xauth` o no hay entrada:
/// se conecta entonces sin autenticación (válido con `xhost +local:` o XQuartz sin cookie).
pub(crate) async fn local_cookie(display: &str) -> Option<Vec<u8>> {
    let out = tokio::time::timeout(
        XAUTH_TIMEOUT,
        tokio::process::Command::new("xauth")
            .args(["-n", "list", display])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    parse_xauth_line(&String::from_utf8_lossy(&out.stdout))
}

/// Conecta con el servidor X local y devuelve un flujo.
pub(crate) async fn connect_local(
    t: &Target,
) -> std::io::Result<Box<dyn AsyncReadWrite + Unpin + Send>> {
    match t {
        #[cfg(unix)]
        Target::Unix(p) => Ok(Box::new(tokio::net::UnixStream::connect(p).await?)),
        #[cfg(not(unix))]
        Target::Unix(_) => Err(std::io::Error::other(
            "los sockets Unix de X11 no existen en esta plataforma",
        )),
        Target::Tcp(h, p) => Ok(Box::new(
            tokio::net::TcpStream::connect((h.as_str(), *p)).await?,
        )),
    }
}

pub(crate) trait AsyncReadWrite: AsyncRead + AsyncWrite {}
impl<T: AsyncRead + AsyncWrite> AsyncReadWrite for T {}

/// Sustituye la cookie en el setup de la conexión X11 (`xConnClientPrefix` + auth).
/// Devuelve el setup reescrito, o `None` si el protocolo o la cookie no son la falsa
/// que dimos al servidor (un cliente remoto no autorizado, o basura).
fn rewrite_setup(
    prefix: &[u8; 12],
    proto: &[u8],
    data: &[u8],
    fake: &[u8],
    real: Option<&[u8]>,
) -> Option<Vec<u8>> {
    if proto != PROTO.as_bytes() || data != fake {
        return None;
    }
    let (name, data): (&[u8], &[u8]) = match real {
        Some(r) => (PROTO.as_bytes(), r),
        None => (&[], &[]),
    };
    let big = prefix[0] == b'B';
    let put = |n: usize| {
        let n = u16::try_from(n).unwrap_or(u16::MAX);
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut out = prefix[..6].to_vec();
    out.extend_from_slice(&put(name.len()));
    out.extend_from_slice(&put(data.len()));
    out.extend_from_slice(&[0, 0]);
    for f in [name, data] {
        out.extend_from_slice(f);
        out.resize(out.len() + (4 - f.len() % 4) % 4, 0);
    }
    Some(out)
}

/// Lee el setup del cliente X remoto, lo valida y lo reescribe; después copia en ambos sentidos.
pub(crate) async fn proxy<R, L>(
    mut remote: R,
    mut local: L,
    fake: &[u8],
    real: Option<&[u8]>,
) -> std::io::Result<()>
where
    R: AsyncRead + AsyncWrite + Unpin,
    L: AsyncRead + AsyncWrite + Unpin,
{
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let mut prefix = [0u8; 12];
    remote.read_exact(&mut prefix).await?;
    let big = match prefix[0] {
        b'B' => true,
        b'l' => false,
        _ => return Err(bad("setup X11 con orden de bytes desconocido")),
    };
    let rd = |b: [u8; 2]| {
        usize::from(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let (nlen, dlen) = (rd([prefix[6], prefix[7]]), rd([prefix[8], prefix[9]]));
    if nlen > MAX_AUTH_FIELD || dlen > MAX_AUTH_FIELD {
        return Err(bad("setup X11 con autenticación demasiado larga"));
    }
    let mut proto = vec![0u8; nlen + (4 - nlen % 4) % 4];
    remote.read_exact(&mut proto).await?;
    let mut data = vec![0u8; dlen + (4 - dlen % 4) % 4];
    remote.read_exact(&mut data).await?;
    let setup = rewrite_setup(&prefix, &proto[..nlen], &data[..dlen], fake, real)
        .ok_or_else(|| bad("cookie X11 no válida: conexión rechazada"))?;
    local.write_all(&setup).await?;
    tokio::io::copy_bidirectional(&mut remote, &mut local)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Option<Display> {
        parse_display(s)
    }

    #[test]
    fn display_local_y_con_pantalla() {
        let x = d(":0").unwrap();
        assert_eq!(x.target, Target::Unix("/tmp/.X11-unix/X0".into()));
        assert_eq!(x.screen, 0);
        let x = d(":12.1").unwrap();
        assert_eq!(x.target, Target::Unix("/tmp/.X11-unix/X12".into()));
        assert_eq!(x.screen, 1);
        assert_eq!(
            d("unix:3").unwrap().target,
            Target::Unix("/tmp/.X11-unix/X3".into())
        );
    }

    #[test]
    fn display_tcp_y_xquartz() {
        assert_eq!(
            d("host:10.0").unwrap().target,
            Target::Tcp("host".into(), 6010)
        );
        assert_eq!(
            d("[::1]:1").unwrap().target,
            Target::Tcp("::1".into(), 6001)
        );
        let q = d("/private/tmp/com.apple.launchd.AB/org.xquartz:0").unwrap();
        assert_eq!(
            q.target,
            Target::Unix("/private/tmp/com.apple.launchd.AB/org.xquartz".into())
        );
    }

    #[test]
    fn display_invalido() {
        for s in ["", "nada", ":", ":x", ":0.y", "h:99999"] {
            assert!(d(s).is_none(), "{s}");
        }
    }

    #[test]
    fn xauth_extrae_la_cookie_mit() {
        let out = "mac/unix:0  MIT-MAGIC-COOKIE-1  00112233445566778899aabbccddeeff\n";
        assert_eq!(parse_xauth_line(out).unwrap().len(), 16);
        assert!(parse_xauth_line("h:0  XDM-AUTHORIZATION-1  00ff\n").is_none());
        assert!(parse_xauth_line("").is_none());
    }

    fn setup(big: bool, proto: &[u8], data: &[u8]) -> Vec<u8> {
        let put = |n: usize| {
            let n = n as u16;
            if big {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let mut v = vec![if big { b'B' } else { b'l' }, 0, 0, 11, 0, 0];
        v.extend_from_slice(&put(proto.len()));
        v.extend_from_slice(&put(data.len()));
        v.extend_from_slice(&[0, 0]);
        for f in [proto, data] {
            v.extend_from_slice(f);
            v.resize(v.len() + (4 - f.len() % 4) % 4, 0);
        }
        v
    }

    #[tokio::test]
    async fn sustituye_la_cookie_falsa_por_la_real() {
        let (fake, real) = ([1u8; 16], [9u8; 16]);
        for big in [true, false] {
            let (mut cli, srv) = tokio::io::duplex(4096);
            let (loc, mut xserver) = tokio::io::duplex(4096);
            let t = tokio::spawn(async move { proxy(srv, loc, &fake, Some(&real)).await });
            cli.write_all(&setup(big, PROTO.as_bytes(), &fake))
                .await
                .unwrap();
            cli.write_all(b"resto").await.unwrap();
            let want = setup(big, PROTO.as_bytes(), &real);
            let mut got = vec![0u8; want.len() + 5];
            xserver.read_exact(&mut got).await.unwrap();
            assert_eq!(&got[..want.len()], &want[..]);
            assert_eq!(&got[want.len()..], b"resto");
            assert!(!got.windows(16).any(|w| w == fake));
            drop(cli);
            drop(xserver);
            let _ = t.await;
        }
    }

    #[tokio::test]
    async fn sin_cookie_real_conecta_sin_autenticacion() {
        let fake = [1u8; 16];
        let (mut cli, srv) = tokio::io::duplex(4096);
        let (loc, mut xserver) = tokio::io::duplex(4096);
        tokio::spawn(async move { proxy(srv, loc, &fake, None).await });
        cli.write_all(&setup(false, PROTO.as_bytes(), &fake))
            .await
            .unwrap();
        let mut got = vec![0u8; 12];
        xserver.read_exact(&mut got).await.unwrap();
        assert_eq!(got, setup(false, b"", b""));
    }

    #[tokio::test]
    async fn cookie_ajena_se_rechaza() {
        let (mut cli, srv) = tokio::io::duplex(4096);
        let (loc, mut xserver) = tokio::io::duplex(4096);
        let t = tokio::spawn(async move { proxy(srv, loc, &[1u8; 16], Some(&[9u8; 16])).await });
        cli.write_all(&setup(true, PROTO.as_bytes(), &[2u8; 16]))
            .await
            .unwrap();
        assert!(t.await.unwrap().is_err());
        // Al servidor X local no llegó nada.
        drop(cli);
        let mut b = Vec::new();
        xserver.read_to_end(&mut b).await.unwrap();
        assert!(b.is_empty());
    }
}
