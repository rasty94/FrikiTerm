//! Herramientas de host que no abren sesión: comprobar si responde y encenderlo por red.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use friki_core::config::{Protocol, SessionConfig};
use friki_core::paths;
use serde::Serialize;
use tokio::net::{TcpStream, UdpSocket, lookup_host};
use tokio::time::timeout;

use super::hosts::find_in;
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;

const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(2);
const WOL_PORT: u16 = 9;

#[derive(Debug, Serialize)]
pub struct HostCheck {
    pub ip: String,
    /// Lo que tarda en abrirse el TCP, sin contar la resolución del nombre.
    pub ms: u64,
}

/// `00:11:22:33:44:55`, con `:` o `-`.
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let s = s.trim();
    let sep = if s.contains('-') { '-' } else { ':' };
    let mut mac = [0; 6];
    let mut parts = s.split(sep);
    for b in &mut mac {
        let p = parts.next()?;
        if p.len() != 2 || !p.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        *b = u8::from_str_radix(p, 16).ok()?;
    }
    parts.next().is_none().then_some(mac)
}

fn magic_packet(mac: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0xff; 6];
    p.extend(mac.repeat(16));
    p
}

/// Destinos del paquete: difusión de la red propia y la de la red del host si es privada.
fn wake_targets(ip: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut v = vec![Ipv4Addr::BROADCAST];
    // shortcut: supone redes /24, usar la máscara de la interfaz si alguien tiene otra.
    if let Some([a, b, c, _]) = ip.filter(Ipv4Addr::is_private).map(|i| i.octets()) {
        v.push(Ipv4Addr::new(a, b, c, 255));
    }
    v
}

#[tauri::command]
pub async fn host_check(name: String) -> Result<HostCheck, CmdError> {
    check(&find_in(&paths::sessions_dir(), &name)?).await
}

async fn check(h: &SessionConfig) -> Result<HostCheck, CmdError> {
    if matches!(h.protocol, Protocol::Serial | Protocol::LocalShell) {
        return Err(CmdError::invalid(t!("hosts.check_no_network")));
    }
    let set = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
    if set(&h.proxy_jump) || set(&h.proxy) || set(&h.rdp_via) {
        return Err(CmdError::invalid(t!("hosts.check_indirect")));
    }
    timeout(CHECK_TIMEOUT, async {
        let mut last = None;
        for addr in lookup_host((h.host.trim(), h.port)).await? {
            let start = Instant::now();
            match TcpStream::connect(addr).await {
                Ok(_) => {
                    return Ok(HostCheck {
                        ip: addr.ip().to_string(),
                        ms: start.elapsed().as_millis() as u64,
                    });
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.map_or_else(
            || CmdError::new(ErrorKind::Network, t!("hosts.check_no_address")),
            CmdError::from,
        ))
    })
    .await
    .unwrap_or_else(|_| {
        Err(CmdError::new(
            ErrorKind::Network,
            t!("hosts.check_timeout", s = CHECK_TIMEOUT.as_secs()),
        ))
    })
}

#[tauri::command]
pub async fn host_wake(name: String) -> Result<(), CmdError> {
    let h = find_in(&paths::sessions_dir(), &name)?;
    let mac = h
        .mac
        .as_deref()
        .and_then(parse_mac)
        .ok_or_else(|| CmdError::invalid(t!("hosts.no_mac")))?;
    // Apagado, el nombre puede no resolverse: entonces basta la difusión de la red propia.
    let ip = timeout(RESOLVE_TIMEOUT, lookup_host((h.host.trim(), h.port)))
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|mut l| {
            l.find_map(|a| match a.ip() {
                IpAddr::V4(i) => Some(i),
                IpAddr::V6(_) => None,
            })
        });
    let targets: Vec<SocketAddr> = wake_targets(ip)
        .into_iter()
        .map(|i| (i, WOL_PORT).into())
        .collect();
    send_wake(mac, &targets).await
}

/// Falla solo si no se pudo enviar a ningún destino.
async fn send_wake(mac: [u8; 6], targets: &[SocketAddr]) -> Result<(), CmdError> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    sock.set_broadcast(true)?;
    let packet = magic_packet(mac);
    let (mut sent, mut error) = (false, None);
    for t in targets {
        match sock.send_to(&packet, t).await {
            Ok(_) => sent = true,
            Err(e) => error = Some(e),
        }
    }
    match error {
        Some(e) if !sent => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 6] = [0, 0x11, 0x22, 0xaa, 0xbb, 0xcc];

    #[test]
    fn mac_valida_e_invalida() {
        assert_eq!(parse_mac("00:11:22:AA:bb:cc"), Some(MAC));
        assert_eq!(parse_mac(" 00-11-22-aa-bb-cc "), Some(MAC));
        for bad in [
            "",
            "00:11:22:aa:bb",
            "00:11:22:aa:bb:cc:dd",
            "0:11:22:aa:bb:cc",
            "+0:11:22:aa:bb:cc",
            "00:11-22:aa:bb:cc",
            "zz:11:22:aa:bb:cc",
        ] {
            assert_eq!(parse_mac(bad), None, "{bad}");
        }
    }

    #[test]
    fn destinos_del_paquete() {
        assert_eq!(wake_targets(None), [Ipv4Addr::BROADCAST]);
        assert_eq!(
            wake_targets(Some(Ipv4Addr::new(192, 168, 5, 20))),
            [Ipv4Addr::BROADCAST, Ipv4Addr::new(192, 168, 5, 255)]
        );
        // A una IP pública no se manda nada.
        assert_eq!(wake_targets(Some(Ipv4Addr::new(8, 8, 8, 8))).len(), 1);
    }

    #[tokio::test]
    async fn el_paquete_llega_entero() {
        let rx = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        send_wake(MAC, &[rx.local_addr().unwrap()]).await.unwrap();
        let mut buf = [0; 200];
        let n = rx.recv(&mut buf).await.unwrap();
        assert_eq!(n, 102);
        assert_eq!(&buf[..6], &[0xff; 6]);
        assert!(buf[6..n].chunks(6).all(|c| c == MAC));
    }

    #[tokio::test]
    async fn comprobar_abierto_cerrado_e_indirecto() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut h = SessionConfig {
            host: "127.0.0.1".into(),
            port: l.local_addr().unwrap().port(),
            ..Default::default()
        };
        assert_eq!(check(&h).await.unwrap().ip, "127.0.0.1");
        drop(l);
        assert!(check(&h).await.is_err());
        h.proxy_jump = Some("salto".into());
        assert_eq!(check(&h).await.unwrap_err().kind, ErrorKind::Invalid);
    }
}
