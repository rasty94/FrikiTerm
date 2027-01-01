//! Pruebas de integración contra el sshd de docker (`eval "$(scripts/test-sshd.sh up)"`).
//! `#[ignore]`: `cargo test -- --include-ignored`. Sin `FRIKI_TEST_*` se saltan, y con
//! `FRIKI_TEST_REQUIRED=1` esa falta es un fallo.

use std::sync::Once;
use std::time::Duration;

use friki_core::config::{AuthMethod, Forward, SessionConfig};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::cmd::{fwd, hosts, info, keys, sftp, term};
use crate::dto::{AppEvent, Direction, FsRef, TermEvent, TermTarget, XferJob};
use crate::state::AppState;

struct Env {
    host: String,
    port: u16,
    user: String,
    key: String,
}

/// Config aislada (known_hosts, llavero de claves, recientes) y nunca la del usuario.
fn isolate() {
    static HOME: Once = Once::new();
    HOME.call_once(|| {
        let dir = std::env::temp_dir().join(format!("friki-desk-it-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Ok(kh) = std::env::var("FRIKI_TEST_KNOWN_HOSTS") {
            let _ = std::fs::copy(kh, dir.join("known_hosts"));
        }
        // SAFETY: antes de lanzar ninguna tarea que lea el entorno; solo escribe este Once.
        unsafe { std::env::set_var("FRIKI_HOME", &dir) };
    });
}

/// `None` sin servidor; `panic!` si `FRIKI_TEST_REQUIRED=1`.
fn env() -> Option<Env> {
    let found = read_env();
    assert!(
        found.is_some() || !required(),
        "FRIKI_TEST_REQUIRED=1 y faltan variables FRIKI_TEST_*"
    );
    found
}

fn required() -> bool {
    std::env::var("FRIKI_TEST_REQUIRED").is_ok_and(|v| v == "1")
}

fn read_env() -> Option<Env> {
    let e = Env {
        host: std::env::var("FRIKI_TEST_HOST").ok()?,
        port: std::env::var("FRIKI_TEST_PORT").ok()?.parse().ok()?,
        user: std::env::var("FRIKI_TEST_USER").ok()?,
        key: std::env::var("FRIKI_TEST_KEY").ok()?,
    };
    isolate();
    Some(e)
}

fn cfg(e: &Env) -> SessionConfig {
    SessionConfig {
        name: "it".into(),
        host: e.host.clone(),
        port: e.port,
        user: Some(e.user.clone()),
        auth: vec![AuthMethod::PublicKey],
        identity_files: vec![e.key.clone().into()],
        ..Default::default()
    }
}

/// UI falsa: contesta «aceptar una vez» a la clave de host y reenvía el resto de eventos.
fn fake_ui(state: &AppState) -> mpsc::UnboundedReceiver<Value> {
    let (tx, mut rx) = mpsc::unbounded_channel::<InvokeResponseBody>();
    state.subscribe(Channel::<AppEvent>::new(move |b| {
        let _ = tx.send(b);
        Ok(())
    }));
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let st = state.clone();
    tokio::spawn(async move {
        while let Some(InvokeResponseBody::Json(j)) = rx.recv().await {
            let v: Value = serde_json::from_str(&j).unwrap();
            if v["type"] == "prompt" {
                let ans = serde_json::json!({"kind":"hostKey","decision":"acceptOnce"});
                let _ = st.prompts.answer(
                    v["id"].as_u64().unwrap(),
                    serde_json::from_value(ans).unwrap(),
                );
            } else {
                let _ = out_tx.send(v);
            }
        }
    });
    out_rx
}

async fn conn(state: &AppState, e: &Env) -> u64 {
    let dir = tempfile::tempdir().unwrap();
    hosts::save_in(dir.path(), cfg(e), None).unwrap();
    term::open_conn(state, dir.path(), "it", false)
        .await
        .unwrap()
}

async fn recv_until(rx: &mut mpsc::UnboundedReceiver<InvokeResponseBody>, needle: &str) -> String {
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(InvokeResponseBody::Raw(b)) = rx.recv().await {
            got.extend_from_slice(&b);
            if String::from_utf8_lossy(&got).contains(needle) {
                break;
            }
        }
    })
    .await
    .expect("tiempo agotado esperando salida de la terminal");
    String::from_utf8_lossy(&got).into_owned()
}

#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn terminal_ssh_rapida() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let _ui = fake_ui(&state);
    let (otx, mut orx) = mpsc::unbounded_channel::<InvokeResponseBody>();
    let output = Channel::<InvokeResponseBody>::new(move |b| {
        let _ = otx.send(b);
        Ok(())
    });
    let (etx, mut erx) = mpsc::unbounded_channel::<InvokeResponseBody>();
    let events = Channel::<TermEvent>::new(move |b| {
        let _ = etx.send(b);
        Ok(())
    });
    let dir = tempfile::tempdir().unwrap();
    let id = term::open_term(
        &state,
        dir.path(),
        TermTarget::Quick {
            spec: Box::new(cfg(&e)),
        },
        (80, 24),
        output,
        events,
    )
    .unwrap();
    let Some(InvokeResponseBody::Json(j)) = erx.recv().await else {
        panic!("sin evento opened")
    };
    assert!(j.contains(r#""type":"opened""#), "{j}");
    term::write_term(&state, id, b"echo hola$((1+1))\n".to_vec()).unwrap();
    let out = recv_until(&mut orx, "hola2").await;
    assert!(out.contains("hola2"));
    state_resize(&state, id);
    term::close_term(&state, id);
    let Some(InvokeResponseBody::Json(j)) = erx.recv().await else {
        panic!("sin evento final")
    };
    assert!(j.contains(r#""type":"closed""#), "{j}");
}

/// Cerrar una terminal cierra su conexión, salvo que SFTP la siga usando (entonces vive hasta `conn_close`).
#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn terminal_cierra_su_conexion_salvo_sftp() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let _ui = fake_ui(&state);
    let (otx, _orx) = mpsc::unbounded_channel::<InvokeResponseBody>();
    let output = Channel::<InvokeResponseBody>::new(move |b| {
        let _ = otx.send(b);
        Ok(())
    });
    let (etx, mut erx) = mpsc::unbounded_channel::<InvokeResponseBody>();
    let events = Channel::<TermEvent>::new(move |b| {
        let _ = etx.send(b);
        Ok(())
    });
    let dir = tempfile::tempdir().unwrap();
    let id = term::open_term(
        &state,
        dir.path(),
        TermTarget::Quick {
            spec: Box::new(cfg(&e)),
        },
        (80, 24),
        output,
        events,
    )
    .unwrap();
    let Some(InvokeResponseBody::Json(j)) = erx.recv().await else {
        panic!("sin evento opened")
    };
    let conn_id: u64 = serde_json::from_str::<Value>(&j).unwrap()["conn"]
        .as_u64()
        .expect("la terminal SSH debe devolver su conexión");
    assert!(state.conns.contains(conn_id));

    // «Desconectar» en SFTP con el terminal abierto: fuera el SFTP, la conexión sigue.
    let sftp = crate::cmd::sftp::sftp_open_op(&state, conn_id)
        .await
        .unwrap();
    assert!(!term::disconnect(&state, conn_id).await);
    assert!(state.conns.contains(conn_id));
    assert!(!state.sftps.contains(sftp));
    term::write_term(&state, id, b"\n".to_vec()).unwrap();

    // SFTP sobre la misma conexión: al cerrar la terminal la conexión sigue viva.
    let sftp = crate::cmd::sftp::sftp_open_op(&state, conn_id)
        .await
        .unwrap();
    term::close_term(&state, id);
    let Some(InvokeResponseBody::Json(j)) = erx.recv().await else {
        panic!("sin evento final")
    };
    assert!(j.contains(r#""type":"closed""#), "{j}");
    assert!(state.conns.contains(conn_id));
    assert!(state.sftps.contains(sftp));

    // Sin terminal, «Desconectar» la cierra y se lleva su SFTP.
    assert!(term::disconnect(&state, conn_id).await);
    assert!(!state.conns.contains(conn_id));
    assert!(!state.sftps.contains(sftp));
}

fn state_resize(state: &AppState, id: u64) {
    // `term_resize` valida y envía `TermCmd::Resize`; aquí basta el canal directo.
    state
        .terms
        .with(id, |h| h.tx.send(crate::state::TermCmd::Resize(100, 30)))
        .unwrap()
        .unwrap();
}

#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn conexion_sftp_cola_llavero_y_redirecciones() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let mut ui = fake_ui(&state);
    let c = conn(&state, &e).await;

    // SFTP: listar y subir/bajar por la cola.
    let s = sftp::sftp_open_op(&state, c).await.unwrap();
    let home = sftp::sftp_home_op(&state, s).await.unwrap();
    assert!(home.starts_with('/') && home.len() > 1, "{home}");
    let root = sftp::fs_list_op(&state, &FsRef::Remote { sftp: s }, "/")
        .await
        .unwrap();
    assert!(!root.is_empty());
    let local = tempfile::tempdir().unwrap();
    std::fs::write(local.path().join("up.txt"), b"datos de prueba").unwrap();
    let name = format!("friki-it-{}.txt", std::process::id());
    let root_s = local.path().to_string_lossy().into_owned();
    for (dir, src, dst) in [
        (Direction::Upload, "up.txt", name.as_str()),
        (Direction::Download, name.as_str(), "down.txt"),
    ] {
        sftp::xfer_enqueue_op(
            &state,
            s,
            &root_s,
            vec![XferJob {
                direction: dir,
                src: src.into(),
                dst: dst.into(),
                recursive: false,
            }],
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(v) = ui.recv().await {
                if v["type"] == "transfer" {
                    match v["ev"]["type"].as_str() {
                        Some("finished") => break,
                        Some("failed") => panic!("transferencia fallida: {v}"),
                        _ => {}
                    }
                }
            }
        })
        .await
        .expect("la transferencia no terminó");
    }
    assert_eq!(
        std::fs::read(local.path().join("down.txt")).unwrap(),
        b"datos de prueba"
    );
    sftp::fs_remove_op(&state, &FsRef::Remote { sftp: s }, &name, false)
        .await
        .unwrap();

    // Llavero: generar e instalar (la segunda vez ya estaba).
    let info = keys::key_generate_in(&friki_core::paths::keys_dir(), "it_key", "it", None).unwrap();
    let pubk = info.path;
    assert!(keys::key_install_op(&state, c, &pubk).await.unwrap());
    assert!(!keys::key_install_op(&state, c, &pubk).await.unwrap());

    // Redirección -L al propio sshd: se conecta por ella y llega su banner.
    let spec = Forward::Local {
        bind: "127.0.0.1".into(),
        port: 0,
        host: "127.0.0.1".into(),
        host_port: e.port,
    };
    let st = fwd::fwd_start_op(&state, c, spec).await.unwrap();
    assert!(st.active);
    assert_eq!(fwd::fwd_list_op(&state, c).unwrap().len(), 1);
    let mut tcp = tokio::net::TcpStream::connect(&st.listen).await.unwrap();
    let mut banner = [0u8; 4];
    tokio::time::timeout(Duration::from_secs(10), tcp.read_exact(&mut banner))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&banner, b"SSH-");
    let _ = tcp.shutdown().await;
    fwd::fwd_stop_op(&state, c, st.id).await.unwrap();
    assert!(fwd::fwd_list_op(&state, c).unwrap().is_empty());

    // Cerrar la conexión avisa a la UI y limpia las redirecciones.
    term::close_conn(&state, c, None).await;
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(v) = ui.recv().await {
            if v["type"] == "connClosed" {
                return v;
            }
        }
        Value::Null
    })
    .await
    .unwrap();
    assert_eq!(closed["conn"], c);
}

/// Redirecciones de la sesión (term_open las arranca): deben verse en `fwd_list`.
#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn redirecciones_de_la_sesion_se_registran() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let _ui = fake_ui(&state);
    let mut c = cfg(&e);
    c.forwards = vec![Forward::Local {
        bind: "127.0.0.1".into(),
        port: 0,
        host: "127.0.0.1".into(),
        host_port: e.port,
    }];
    let dir = tempfile::tempdir().unwrap();
    hosts::save_in(dir.path(), c, None).unwrap();
    let id = term::open_conn(&state, dir.path(), "it", false)
        .await
        .unwrap();
    let l = fwd::fwd_list_op(&state, id).unwrap();
    assert_eq!(l.len(), 1);
    assert!(l[0].active);
    term::close_conn(&state, id, None).await;
    assert!(state.fwds.lock().unwrap().get(&id).is_none());
}

#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn detecta_so_y_anota_metadatos() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let _ui = fake_ui(&state);
    let id = conn(&state, &e).await;
    // La detección corre en segundo plano: se espera a que aparezca en el fichero de metadatos.
    let path = friki_core::paths::config_dir().join("desktop-hosts.toml");
    let os = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Some(os) = crate::cmd::meta::load(&path)
                .get("it")
                .and_then(|m| m.os.clone())
            {
                break os;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("SO sin detectar");
    assert!(!os.is_empty(), "{os}");
    let m = crate::cmd::meta::load(&path);
    assert!(m["it"].connect_count >= 1 && m["it"].last_connected.is_some());
    term::close_conn(&state, id, None).await;
}

#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn ficha_del_host() {
    let Some(e) = env() else { return };
    let state = AppState::default();
    let _ui = fake_ui(&state);
    let c = conn(&state, &e).await;
    let i = info::host_info_op(&state.conn(c).unwrap()).await.unwrap();
    println!("{i:#?}");
    assert!(!i.os.is_empty() && !i.disks.is_empty());
    assert!(i.uptime_secs.is_some() && i.mem_pct.is_some() && i.cpus.is_some());
}

/// Host FTP con certificado autofirmado (`eval "$(scripts/test-ftpd.sh up)"`): pregunta contraseña y
/// huella, y la segunda vez ya no pregunta la huella.
#[tokio::test]
#[ignore = "requiere servidores de pruebas"]
async fn ftp_pregunta_la_huella_una_vez_y_comparte_la_conexion() {
    if std::env::var("FRIKI_TEST_FTP").is_err() {
        assert!(!required(), "FRIKI_TEST_REQUIRED=1 y falta FRIKI_TEST_FTP");
        eprintln!("omitida: falta FRIKI_TEST_FTP");
        return;
    }
    isolate();
    let state = AppState::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    state.subscribe(Channel::<AppEvent>::new(move |b| {
        let _ = tx.send(b);
        Ok(())
    }));
    let (st, (seen_tx, mut seen)) = (state.clone(), mpsc::unbounded_channel());
    tokio::spawn(async move {
        while let Some(InvokeResponseBody::Json(j)) = rx.recv().await {
            let v: Value = serde_json::from_str(&j).unwrap();
            if v["type"] != "prompt" {
                continue;
            }
            let kind = v["prompt"]["kind"].as_str().unwrap().to_string();
            let answer = if kind == "password" {
                serde_json::json!({"kind":"secret","value":"friki-prueba","remember":false})
            } else {
                serde_json::json!({"kind":"hostKey","decision":"acceptAndSave"})
            };
            let _ = seen_tx.send(kind);
            let id = v["id"].as_u64().unwrap();
            let _ = st
                .prompts
                .answer(id, serde_json::from_value(answer).unwrap());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let known = dir.path().join("known_ftp_hosts");
    let cfg = SessionConfig {
        name: "ftp".into(),
        protocol: friki_core::config::Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: 22221,
        user: Some("friki".into()),
        ..Default::default()
    };
    crate::cmd::ftp::connect(&state, &cfg, &known)
        .await
        .unwrap();
    let mut kinds = Vec::new();
    while let Ok(k) = seen.try_recv() {
        kinds.push(k);
    }
    assert_eq!(kinds, ["password", "hostKeyUnknown"]);
    crate::cmd::ftp::connect(&state, &cfg, &known)
        .await
        .unwrap();
    assert_eq!(seen.try_recv().unwrap(), "password");
    assert!(seen.try_recv().is_err(), "volvió a preguntar la huella");

    // Si el certificado cambia, avisa cada vez: aceptarlo no sustituye al recordado.
    let other = dir.path().join("otro");
    friki_core::cert_trust::remember(&other, "ftp-x509", "127.0.0.1", 22221, b"otro").unwrap();
    for _ in 0..2 {
        crate::cmd::ftp::connect(&state, &cfg, &other)
            .await
            .unwrap();
        assert_eq!(seen.try_recv().unwrap(), "password");
        assert_eq!(seen.try_recv().unwrap(), "hostKeyChanged");
    }

    // Anónimo y en claro: ni una pregunta. Por el mismo camino que usa la interfaz.
    let anon = SessionConfig {
        port: 22121,
        user: None,
        ftp_security: friki_core::config::FtpSecurity::Plain,
        ..cfg
    };
    hosts::save_in(dir.path(), anon, None).unwrap();
    let conn = term::open_conn(&state, dir.path(), "ftp", false)
        .await
        .unwrap();
    assert!(seen.try_recv().is_err());
    let id = sftp::sftp_open_op(&state, conn).await.unwrap();
    let list = sftp::fs_list_op(&state, &FsRef::Remote { sftp: id }, "/")
        .await
        .unwrap();
    assert_eq!(list[0].name, "publico.txt");
    // Lo que es de SSH no se ofrece, y cerrar la conexión se lleva la sesión de ficheros.
    assert!(state.conn(conn).is_err());
    term::close_conn(&state, conn, None).await;
    assert!(!state.sftps.contains(id));
}
