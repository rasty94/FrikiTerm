//! Sesiones RDP (Escritorio remoto de Windows). El backend posee la conexión, como con SSH:
//! decodifica con `friki-rdp` y manda a la WebView solo los rectángulos que cambian, en binario
//! (`Channel<InvokeResponseBody>`); la vista los pinta en un `<canvas>`. Teclado y ratón vuelven
//! por `rdp_input`.

use tauri::State;
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::dto::{RdpEvent, RdpId, RdpInput};
use crate::error::CmdError;
use crate::state::AppState;

/// Conexión rápida: destino RDP sin host guardado (`DOMINIO\\usuario` va tal cual en `user`).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct RdpQuick {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
}

/// Abre la sesión RDP del host guardado `host` (o, con `quick`, la del destino rápido; `host` se ignora) con un escritorio de `width` x `height`. Vuelve
/// antes de conectar; el resultado llega por `events` (`connected`, `failed`...).
#[tauri::command]
pub async fn rdp_open(
    state: State<'_, AppState>,
    host: String,
    quick: Option<RdpQuick>,
    width: u16,
    height: u16,
    frames: Channel<InvokeResponseBody>,
    events: Channel<RdpEvent>,
) -> Result<RdpId, CmdError> {
    #[cfg(target_os = "android")]
    {
        let _ = (&state, &host, &quick, width, height, &frames, &events);
        crate::error::not_on_android("RDP")
    }
    #[cfg(all(not(target_os = "android"), not(feature = "rdp")))]
    {
        let _ = (&state, &host, &quick, width, height, &frames, &events);
        crate::error::unsupported(&crate::i18n::t!("rdp.not_built"))
    }
    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    {
        real::open(
            &state,
            &friki_core::paths::sessions_dir(),
            &host,
            quick,
            (width, height),
            frames,
            events,
        )
    }
}

#[tauri::command]
pub async fn rdp_input(
    state: State<'_, AppState>,
    id: RdpId,
    input: RdpInput,
) -> Result<(), CmdError> {
    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    {
        real::send(&state, id, input)
    }
    #[cfg(not(all(not(target_os = "android"), feature = "rdp")))]
    {
        let _ = (&state, id, &input);
        Err(CmdError::invalid(crate::i18n::t!("rdp.session_unknown")))
    }
}

/// Cierra todos los escritorios (recarga de la interfaz).
pub(crate) fn close_all(state: &AppState) {
    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    for id in state.rdps.ids() {
        real::close(state, id);
    }
    #[cfg(not(all(not(target_os = "android"), feature = "rdp")))]
    let _ = state;
}

/// Idempotente: cerrar un id desconocido no es error.
#[tauri::command]
pub async fn rdp_close(state: State<'_, AppState>, id: RdpId) -> Result<(), CmdError> {
    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    real::close(&state, id);
    #[cfg(not(all(not(target_os = "android"), feature = "rdp")))]
    let _ = (&state, id);
    Ok(())
}

#[cfg(all(not(target_os = "android"), feature = "rdp"))]
mod real {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use friki_core::config::{self, Protocol, RdpQuality, SessionConfig};
    use friki_core::paths;

    use crate::i18n::t;
    use friki_rdp::trust::CertTrust;
    use friki_rdp::{CertAsker, CertDecision, Drive, End, Error as RdpError, Event, Input, Params};
    use friki_session::{Asker, HostKeyDecision, Prompt, Reply};
    use tauri::ipc::{Channel, InvokeResponseBody};
    use tokio::sync::{mpsc, watch};
    use zeroize::Zeroizing;

    use super::super::hosts::find_in;
    use super::super::term::DeskAsker;
    use crate::dto::{RdpEvent, RdpId, RdpInput};
    use crate::error::{CmdError, ErrorKind};
    use crate::state::{AppState, RdpHandle};

    /// Tope por dimensión del escritorio remoto (el protocolo admite hasta 8192).
    const MAX_DIM: u16 = 8192;
    const MIN_DIM: u16 = 200;
    /// Intentos de contraseña (el primero puede salir del llavero).
    const MAX_ATTEMPTS: u32 = 3;

    pub fn open(
        state: &AppState,
        dir: &Path,
        host: &str,
        quick: Option<super::RdpQuick>,
        size: (u16, u16),
        frames: Channel<InvokeResponseBody>,
        events: Channel<RdpEvent>,
    ) -> Result<RdpId, CmdError> {
        let cfg = match quick {
            Some(q) => quick_config(q)?,
            None => find_in(dir, host)?,
        };
        if cfg.protocol != Protocol::Rdp {
            return Err(CmdError::invalid(t!("rdp.not_rdp")));
        }
        if cfg.host.trim().is_empty() {
            return Err(CmdError::invalid(t!("rdp.missing_host")));
        }
        let size = (
            size.0.clamp(MIN_DIM, MAX_DIM) & !1,
            size.1.clamp(MIN_DIM, MAX_DIM),
        );
        let (tx, rx) = mpsc::unbounded_channel();
        let (alive_tx, alive) = tokio::sync::watch::channel(());
        let id = state.rdps.insert(RdpHandle {
            tx,
            _alive: alive_tx,
        });
        tokio::spawn(run(
            state.clone(),
            id,
            dir.to_path_buf(),
            cfg,
            size,
            rx,
            frames,
            events,
            alive,
        ));
        Ok(id)
    }

    /// Configuración de una conexión rápida: los valores por defecto de un host RDP guardado (calidad
    /// `auto`, portapapeles compartido). Sin `name`: no existe en disco, así que no se recuerda perfil.
    pub(super) fn quick_config(q: super::RdpQuick) -> Result<SessionConfig, CmdError> {
        let host = q.host.trim();
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(CmdError::invalid(t!("rdp.bad_host")));
        }
        if q.port == 0 {
            return Err(CmdError::invalid(t!("rdp.bad_port")));
        }
        Ok(SessionConfig {
            host: host.into(),
            port: q.port,
            user: q.user.filter(|u| !u.trim().is_empty()),
            protocol: Protocol::Rdp,
            ..SessionConfig::default()
        })
    }

    pub fn send(state: &AppState, id: RdpId, input: RdpInput) -> Result<(), CmdError> {
        let input = match input {
            RdpInput::Key { code, down } => Input::Key { code, down },
            RdpInput::MouseMove { x, y } => Input::MouseMove { x, y },
            RdpInput::Button { button, down } => Input::Button { button, down },
            RdpInput::Wheel { vertical, delta } => Input::Wheel { vertical, delta },
            RdpInput::ReleaseAll => Input::ReleaseAll,
            RdpInput::Painted { frames, avg_ms } => Input::Painted { frames, avg_ms },
            RdpInput::Resize { width, height } => Input::Resize { width, height },
            RdpInput::Clipboard { text } => Input::Clipboard(text),
        };
        match state.rdps.with(id, |h| h.tx.send(input).is_ok()) {
            Some(true) => Ok(()),
            _ => Err(CmdError::invalid(t!("rdp.session_unknown"))),
        }
    }

    pub fn close(state: &AppState, id: RdpId) {
        if let Some(h) = state.rdps.remove(id) {
            let _ = h.tx.send(Input::Close);
        }
    }

    /// Pregunta al usuario por el certificado con el mismo diálogo que las claves de host de SSH.
    #[derive(Clone)]
    struct RdpAsker(DeskAsker, watch::Receiver<()>);

    impl CertAsker for RdpAsker {
        async fn ask(&self, trust: CertTrust, host: &str, port: u16) -> CertDecision {
            let (host, algorithm) = (host.to_string(), t!("rdp.tls_cert").to_string());
            let prompt = match trust {
                CertTrust::Unknown { fingerprint } => Prompt::HostKeyUnknown {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                },
                CertTrust::Changed {
                    fingerprint,
                    previous_fingerprint,
                } => Prompt::HostKeyChanged {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    previous_fingerprint,
                },
                // Conocido o revocado no se pregunta (la librería no llega a aquí).
                _ => return CertDecision::Reject,
            };
            match unless_closed(self.1.clone(), self.0.ask(prompt))
                .await
                .flatten()
            {
                Some(Reply::HostKey(HostKeyDecision::AcceptOnce)) => CertDecision::AcceptOnce,
                Some(Reply::HostKey(HostKeyDecision::AcceptAndSave)) => CertDecision::AcceptAndSave,
                _ => CertDecision::Reject,
            }
        }
    }

    fn pointer_event(p: friki_rdp::pointer::Pointer) -> RdpEvent {
        use friki_rdp::pointer::Pointer;
        match p {
            Pointer::Default => RdpEvent::PointerDefault,
            Pointer::Hidden => RdpEvent::PointerHidden,
            Pointer::Image {
                id,
                width,
                height,
                hot_x,
                hot_y,
                rgba,
            } => RdpEvent::PointerImage {
                id,
                width,
                height,
                hot_x,
                hot_y,
                rgba,
            },
        }
    }

    fn failed(e: RdpError) -> RdpEvent {
        let kind = match &e {
            RdpError::Auth(_) => ErrorKind::Auth,
            RdpError::CertRejected => ErrorKind::Hostkey,
            RdpError::Connect(_) => ErrorKind::Network,
            RdpError::Unsupported(_) => ErrorKind::Unsupported,
            RdpError::Protocol(_) => ErrorKind::Other,
        };
        RdpEvent::Failed {
            error: CmdError::new(kind, e.to_string()),
        }
    }

    /// `None` si el escritorio se cerró antes de que `f` terminara; al soltar `f` se retira su diálogo.
    pub(super) async fn unless_closed<T>(
        mut alive: watch::Receiver<()>,
        f: impl std::future::Future<Output = T>,
    ) -> Option<T> {
        tokio::select! {
            biased;
            _ = alive.changed() => None,
            r = f => Some(r),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        state: AppState,
        id: RdpId,
        dir: std::path::PathBuf,
        cfg: SessionConfig,
        size: (u16, u16),
        mut rx: mpsc::UnboundedReceiver<Input>,
        frames: Channel<InvokeResponseBody>,
        events: Channel<RdpEvent>,
        alive: watch::Receiver<()>,
    ) {
        let desk = DeskAsker::new(state.clone());
        let user = cfg.user.clone().unwrap_or_default();
        let last_level: Arc<Mutex<Option<RdpQuality>>> = Arc::default();
        // Con `rdp_via` la sesión SSH del bastión se abre una vez y vive mientras dure el escritorio
        // (no por cada intento de contraseña).
        let bastion = match cfg.rdp_via.as_deref() {
            Some(via) => {
                match unless_closed(alive.clone(), open_bastion(&state, &dir, via)).await {
                    None => return,
                    Some(Ok(conn)) => Some(conn),
                    Some(Err(error)) => {
                        state.rdps.remove(id);
                        let _ = events.send(RdpEvent::Failed { error });
                        return;
                    }
                }
            }
            None => None,
        };
        let mut attempts = 0;
        let outcome = loop {
            attempts += 1;
            // El llavero se consulta en el primer intento; los siguientes van a la interfaz.
            let ask = desk.ask(Prompt::Password {
                user: user.clone(),
                host: cfg.host.clone(),
                port: cfg.port,
            });
            let password = match unless_closed(alive.clone(), ask).await.flatten() {
                Some(Reply::Secret(Some(p))) => p,
                _ => break Err(RdpError::Auth(t!("rdp.no_password"))),
            };
            let params = Params {
                host: cfg.host.clone(),
                port: cfg.port,
                user: user.clone(),
                password: Zeroizing::new(password.to_string()),
                width: size.0,
                height: size.1,
                quality: cfg.rdp_quality,
                last_profile: cfg.rdp_last_profile,
                known_hosts: paths::known_rdp_hosts_file(),
                connect_timeout: Duration::from_secs(cfg.connect_timeout_secs.max(1)),
                clipboard: cfg.rdp_clipboard,
                audio: cfg.rdp_audio,
                drive: cfg.rdp_drive.clone().map(|path| Drive {
                    path,
                    writable: cfg.rdp_drive_write,
                }),
            };
            let clipboard = cfg.rdp_clipboard;
            let (frames, events_tx, desk_c, last) = (
                frames.clone(),
                events.clone(),
                desk.clone(),
                last_level.clone(),
            );
            let asker = RdpAsker(desk.clone(), alive.clone());
            let emit = move |ev: Event| match ev {
                Event::Connected {
                    width,
                    height,
                    negotiated,
                } => {
                    // Autenticó: ahora sí se guarda la contraseña si el usuario lo pidió.
                    desk_c.commit();
                    events_tx
                        .send(RdpEvent::Connected {
                            width,
                            height,
                            negotiated: negotiated.label().into(),
                            clipboard,
                        })
                        .is_ok()
                }
                Event::Frame(batch) => frames.send(InvokeResponseBody::Raw(batch)).is_ok(),
                // Por el canal de lotes, para que no se desordene con los fotogramas.
                Event::Resized { width, height } => frames
                    .send(InvokeResponseBody::Raw(friki_rdp::rects::encode_resize(
                        width, height,
                    )))
                    .is_ok(),
                Event::DynamicResize(dynamic) => {
                    events_tx.send(RdpEvent::Display { dynamic }).is_ok()
                }
                Event::ClipboardText(text) => events_tx.send(RdpEvent::Clipboard { text }).is_ok(),
                Event::Stats(s) => events_tx
                    .send(RdpEvent::Stats {
                        negotiated: s.negotiated.into(),
                        level: s.level.into(),
                        auto: s.auto,
                        fps: s.fps,
                        rtt_ms: s.rtt_ms,
                        kbps: s.kbps,
                    })
                    .is_ok(),
                Event::Pointer(p) => events_tx.send(pointer_event(p)).is_ok(),
                Event::Ended { level } => {
                    *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(level.as_quality());
                    true
                }
            };
            let r = match &bastion {
                None => friki_rdp::run(params, asker, &mut rx, emit).await,
                Some(conn) => {
                    let t0 = Instant::now();
                    let timeout = Duration::from_secs(cfg.connect_timeout_secs.max(1));
                    match tokio::time::timeout(timeout, conn.open_tcpip(&cfg.host, cfg.port)).await
                    {
                        Ok(Ok(stream)) => {
                            // El certificado se guarda con el host RDP real (no con la dirección local).
                            let local = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
                            let rtt = t0.elapsed();
                            friki_rdp::run_over(stream, local, rtt, params, asker, &mut rx, emit)
                                .await
                        }
                        Ok(Err(e)) => Err(RdpError::Connect(e.to_string())),
                        Err(_) => Err(RdpError::Connect(t!("rdp.bastion_timeout"))),
                    }
                }
            };
            match r {
                Err(RdpError::Auth(_)) if attempts < MAX_ATTEMPTS => continue,
                other => break other,
            }
        };
        state.rdps.remove(id);
        if let Some(conn) = bastion {
            let _ = conn.close().await;
        }
        // En `auto` se recuerda el último perfil para negociar con él la próxima vez.
        if cfg.rdp_quality == RdpQuality::Auto
            && !cfg.name.is_empty()
            && let Some(level) = *last_level.lock().unwrap_or_else(|e| e.into_inner())
        {
            remember_profile(&dir, &cfg.name, level);
        }
        let _ = events.send(match outcome {
            Ok(End::Closed) => RdpEvent::Closed { reason: None },
            Ok(End::Server(reason)) => RdpEvent::Closed {
                reason: Some(reason),
            },
            Err(e) => failed(e),
        });
    }

    /// Abre la sesión SSH del bastión `via` (una sesión guardada) con la misma verificación de clave y
    /// autenticación que cualquier conexión SSH. Su contraseña se recuerda solo si autentica.
    async fn open_bastion(
        state: &AppState,
        dir: &Path,
        via: &str,
    ) -> Result<friki_ssh::Connection, CmdError> {
        let cfg = find_in(dir, via)?;
        if cfg.protocol != Protocol::Ssh {
            return Err(CmdError::invalid(t!("rdp.bastion_not_ssh")));
        }
        let cfg = crate::cmd::settings::current().apply_ssh(cfg);
        let asker = DeskAsker::new(state.clone());
        let conn =
            friki_session::connect_ssh(asker.clone(), &cfg, paths::known_hosts_file()).await?;
        asker.commit();
        Ok(conn)
    }

    /// Guarda `rdp_last_profile` releyendo el host, para no pisar lo que el usuario haya editado.
    fn remember_profile(dir: &Path, name: &str, level: RdpQuality) {
        if let Ok(mut cfg) = find_in(dir, name)
            && cfg.rdp_last_profile != Some(level)
        {
            cfg.rdp_last_profile = Some(level);
            // Si no se puede escribir, no pasa nada: solo se pierde la preferencia.
            let _ = config::save_session(dir, &cfg);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::dto::RdpInput;

    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    #[test]
    fn la_conexion_rapida_lleva_los_valores_por_defecto_y_valida() {
        use friki_core::config::{Protocol, RdpQuality};
        let q = |host: &str, port, user: Option<&str>| super::RdpQuick {
            host: host.into(),
            port,
            user: user.map(Into::into),
        };
        let c = super::real::quick_config(q("pc", 3389, Some("DOM\\ana"))).unwrap();
        assert_eq!(c.protocol, Protocol::Rdp);
        assert_eq!((c.host.as_str(), c.port), ("pc", 3389));
        assert_eq!(c.user.as_deref(), Some("DOM\\ana"));
        assert_eq!(c.rdp_quality, RdpQuality::Auto);
        assert!(c.rdp_clipboard && c.name.is_empty());
        assert!(super::real::quick_config(q("", 3389, None)).is_err());
        assert!(super::real::quick_config(q("a b", 3389, None)).is_err());
        assert!(super::real::quick_config(q("pc", 0, None)).is_err());
    }

    /// Lo que envía la vista (`api.ts`): campos en camelCase y `type` como etiqueta.
    #[test]
    fn la_entrada_de_la_vista_se_deserializa() {
        let k: RdpInput =
            serde_json::from_str(r#"{"type":"key","code":"KeyA","down":true}"#).unwrap();
        assert_eq!(
            k,
            RdpInput::Key {
                code: "KeyA".into(),
                down: true
            }
        );
        let w: RdpInput =
            serde_json::from_str(r#"{"type":"wheel","vertical":true,"delta":-120}"#).unwrap();
        assert_eq!(
            w,
            RdpInput::Wheel {
                vertical: true,
                delta: -120
            }
        );
        let p: RdpInput =
            serde_json::from_str(r#"{"type":"painted","frames":3,"avgMs":1.5}"#).unwrap();
        assert_eq!(
            p,
            RdpInput::Painted {
                frames: 3,
                avg_ms: 1.5
            }
        );
        assert_eq!(
            serde_json::from_str::<RdpInput>(r#"{"type":"releaseAll"}"#).unwrap(),
            RdpInput::ReleaseAll
        );
        assert_eq!(
            serde_json::from_str::<RdpInput>(r#"{"type":"resize","width":1280,"height":720}"#)
                .unwrap(),
            RdpInput::Resize {
                width: 1280,
                height: 720
            }
        );
        assert_eq!(
            serde_json::from_str::<RdpInput>(r#"{"type":"clipboard","text":"hola"}"#).unwrap(),
            RdpInput::Clipboard {
                text: "hola".into()
            }
        );
        assert!(serde_json::from_str::<RdpInput>(r#"{"type":"nada"}"#).is_err());
    }

    #[test]
    fn los_eventos_salen_en_camel_case() {
        let e = crate::dto::RdpEvent::Stats {
            negotiated: "medium".into(),
            level: "low".into(),
            auto: true,
            fps: 12,
            rtt_ms: Some(40),
            kbps: 800,
        };
        let v = serde_json::to_value(e).unwrap();
        assert_eq!(v["type"], "stats");
        assert_eq!(v["rttMs"], 40);
        let d = serde_json::to_value(crate::dto::RdpEvent::Display { dynamic: true }).unwrap();
        assert_eq!(
            (d["type"].as_str(), d["dynamic"].as_bool()),
            (Some("display"), Some(true))
        );
        let c = serde_json::to_value(crate::dto::RdpEvent::Clipboard { text: "x".into() }).unwrap();
        assert_eq!(
            (c["type"].as_str(), c["text"].as_str()),
            (Some("clipboard"), Some("x"))
        );
    }

    #[cfg(all(not(target_os = "android"), feature = "rdp"))]
    #[tokio::test]
    async fn cerrar_el_escritorio_cancela_la_contrasena_pendiente() {
        use crate::dto::{AppEvent, Prompt};
        use crate::state::{AppState, RdpHandle};
        use std::time::Duration;
        use tauri::ipc::{Channel, InvokeResponseBody};

        let state = AppState::default();
        let (etx, mut events) = tokio::sync::mpsc::unbounded_channel();
        state.subscribe(Channel::<AppEvent>::new(move |b| {
            let InvokeResponseBody::Json(j) = b else {
                return Ok(());
            };
            let _ = etx.send(j);
            Ok(())
        }));
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let (alive_tx, alive) = tokio::sync::watch::channel(());
        let id = state.rdps.insert(RdpHandle {
            tx,
            _alive: alive_tx,
        });
        let st = state.clone();
        let waiting = tokio::spawn(async move {
            let prompt = Prompt::Passphrase {
                key_path: "k".into(),
            };
            super::real::unless_closed(alive, st.ask(prompt, Duration::from_secs(60))).await
        });
        assert!(events.recv().await.unwrap().contains(r#""prompt""#));
        super::real::close(&state, id);
        let r = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        assert!(r.expect("sigue esperando").unwrap().is_none());
        assert!(events.recv().await.unwrap().contains("promptDone"));
    }
}
