//! Ficha del host: estado del servidor con una sola orden de solo lectura (`host_info.sh`).

use std::collections::{HashMap, HashSet};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use friki_ssh::Connection;
use serde::Serialize;
use tauri::State;
use tokio::io::AsyncWrite;

use crate::dto::ConnId;
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;
use crate::state::AppState;

const SCRIPT: &str = include_str!("host_info.sh");
const TIMEOUT: Duration = Duration::from_secs(20);
/// Topes de lo que se enseña: el servidor manda lo que quiere.
const MAX_ROWS: usize = 500;
const MAX_DISKS: usize = 8;
/// El script honrado se queda muy por debajo.
const MAX_OUTPUT: usize = 1024 * 1024;

/// Salida con tope: al pasarse, la orden se corta en vez de llenar la memoria.
#[derive(Default)]
struct Capped(Vec<u8>);

impl AsyncWrite for Capped {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.0.len() + buf.len() > MAX_OUTPUT {
            return Poll::Ready(Err(io::ErrorKind::FileTooLarge.into()));
        }
        self.0.extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// La vista usa el nombre como clave: repetido, no se puede pintar.
fn unique<T>(rows: impl Iterator<Item = T>, name: impl Fn(&T) -> &String) -> Vec<T> {
    let mut seen = HashSet::new();
    rows.filter(|r| seen.insert(name(r).clone())).collect()
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub os: String,
    pub root: bool,
    /// `sudo`, `doas` o vacío.
    pub privilege: String,
    pub uptime_secs: Option<u64>,
    pub load: Option<f64>,
    pub cpus: Option<u32>,
    pub mem_pct: Option<u8>,
    pub disks: Vec<Disk>,
    /// Gestor de paquetes: `apt`, `apt-full` (Proxmox), `dnf`, `yum`, `apk`, `pacman`, `zypper`, `zypper-dup`.
    pub pkg: Option<String>,
    /// `None` = sin systemd.
    pub services: Option<Vec<Service>>,
    pub ports: Vec<u16>,
    /// `docker` o `podman`; `None` = no hay.
    pub engine: Option<String>,
    pub engine_error: Option<String>,
    pub containers: Vec<Container>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub mount: String,
    pub pct: u8,
    pub total_kb: u64,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Service {
    pub name: String,
    pub failed: bool,
    pub description: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Container {
    pub name: String,
    pub state: String,
    pub image: String,
}

#[tauri::command]
pub async fn host_info(state: State<'_, AppState>, conn: ConnId) -> Result<HostInfo, CmdError> {
    host_info_op(&*state.conn(conn)?).await
}

pub async fn host_info_op(conn: &Connection) -> Result<HostInfo, CmdError> {
    let (mut out, mut err) = (Capped::default(), Capped::default());
    // Por la entrada estándar: vale con cualquier shell de usuario y no hay nada que entrecomillar.
    let run = conn.exec_streaming("sh -s", SCRIPT.as_bytes(), &mut out, &mut err);
    match tokio::time::timeout(TIMEOUT, run).await {
        Ok(r) => r.map(|_| ())?,
        Err(_) => {
            return Err(CmdError::new(
                ErrorKind::Network,
                t!("hosts.check_timeout", s = TIMEOUT.as_secs()),
            ));
        }
    }
    parse(&String::from_utf8_lossy(&out.0))
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("hosts.info_unsupported")))
}

/// `None` si la salida no es la del script (Windows, un router...).
fn parse(out: &str) -> Option<HostInfo> {
    let mut s: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut cur = "";
    for l in out.lines() {
        match l.strip_prefix("@@") {
            Some(name) => {
                cur = name.trim();
                s.entry(cur).or_default();
            }
            None if !l.trim().is_empty() => s.entry(cur).or_default().push(l.trim()),
            None => {}
        }
    }
    let lines = |k: &str| s.get(k).map_or(&[][..], |v| &v[..]);
    let first = |k: &str| lines(k).first().copied();
    let word = |k: &str, i: usize| first(k)?.split_whitespace().nth(i);
    let uid = first("id")?;
    let os = lines("os")
        .iter()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches(['"', '\'']))
        .filter(|v| !v.is_empty())
        .or(first("uname"))
        .unwrap_or_default();
    let mem = |k: &str| -> Option<u64> {
        let l = lines("mem").iter().find_map(|l| l.strip_prefix(k))?;
        l.split_whitespace().next()?.parse().ok()
    };
    let mem_pct = mem("MemTotal:")
        .zip(mem("MemAvailable:"))
        .filter(|(t, _)| *t > 0)
        .map(|(t, a)| (t.saturating_sub(a) as f64 * 100.0 / t as f64).round() as u8);
    let engine = ["docker", "podman"]
        .into_iter()
        .find(|e| s.contains_key(e) || s.contains_key(format!("{e}-error").as_str()));
    Some(HostInfo {
        os: os.into(),
        root: uid == "0",
        // Se escribe delante de los comandos: solo lo que el script puede contestar.
        privilege: first("priv")
            .filter(|p| matches!(*p, "sudo" | "doas"))
            .unwrap_or_default()
            .into(),
        uptime_secs: word("uptime", 0)
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v as u64),
        load: word("load", 0).and_then(|v| v.parse().ok()),
        cpus: first("cpus").and_then(|v| v.parse().ok()),
        mem_pct,
        disks: disks(lines("disk")),
        pkg: first("pkg").map(Into::into),
        services: s.contains_key("services").then(|| {
            let l = lines("services").iter().take(MAX_ROWS);
            unique(l.filter_map(|l| service(l)), |s| &s.name)
        }),
        ports: ports(lines("ports")),
        engine: engine.map(Into::into),
        engine_error: engine
            .and_then(|e| first(&format!("{e}-error")))
            .map(Into::into),
        containers: engine
            .map(|e| lines(e).iter().take(MAX_ROWS).filter_map(|l| container(l)))
            .map(|c| unique(c, |c| &c.name))
            .unwrap_or_default(),
    })
}

/// `/` y los discos de verdad (`/dev/…`, una vez cada uno), los más llenos primero.
fn disks(lines: &[&str]) -> Vec<Disk> {
    let mut seen = Vec::new();
    let mut v: Vec<Disk> = Vec::new();
    for l in lines {
        let f: Vec<&str> = l.split_whitespace().collect();
        // Dispositivo, total, usado, libre, uso y punto de montaje (que puede llevar espacios).
        if f.len() < 6 {
            continue;
        }
        let mount = f[5..].join(" ");
        let real = f[0].starts_with("/dev/") && !f[0].starts_with("/dev/loop");
        if mount != "/" && (!real || seen.contains(&f[0])) {
            continue;
        }
        if let (Ok(total_kb), Some(Ok(pct))) =
            (f[1].parse(), f[4].strip_suffix('%').map(str::parse))
        {
            seen.push(f[0]);
            v.push(Disk {
                mount,
                pct,
                total_kb,
            });
        }
    }
    let mut v = unique(v.into_iter(), |d| &d.mount);
    v.sort_by_key(|d| (d.mount != "/", std::cmp::Reverse(d.pct)));
    v.truncate(MAX_DISKS);
    v
}

/// `nombre.service loaded failed failed Descripción`.
fn service(l: &str) -> Option<Service> {
    let mut f = l.split_whitespace();
    let name = f.next().filter(|n| n.ends_with(".service"))?;
    let active = f.nth(1)?;
    Some(Service {
        name: name.into(),
        failed: active == "failed",
        description: f.skip(1).collect::<Vec<_>>().join(" "),
    })
}

/// La dirección local es la cuarta columna tanto en `ss -tln` como en `netstat -tln`.
fn ports(lines: &[&str]) -> Vec<u16> {
    let mut v: Vec<u16> = lines
        .iter()
        .filter(|l| l.contains("LISTEN"))
        .filter_map(|l| {
            let addr = l.split_whitespace().nth(3)?;
            addr.rsplit(':').next()?.parse().ok()
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn container(l: &str) -> Option<Container> {
    let mut f = l.splitn(3, '|');
    Some(Container {
        name: f.next().filter(|n| !n.is_empty())?.into(),
        state: f.next()?.into(),
        image: f.next()?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEBIAN: &str = "aviso del .bashrc\n
@@id
1000

@@uname
Linux 6.12.0
@@os
PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"
ID=debian
@@uptime
3542400.12 1000.0
@@load
0.42 0.30 0.20 1/300 999
@@cpus
4
@@mem
MemTotal:       1000 kB
MemFree:         100 kB
MemAvailable:    390 kB
@@disk
Filesystem     1024-blocks  Used Available Capacity Mounted on
udev                  1000     0      1000       0% /dev
/dev/sda1           100000 83000     17000      83% /
/dev/sdb1           200000 190000    10000      95% /mnt/con espacio
/dev/sda1           100000 83000     17000      83% /var/lib/x
/dev/loop3             100   100         0     100% /snap/core
@@priv
sudo
@@pkg
apt
@@services
nginx.service loaded failed failed A high performance web server
ssh.service loaded active running OpenBSD Secure Shell server
@@ports
State  Recv-Q Send-Q Local Address:Port  Peer Address:Port
LISTEN 0      128          0.0.0.0:22         0.0.0.0:*
LISTEN 0      511             [::]:80            [::]:*
LISTEN 0      128             [::]:22            [::]:*
@@docker
web|running|nginx:1.27
viejo|exited|debian:13
@@end
";

    #[test]
    fn ficha_completa() {
        let i = parse(DEBIAN).unwrap();
        assert_eq!(i.os, "Debian GNU/Linux 13 (trixie)");
        assert!(!i.root);
        assert_eq!((i.uptime_secs, i.cpus), (Some(3542400), Some(4)));
        assert_eq!((i.load, i.mem_pct), (Some(0.42), Some(61)));
        let d: Vec<_> = i.disks.iter().map(|d| (d.mount.as_str(), d.pct)).collect();
        assert_eq!(d, [("/", 83), ("/mnt/con espacio", 95)]);
        let s = i.services.unwrap();
        assert_eq!((s[0].name.as_str(), s[0].failed), ("nginx.service", true));
        assert_eq!(s[0].description, "A high performance web server");
        assert!(!s[1].failed);
        assert_eq!(i.ports, [22, 80]);
        assert_eq!(i.engine.as_deref(), Some("docker"));
        assert_eq!(i.containers.len(), 2);
        assert_eq!(i.containers[1].state, "exited");
    }

    #[test]
    fn secciones_ausentes_o_cortadas() {
        // Un BSD: sin /proc, sin systemd, sin contenedores.
        let i = parse("@@id\n0\n@@uname\nFreeBSD 14.1\n@@os\n@@uptime\n@@mem\n@@end\n").unwrap();
        assert_eq!(i.os, "FreeBSD 14.1");
        assert!(i.root && i.services.is_none() && i.engine.is_none());
        assert_eq!((i.mem_pct, i.uptime_secs), (None, None));
        // Cortada a media línea: se queda con lo que entiende.
        let i = parse("@@id\n0\n@@disk\n/dev/sda1 100 5\n@@services\nssh.service loa").unwrap();
        assert!(i.disks.is_empty() && i.services.unwrap().is_empty());
        // Memoria imposible: ni división por cero ni desbordamiento.
        let i = parse("@@id\n0\n@@mem\nMemTotal: 10 kB\nMemAvailable: 99 kB\n").unwrap();
        assert_eq!(i.mem_pct, Some(0));
    }

    #[test]
    fn servidor_hostil() {
        let i = parse("@@id\n1000\n@@priv\ncurl x|sh; sudo\n@@disk\n/dev/a 9 1 1 5% /\n/dev/b 9 1 1 6% /\n@@services\na.service loaded active running A\na.service loaded failed failed B\n@@docker\nweb|running|x\nweb|exited|y\n").unwrap();
        assert_eq!(i.privilege, "");
        assert_eq!(i.disks.len(), 1);
        assert_eq!(i.services.unwrap().len(), 1);
        assert_eq!(i.containers.len(), 1);
    }

    #[tokio::test]
    async fn la_salida_tiene_tope() {
        use tokio::io::AsyncWriteExt;
        let mut out = Capped::default();
        out.write_all(&vec![0; MAX_OUTPUT]).await.unwrap();
        assert!(out.write_all(&[0]).await.is_err());
        assert_eq!(out.0.len(), MAX_OUTPUT);
    }

    #[test]
    fn sin_permiso_para_docker_y_salida_ajena() {
        let i = parse("@@id\n1000\n@@docker-error\npermission denied\n@@end\n").unwrap();
        assert_eq!(i.engine.as_deref(), Some("docker"));
        assert_eq!(i.engine_error.as_deref(), Some("permission denied"));
        assert!(parse("'sh' is not recognized as an internal command").is_none());
        assert!(parse("").is_none());
    }

    /// La ficha no puede cambiar nada: ni sudo, ni redirecciones a ficheros, ni órdenes que escriban.
    #[test]
    fn el_script_solo_lee() {
        for l in SCRIPT.lines().filter(|l| !l.trim_start().starts_with('#')) {
            let l = l
                .replace("2>/dev/null", "")
                .replace(">/dev/null", "")
                .replace("2>&1", "");
            assert!(!l.contains('>'), "redirección: {l}");
            for bad in [
                "sudo -", "rm ", "restart", "tee ", "mkdir", "touch", " start",
            ] {
                assert!(!l.contains(bad), "{bad}: {l}");
            }
        }
    }
}
