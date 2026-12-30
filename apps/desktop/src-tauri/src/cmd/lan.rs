//! Búsqueda de equipos en la red local: prueba puertos TCP, sin identificarse en ninguno.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use friki_core::config::Protocol;
use serde::Serialize;
use tauri::ipc::Channel;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::error::CmdError;
use crate::i18n::t;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(700);
const BANNER_TIMEOUT: Duration = Duration::from_secs(3);
const NAME_TIMEOUT: Duration = Duration::from_secs(2);
/// Holgado bajo el límite de 256 descriptores con que macOS lanza las apps.
const PARALLEL: usize = 64;
/// /22: 1022 equipos.
const MIN_PREFIX: u8 = 22;
const MAX_PORTS: usize = 10;

/// Búsqueda en curso: empezar otra o parar cambia el número, y la anterior termina.
static CURRENT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
struct Net {
    base: u32,
    prefix: u8,
}

impl Net {
    fn new(ip: Ipv4Addr, prefix: u8) -> Self {
        Self {
            base: u32::from(ip) & (u32::MAX << (32 - u32::from(prefix))),
            prefix,
        }
    }

    /// `192.168.1.0/24`. Solo redes privadas (o 100.64.0.0/10, la de NetBird y similares).
    fn parse(s: &str) -> Result<Self, CmdError> {
        let bad = || CmdError::invalid(t!("hosts.lan_bad_network"));
        let (ip, prefix) = s.trim().split_once('/').ok_or_else(bad)?;
        let ip: Ipv4Addr = ip.parse().map_err(|_| bad())?;
        let prefix: u8 = prefix.parse().map_err(|_| bad())?;
        if prefix > 32 {
            return Err(bad());
        }
        if !is_local(ip) {
            return Err(CmdError::invalid(t!("hosts.lan_not_private")));
        }
        if prefix < MIN_PREFIX {
            return Err(CmdError::invalid(t!(
                "hosts.lan_too_big",
                prefix = MIN_PREFIX
            )));
        }
        Ok(Self::new(ip, prefix))
    }

    /// Sin la dirección de red ni la de difusión.
    fn hosts(self) -> impl Iterator<Item = Ipv4Addr> {
        let last = self.base | (u32::MAX.checked_shr(self.prefix.into()).unwrap_or(0));
        let edge = u32::from(self.prefix < 31);
        (self.base + edge..=last - edge).map(Ipv4Addr::from)
    }
}

impl std::fmt::Display for Net {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", Ipv4Addr::from(self.base), self.prefix)
    }
}

fn is_local(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || (a == 100 && b & 0xc0 == 64)
}

#[derive(Debug, Serialize)]
pub struct LanNetwork {
    pub name: String,
    pub network: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum LanEvent {
    Progress {
        done: usize,
        total: usize,
    },
    Found {
        ip: Ipv4Addr,
        port: u16,
        protocol: Protocol,
        name: Option<String>,
        /// Programa que anuncia el servidor SSH.
        software: Option<String>,
    },
}

/// Redes privadas del equipo, sin túneles (NetBird, VPN).
#[tauri::command]
pub async fn lan_networks() -> Result<Vec<LanNetwork>, CmdError> {
    let mut nets: Vec<LanNetwork> = Vec::new();
    for i in if_addrs::get_if_addrs()? {
        let if_addrs::IfAddr::V4(a) = &i.addr else {
            continue;
        };
        if i.is_p2p() || !i.is_oper_up() || !a.ip.is_private() {
            continue;
        }
        // De una red enorme, solo el tramo del equipo.
        let prefix = if a.prefixlen < MIN_PREFIX {
            24
        } else {
            a.prefixlen
        };
        let network = Net::new(a.ip, prefix).to_string();
        if !nets.iter().any(|n| n.network == network) {
            nets.push(LanNetwork {
                name: i.name.clone(),
                network,
            });
        }
    }
    Ok(nets)
}

/// Termina al recorrer la red o al pararla; los hallazgos van llegando por `events`.
#[tauri::command]
pub async fn lan_scan(
    network: String,
    ssh_ports: Vec<u16>,
    rdp_ports: Vec<u16>,
    ftp_ports: Vec<u16>,
    events: Channel<LanEvent>,
) -> Result<(), CmdError> {
    let net = Net::parse(&network)?;
    let ports: Vec<(u16, Protocol)> = [
        (ssh_ports, Protocol::Ssh),
        (rdp_ports, Protocol::Rdp),
        (ftp_ports, Protocol::Ftp),
    ]
    .into_iter()
    .flat_map(|(ports, protocol)| {
        let unique: BTreeSet<u16> = ports.into_iter().collect();
        unique.into_iter().map(move |p| (p, protocol))
    })
    .collect();
    if ports.is_empty() || ports.len() > MAX_PORTS || ports.iter().any(|p| p.0 == 0) {
        return Err(CmdError::invalid(t!("hosts.lan_bad_ports", n = MAX_PORTS)));
    }
    let me = CURRENT.fetch_add(1, Ordering::SeqCst) + 1;
    scan(
        net,
        ports,
        move || CURRENT.load(Ordering::SeqCst) != me,
        move |e| {
            let _ = events.send(e);
        },
    )
    .await;
    Ok(())
}

#[tauri::command]
pub async fn lan_stop() {
    CURRENT.fetch_add(1, Ordering::SeqCst);
}

async fn scan(
    net: Net,
    ports: Vec<(u16, Protocol)>,
    stopped: impl Fn() -> bool,
    emit: impl Fn(LanEvent) + Send + Sync + 'static,
) {
    let emit = Arc::new(emit);
    let targets: Vec<(Ipv4Addr, u16, Protocol)> = net
        .hosts()
        .flat_map(|ip| {
            ports
                .iter()
                .map(move |&(port, protocol)| (ip, port, protocol))
        })
        .collect();
    let total = targets.len();
    let mut todo = targets.into_iter();
    let mut running = JoinSet::new();
    let mut done = 0;
    emit(LanEvent::Progress { done, total });
    loop {
        while running.len() < PARALLEL
            && let Some((ip, port, protocol)) = todo.next()
        {
            let emit = emit.clone();
            running.spawn(async move {
                if let Some(found) = probe(ip, port, protocol).await {
                    emit(found);
                }
            });
        }
        if running.join_next().await.is_none() {
            break;
        }
        // Al salir se suelta el JoinSet, que corta las pruebas a medias.
        if stopped() {
            return;
        }
        done += 1;
        if done % 16 == 0 || done == total {
            emit(LanEvent::Progress { done, total });
        }
    }
}

async fn probe(ip: Ipv4Addr, port: u16, protocol: Protocol) -> Option<LanEvent> {
    let mut s = timeout(CONNECT_TIMEOUT, TcpStream::connect((ip, port)))
        .await
        .ok()?
        .ok()?;
    // Un puerto abierto que no se presenta como SSH o FTP es otra cosa. RDP no saluda.
    let software = match protocol {
        Protocol::Rdp => None,
        Protocol::Ftp => {
            let mut code = [0; 3];
            timeout(BANNER_TIMEOUT, s.read_exact(&mut code))
                .await
                .ok()?
                .ok()?;
            // 220: listo; 120: listo en unos minutos (RFC 959).
            if !matches!(&code, b"220" | b"120") {
                return None;
            }
            None
        }
        _ => Some(timeout(BANNER_TIMEOUT, ssh_software(&mut s)).await.ok()??),
    };
    drop(s);
    Some(LanEvent::Found {
        ip,
        port,
        protocol,
        name: reverse_name(ip).await,
        software,
    })
}

async fn ssh_software(s: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    // El servidor puede mandar líneas antes de la suya (RFC 4253 §4.2).
    while buf.len() < 4096 {
        if s.read_buf(&mut buf).await.ok()? == 0 {
            break;
        }
        if let Some(sw) = parse_banner(&buf) {
            return Some(sw);
        }
    }
    None
}

/// `SSH-2.0-OpenSSH_9.9 Debian-3` → `OpenSSH_9.9`. Lo escribe el otro equipo: se limpia y se acorta.
fn parse_banner(buf: &[u8]) -> Option<String> {
    let line = buf
        .split_inclusive(|b| *b == b'\n')
        .find(|l| l.starts_with(b"SSH-") && l.ends_with(b"\n"))?;
    let line = String::from_utf8_lossy(line);
    let software = line.splitn(3, '-').nth(2)?.split_whitespace().next()?;
    Some(
        software
            .chars()
            .filter(char::is_ascii_graphic)
            .take(40)
            .collect(),
    )
}

async fn reverse_name(ip: Ipv4Addr) -> Option<String> {
    let look = tokio::task::spawn_blocking(move || dns_lookup::lookup_addr(&IpAddr::V4(ip)));
    let name = timeout(NAME_TIMEOUT, look).await.ok()?.ok()?.ok()?;
    let name = name.trim_end_matches('.');
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    // Sin nombre, el sistema devuelve la propia IP.
    (!name.is_empty() && name.chars().all(valid) && name.parse::<IpAddr>().is_err())
        .then(|| name.to_owned())
}

/// MAC que el sistema ya conoce de un equipo de la misma red.
#[tauri::command]
pub async fn lan_mac(ip: Ipv4Addr) -> Option<String> {
    tokio::task::spawn_blocking(move || find_mac(&neighbours()?, ip))
        .await
        .ok()?
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn neighbours() -> Option<String> {
    std::fs::read_to_string("/proc/net/arp").ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn neighbours() -> Option<String> {
    let mut cmd = std::process::Command::new("arp");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.arg("-a").creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    cmd.arg("-an");
    let out = cmd.output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Vale para `arp -an` (macOS), `arp -a` (Windows) y `/proc/net/arp` (Linux).
fn find_mac(table: &str, ip: Ipv4Addr) -> Option<String> {
    table.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        words.find(|w| w.trim_matches(['(', ')']).parse() == Ok(ip))?;
        words.find_map(loose_mac)
    })
}

/// macOS quita los ceros a la izquierda: `0:1e:6:…`.
fn loose_mac(s: &str) -> Option<String> {
    let sep = if s.contains('-') { '-' } else { ':' };
    let bytes: Vec<u8> = s
        .split(sep)
        .map(|p| u8::from_str_radix(p, 16).ok())
        .collect::<Option<_>>()?;
    let real = bytes.len() == 6 && bytes.iter().any(|b| *b != 0) && bytes[0] & 1 == 0;
    real.then(|| {
        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.join(":")
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn redes_validas_e_invalidas() {
        let n = Net::parse(" 192.168.1.77/24 ").unwrap();
        assert_eq!(n.to_string(), "192.168.1.0/24");
        let ips: Vec<_> = n.hosts().collect();
        assert_eq!(ips.len(), 254);
        assert_eq!(ips[0], Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(ips[253], Ipv4Addr::new(192, 168, 1, 254));
        assert_eq!(Net::parse("10.0.4.0/22").unwrap().hosts().count(), 1022);
        assert_eq!(Net::parse("10.0.0.4/31").unwrap().hosts().count(), 2);
        assert_eq!(Net::parse("10.0.0.4/32").unwrap().hosts().count(), 1);
        assert!(Net::parse("100.64.3.0/24").is_ok());
        for bad in [
            "",
            "192.168.1.0",
            "192.168.1.0/33",
            "192.168.1/24",
            "nas/24",
            "10.0.0.0/8",
            "10.0.0.0/0",
            "8.8.8.0/24",
            "100.128.0.0/24",
            "127.0.0.1/32",
        ] {
            assert!(Net::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saludo_ssh() {
        let sw = |b: &[u8]| parse_banner(b);
        assert_eq!(
            sw(b"SSH-2.0-OpenSSH_9.9 Debian-3\r\n").unwrap(),
            "OpenSSH_9.9"
        );
        assert_eq!(sw(b"aviso\r\nSSH-2.0-dropbear\r\n").unwrap(), "dropbear");
        assert_eq!(sw(b"SSH-2.0-a\x1b[31mb\r\n").unwrap(), "a[31mb");
        assert_eq!(sw(b"SSH-2.0-a-medias"), None);
        assert_eq!(sw(b"HTTP/1.1 400 Bad Request\r\n"), None);
    }

    #[test]
    fn mac_de_la_tabla_de_vecinos() {
        let ip = Ipv4Addr::new(192, 168, 1, 10);
        let want = Some("00:1e:06:aa:bb:0c".to_owned());
        let mac = "? (192.168.1.1) at 2:2:2:2:2:2 on en0\n? (192.168.1.10) at 0:1e:6:aa:bb:c on en0 ifscope [ethernet]";
        assert_eq!(find_mac(mac, ip), want);
        let win = "Interface: 192.168.1.10 --- 0x4\n  192.168.1.10          00-1e-06-aa-bb-0c     dynamic";
        assert_eq!(find_mac(win, ip), want);
        let linux = "IP address HW type Flags HW address Mask Device\n192.168.1.10 0x1 0x2 00:1e:06:aa:bb:0c * eth0";
        assert_eq!(find_mac(linux, ip), want);
        assert_eq!(
            find_mac("? (192.168.1.10) at (incomplete) on en0", ip),
            None
        );
        assert_eq!(
            find_mac("192.168.1.10 0x1 0x0 00:00:00:00:00:00 * eth0", ip),
            None
        );
        assert_eq!(find_mac(mac, Ipv4Addr::new(192, 168, 1, 100)), None);
    }

    async fn server(greeting: &'static [u8]) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.write_all(greeting).await;
            }
        });
        port
    }

    #[tokio::test]
    async fn encuentra_ssh_rdp_y_ftp_y_descarta_lo_demas() {
        let ssh = server(b"SSH-2.0-OpenSSH_9.9\r\n").await;
        let web = server(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        let rdp = server(b"").await;
        let ftp = server(b"220 (vsFTPd 3.0.5)\r\n").await;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let out = seen.clone();
        scan(
            Net::new(Ipv4Addr::LOCALHOST, 32),
            vec![
                (ssh, Protocol::Ssh),
                (web, Protocol::Ssh),
                (web, Protocol::Ftp),
                (rdp, Protocol::Rdp),
                (ftp, Protocol::Ftp),
            ],
            || false,
            move |e| out.lock().unwrap().push(e),
        )
        .await;
        let seen = seen.lock().unwrap();
        let mut found: Vec<_> = seen
            .iter()
            .filter_map(|e| match e {
                LanEvent::Found {
                    port,
                    protocol,
                    software,
                    ..
                } => Some((*port, *protocol, software.clone())),
                LanEvent::Progress { .. } => None,
            })
            .collect();
        found.sort_by_key(|f| f.0);
        let mut want = vec![
            (ssh, Protocol::Ssh, Some("OpenSSH_9.9".to_owned())),
            (rdp, Protocol::Rdp, None),
            (ftp, Protocol::Ftp, None),
        ];
        want.sort_by_key(|f| f.0);
        assert_eq!(found, want);
        assert!(seen.contains(&LanEvent::Progress { done: 5, total: 5 }));
    }

    #[tokio::test]
    async fn se_puede_parar() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let out = seen.clone();
        // Puerto 1 del propio equipo (127.0.0.0/24): responde o vence enseguida, sin salir a la red.
        scan(
            Net::new(Ipv4Addr::LOCALHOST, 24),
            vec![(1, Protocol::Ssh)],
            || true,
            move |e| out.lock().unwrap().push(e),
        )
        .await;
        assert_eq!(
            *seen.lock().unwrap(),
            [LanEvent::Progress {
                done: 0,
                total: 254
            }]
        );
    }
}
