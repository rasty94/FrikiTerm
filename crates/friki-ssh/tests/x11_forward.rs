//! `forward_x11` contra el OpenSSH de pruebas, con un servidor X falso que registra el setup
//! recibido. Va en su propio binario porque fija `DISPLAY` y `PATH` (un `xauth` falso).

#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use friki_core::config::{AuthMethod, SessionConfig};
use friki_core::known_hosts::HostKey;
use friki_core::transport::StreamEvent;
use friki_ssh::{AuthPrompter, Connection, HostKeyDecision, HostKeyVerifier, Zeroizing};
use tokio::io::AsyncReadExt;

struct Yes;

#[async_trait::async_trait]
impl HostKeyVerifier for Yes {
    async fn verify(&self, _: &str, _: u16, _: &HostKey) -> HostKeyDecision {
        HostKeyDecision::AcceptOnce
    }
}

#[async_trait::async_trait]
impl AuthPrompter for Yes {
    async fn password(&self, _: &str, _: &str) -> Option<Zeroizing<String>> {
        None
    }
    async fn passphrase(&self, _: &Path) -> Option<Zeroizing<String>> {
        None
    }
    async fn keyboard_interactive(
        &self,
        _: &str,
        _: &str,
        _: &[(String, bool)],
    ) -> Option<Vec<Zeroizing<String>>> {
        None
    }
}

fn var(n: &str) -> Option<String> {
    std::env::var(n).ok().filter(|s| !s.is_empty())
}

const REAL: &str = "00112233445566778899aabbccddeeff";

#[tokio::test]
#[ignore = "requiere OpenSSH de pruebas"]
async fn el_servidor_x_local_recibe_la_cookie_real() {
    let (Some(host), Some(port), Some(user), Some(key)) = (
        var("FRIKI_TEST_HOST"),
        var("FRIKI_TEST_PORT").and_then(|p| p.parse().ok()),
        var("FRIKI_TEST_USER"),
        var("FRIKI_TEST_KEY"),
    ) else {
        assert!(
            var("FRIKI_TEST_REQUIRED").as_deref() != Some("1"),
            "FRIKI_TEST_REQUIRED=1 y faltan variables FRIKI_TEST_*"
        );
        eprintln!("SALTADA (no ejecutada): faltan variables FRIKI_TEST_*");
        return;
    };

    // Servidor X falso en 127.0.0.1:6000+n (n libre).
    let (listener, n) = {
        let mut found = None;
        for n in 40u16..80 {
            if let Ok(l) = tokio::net::TcpListener::bind(("127.0.0.1", 6000 + n)).await {
                found = Some((l, n));
                break;
            }
        }
        found.expect("ningún puerto 60xx libre")
    };
    // `xauth` falso: la cookie real que debe llegar al servidor X.
    let dir = tempfile::tempdir().expect("tempdir");
    let xauth = dir.path().join("xauth");
    std::fs::write(
        &xauth,
        format!("#!/bin/sh\necho 'host/unix:{n}  MIT-MAGIC-COOKIE-1  {REAL}'\n"),
    )
    .expect("xauth falso");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&xauth, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    // SAFETY: único test del binario y ninguna otra tarea lee el entorno todavía.
    unsafe {
        std::env::set_var("PATH", path);
        std::env::set_var("DISPLAY", format!("127.0.0.1:{n}"));
    }

    let got = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.expect("accept");
        let mut b = vec![0u8; 48]; // 12 + 18+2 (nombre) + 16 (cookie)
        s.read_exact(&mut b).await.expect("setup");
        b
    });

    let cfg = SessionConfig {
        host,
        port,
        user: Some(user),
        auth: vec![AuthMethod::PublicKey],
        identity_files: vec![key.into()],
        connect_timeout_secs: 10,
        forward_x11: true,
        ..Default::default()
    };
    let conn = Connection::connect(&cfg, Arc::new(Yes), Arc::new(Yes))
        .await
        .expect("conexión");
    assert!(
        conn.warnings().iter().any(|w| w.contains("X11")),
        "{:?}",
        conn.warnings()
    );
    let (w, mut r) = conn
        .open_shell_stream("xterm", 80, 24)
        .await
        .expect("shell");
    // El cliente X remoto: lee la cookie falsa que sshd guardó con xauth y abre el setup
    // (little endian, MIT-MAGIC-COOKIE-1) contra el puerto X11 del remoto.
    let script = concat!(
        "bash\n",
        "C=$(xauth list | awk '{print $3}' | head -1)\n",
        "printf \"l\\0\\13\\0\\0\\0\\22\\0\\20\\0\\0\\0MIT-MAGIC-COOKIE-1\\0\\0$(echo $C | sed 's/../\\\\x&/g')\" > /tmp/x.bin\n",
        "D=${DISPLAY#*:}; D=${D%.*}\n",
        "exec 3<>/dev/tcp/127.0.0.1/$((6000+D)); cat /tmp/x.bin >&3; sleep 2; exit\n",
        "exit\n",
    );
    w.write(script.as_bytes()).await.expect("write");
    let mut text = Vec::new();
    let drain = async {
        while let Some(ev) = r.next_event().await {
            if let StreamEvent::Data(d) = ev {
                text.extend(d);
            }
        }
    };
    let (setup, _) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(15), got),
        tokio::time::timeout(Duration::from_secs(15), drain)
    );
    let setup =
        setup.unwrap_or_else(|_| panic!("plazo; salida: {}", String::from_utf8_lossy(&text)));
    let setup = setup.expect("tarea");
    let real: Vec<u8> = (0..16)
        .map(|i| u8::from_str_radix(&REAL[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    assert_eq!(&setup[0..2], b"l\0");
    assert_eq!(&setup[12..30], b"MIT-MAGIC-COOKIE-1");
    assert_eq!(&setup[32..48], &real[..], "no llegó la cookie real");
}
