//! Hosts guardados (TOML en `sessions_dir`), importación de `~/.ssh/config` y avisos/respuestas globales.

use std::path::{Path, PathBuf};

use tauri::State;
use tauri::ipc::Channel;

use crate::dto::{AppEvent, ImportReport, PromptAnswer, PromptId, SavedHostKey, SavedHostKeys};
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;
use crate::state::AppState;
use friki_core::config::{self, Protocol, SessionConfig};
use friki_core::{known_hosts, paths};
use friki_xfer::safe_name;

#[tauri::command]
pub async fn app_subscribe(
    state: State<'_, AppState>,
    events: Channel<AppEvent>,
) -> Result<(), CmdError> {
    // Una sola vez por carga de página: lo que quede abierto es de la anterior.
    state.subscribe(events);
    super::lan::lan_stop().await;
    super::term::discard_sessions(&state).await;
    Ok(())
}

#[tauri::command]
pub fn prompt_answer(
    state: State<'_, AppState>,
    id: PromptId,
    answer: PromptAnswer,
) -> Result<(), CmdError> {
    state.prompts.answer(id, answer)
}

#[tauri::command]
pub async fn hosts_list() -> Result<HostList, CmdError> {
    let (hosts, errors) = config::load_sessions_with_errors(&paths::sessions_dir())?;
    let skipped = errors.iter().map(ToString::to_string).collect();
    Ok(HostList { hosts, skipped })
}

/// Hosts guardados y un aviso por cada fichero que no se ha podido leer.
#[derive(serde::Serialize)]
pub struct HostList {
    hosts: Vec<SessionConfig>,
    skipped: Vec<String>,
}

#[tauri::command]
pub async fn host_save(host: SessionConfig, previous_name: Option<String>) -> Result<(), CmdError> {
    let (name, prev) = (host.name.clone(), previous_name.clone());
    save_in(&paths::sessions_dir(), host, previous_name)?;
    if let Some(p) = prev.filter(|p| *p != name) {
        super::meta::on_renamed(&p, &name);
    }
    Ok(())
}

#[tauri::command]
pub async fn host_delete(state: State<'_, AppState>, name: String) -> Result<(), CmdError> {
    let failed = delete_in(&paths::sessions_dir(), &name, friki_core::secrets::delete)?;
    if let Some(e) = failed {
        state.emit(AppEvent::Notice {
            message: t!("hosts.password_not_forgotten", error = e),
        });
    }
    super::meta::on_deleted(&name);
    Ok(())
}

/// Cuenta del llavero que usará la conexión a este host. `None` = el protocolo no la pide.
fn host_account(h: &SessionConfig) -> Option<String> {
    let user = match h.protocol {
        Protocol::Ssh => h.user.clone().or_else(friki_ssh::default_user)?,
        Protocol::Rdp => h.user.clone().unwrap_or_default(),
        Protocol::Ftp => h.user.clone().filter(|u| !u.trim().is_empty())?,
        _ => return None,
    };
    Some(friki_core::secrets::password_account(
        &user, &h.host, h.port,
    ))
}

/// Guarda en el llavero la contraseña de un host ya guardado; sin contraseña, la olvida.
#[tauri::command]
pub async fn host_password_set(name: String, password: Option<String>) -> Result<(), CmdError> {
    let password = password.map(friki_ssh::Zeroizing::new);
    let host = find_in(&paths::sessions_dir(), &name)?;
    let account = host_account(&host).ok_or_else(|| CmdError::invalid(t!("hosts.no_password")))?;
    match password.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => friki_core::secrets::set(&account, p),
        None => friki_core::secrets::delete(&account),
    }
    .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))
}

#[tauri::command]
pub async fn hosts_import_ssh_config() -> Result<ImportReport, CmdError> {
    if cfg!(target_os = "android") {
        return crate::error::not_on_android(&t!("hosts.import_ssh_what"));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("hosts.no_home")))?;
    import_in(
        &paths::sessions_dir(),
        &PathBuf::from(home).join(".ssh").join("config"),
    )
}

/// Importa hosts de otras herramientas (`source`: `putty` | `securecrt` | `rdp` | `mremoteng` | `remmina`). Sin `path` abre el diálogo:
/// una carpeta para SecureCRT y un fichero para PuTTY. Si se cancela, no importa nada.
#[tauri::command]
pub async fn hosts_import(
    app: tauri::AppHandle,
    source: String,
    path: Option<String>,
) -> Result<ImportReport, CmdError> {
    if cfg!(target_os = "android") {
        return crate::error::not_on_android(&t!("hosts.import_other_what"));
    }
    // Solo estos dos orígenes se exponen en escritorio; el resto del enum no se usa aquí.
    let (fuente, carpeta) = match source.as_str() {
        "putty" => (friki_core::import::Source::Putty, false),
        "securecrt" => (friki_core::import::Source::SecureCrt, true),
        "rdp" => (friki_core::import::Source::Rdp, false),
        "mremoteng" => (friki_core::import::Source::MRemoteNg, false),
        // Carpeta (como SecureCRT); para un solo `.remmina`, `path` explícito.
        "remmina" => (friki_core::import::Source::Remmina, true),
        otro => return Err(CmdError::invalid(t!("hosts.bad_source", otro = otro))),
    };
    use friki_core::import::Source;
    let filtro = match fuente {
        Source::Rdp => Some((t!("hosts.rdp_filter"), "rdp")),
        Source::MRemoteNg => Some(("XML".to_string(), "xml")),
        _ => None,
    };
    let ruta = match path {
        Some(p) => PathBuf::from(p),
        None => match pick_import_path(&app, carpeta, filtro).await? {
            Some(p) => p,
            None => {
                return Ok(ImportReport {
                    added: 0,
                    warnings: vec![],
                });
            }
        },
    };
    let (importadas, avisos) = friki_core::import::import(fuente, &ruta)?;
    guardar_y_resumir(&paths::sessions_dir(), &importadas, avisos)
}

#[cfg(not(target_os = "android"))]
async fn pick_import_path(
    app: &tauri::AppHandle,
    carpeta: bool,
    filtro: Option<(String, &'static str)>,
) -> Result<Option<PathBuf>, CmdError> {
    use tauri_plugin_dialog::{DialogExt, FilePath};
    use tokio::sync::oneshot;
    let (tx, rx) = oneshot::channel();
    let cb = move |p: Option<FilePath>| {
        let _ = tx.send(p.and_then(|p| p.into_path().ok()));
    };
    let mut dialog = app.dialog().file();
    if let Some((nombre, ext)) = filtro {
        dialog = dialog.add_filter(nombre, &[ext]);
    }
    if carpeta {
        dialog.pick_folder(cb);
    } else {
        dialog.pick_file(cb);
    }
    Ok(rx.await.ok().flatten())
}

// Android no llega aquí (hosts_import corta antes); la función existe solo para compilar.
#[cfg(target_os = "android")]
async fn pick_import_path(
    _app: &tauri::AppHandle,
    _carpeta: bool,
    _filtro: Option<(String, &'static str)>,
) -> Result<Option<PathBuf>, CmdError> {
    Ok(None)
}

// ---- Lógica (recibe el directorio: las pruebas usan uno temporal) ----

pub fn list_in(dir: &Path) -> Result<Vec<SessionConfig>, CmdError> {
    Ok(config::load_sessions(dir)?)
}

/// Busca un host guardado por nombre.
pub fn find_in(dir: &Path, name: &str) -> Result<SessionConfig, CmdError> {
    list_in(dir)?
        .into_iter()
        .find(|h| h.name == name)
        .ok_or_else(|| CmdError::new(ErrorKind::Notfound, t!("hosts.not_found", name = name)))
}

/// Reglas comunes a los hosts guardados y a las conexiones rápidas (sin nombre).
pub fn validate(h: &SessionConfig) -> Result<(), CmdError> {
    if matches!(h.protocol, Protocol::Tn3270) {
        return Err(CmdError::new(ErrorKind::Unsupported, t!("hosts.tn3270")));
    }
    if h.port == 0 {
        return Err(CmdError::invalid(t!("hosts.bad_port")));
    }
    let red = matches!(
        h.protocol,
        Protocol::Ssh
            | Protocol::Telnet
            | Protocol::TelnetTls
            | Protocol::Raw
            | Protocol::Rdp
            | Protocol::Ftp
    );
    if red && h.host.trim().is_empty() {
        return Err(CmdError::invalid(t!("hosts.missing_host")));
    }
    // Se copian y se enseñan como comandos: un perfil ajeno no debe colar un retorno o un escape.
    let control = |s: &str| s.chars().any(char::is_control);
    if control(&h.host)
        || [&h.user, &h.proxy_jump]
            .into_iter()
            .flatten()
            .any(|s| control(s))
    {
        return Err(CmdError::invalid(t!("hosts.bad_chars")));
    }
    if h.mac
        .as_deref()
        .is_some_and(|m| super::tools::parse_mac(m).is_none())
    {
        return Err(CmdError::invalid(t!("hosts.bad_mac")));
    }
    if !friki_core::config::charset_valido(&h.encoding) {
        return Err(CmdError::invalid(t!(
            "hosts.bad_charset",
            encoding = h.encoding
        )));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<(), CmdError> {
    if safe_name(name) {
        Ok(())
    } else {
        Err(CmdError::invalid(t!("hosts.bad_name", name = name)))
    }
}

/// Crea o actualiza un host. Si cambia el nombre, borra el fichero anterior.
pub fn save_in(
    dir: &Path,
    mut host: SessionConfig,
    previous: Option<String>,
) -> Result<(), CmdError> {
    check_name(&host.name)?;
    validate(&host)?;
    host.folder = config::normalize_folder(&host.folder)
        .ok_or_else(|| CmdError::invalid(t!("hosts.bad_folder", folder = host.folder)))?;
    if let Some(prev) = previous.as_deref().filter(|p| *p != host.name) {
        check_name(prev)?;
        if prev.eq_ignore_ascii_case(&host.name) {
            // Solo cambia la capitalización: en un sistema sin distinguir mayúsculas el fichero
            // anterior es el mismo que el nuevo (el existente no es un conflicto). Se renombra
            // primero, que vale con o sin distinguir mayúsculas, y luego se guarda encima.
            match std::fs::rename(
                dir.join(format!("{prev}.toml")),
                dir.join(format!("{}.toml", host.name)),
            ) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            config::save_session(dir, &host)?;
            return Ok(());
        }
        if dir.join(format!("{}.toml", host.name)).exists() {
            return Err(CmdError::invalid(t!("hosts.exists", name = host.name)));
        }
        config::save_session(dir, &host)?;
        config::delete_session(dir, prev)?;
        return Ok(());
    }
    config::save_session(dir, &host)?;
    Ok(())
}

/// Borra el host y olvida con `forget` su contraseña. `Some` = borrado, pero el llavero falló.
pub fn delete_in(
    dir: &Path,
    name: &str,
    forget: impl FnOnce(&str) -> friki_core::Result<()>,
) -> Result<Option<friki_core::Error>, CmdError> {
    check_name(name)?;
    Ok(config::delete_session_and_password(
        dir,
        name,
        friki_ssh::default_user().as_deref(),
        forget,
    )?)
}

/// Claves guardadas en `known_hosts` para el host SSH `name`.
pub fn host_keys_in(dir: &Path, known_hosts: &Path, name: &str) -> Result<SavedHostKeys, CmdError> {
    let cfg = ssh_host(dir, name)?;
    Ok(removal_dto(known_hosts::removable_host_keys(
        known_hosts,
        &cfg.host,
        cfg.port,
    )?))
}

/// Retira solo las claves cuya huella ha confirmado el usuario. Devuelve las retiradas.
pub fn forget_host_keys_in(
    dir: &Path,
    known_hosts: &Path,
    name: &str,
    fingerprints: &[String],
) -> Result<SavedHostKeys, CmdError> {
    let cfg = ssh_host(dir, name)?;
    let mut keys = known_hosts::removable_host_keys(known_hosts, &cfg.host, cfg.port)?.keys;
    keys.retain(|k| fingerprints.contains(&k.fingerprint_sha256()));
    Ok(removal_dto(known_hosts::remove_host_keys(
        known_hosts,
        &cfg.host,
        cfg.port,
        &keys,
    )?))
}

fn ssh_host(dir: &Path, name: &str) -> Result<SessionConfig, CmdError> {
    let cfg = find_in(dir, name)?;
    if cfg.protocol != Protocol::Ssh {
        return Err(CmdError::invalid(t!("term.ssh_only")));
    }
    Ok(cfg)
}

fn removal_dto(r: known_hosts::HostRemoval) -> SavedHostKeys {
    SavedHostKeys {
        keys: r
            .keys
            .iter()
            .map(|k| SavedHostKey {
                algorithm: k.algorithm.clone(),
                fingerprint: k.fingerprint_sha256(),
            })
            .collect(),
        manual_lines: r.manual_lines,
    }
}

#[tauri::command]
pub async fn host_keys_saved(name: String) -> Result<SavedHostKeys, CmdError> {
    host_keys_in(&paths::sessions_dir(), &paths::known_hosts_file(), &name)
}

#[tauri::command]
pub async fn host_keys_forget(
    name: String,
    fingerprints: Vec<String>,
) -> Result<SavedHostKeys, CmdError> {
    forget_host_keys_in(
        &paths::sessions_dir(),
        &paths::known_hosts_file(),
        &name,
        &fingerprints,
    )
}

/// Importa `ssh_config` sin sobrescribir hosts existentes (como `sessions import-ssh-config`).
pub fn import_in(dir: &Path, ssh_config: &Path) -> Result<ImportReport, CmdError> {
    let (imported, warnings) = config::import_ssh_config_report(ssh_config)?;
    guardar_y_resumir(dir, &imported, warnings)
}

/// Guarda lo importado sin pisar y lo resume para la interfaz. Comparten `ssh_config` y
/// PuTTY/SecureCRT, así que el criterio de duplicados es el mismo en todos.
fn guardar_y_resumir(
    dir: &Path,
    importadas: &[SessionConfig],
    mut avisos: Vec<String>,
) -> Result<ImportReport, CmdError> {
    let g = config::guardar_importadas(dir, importadas, false, &mut avisos)?;
    if g.omitidas > 0 {
        avisos.push(t!("hosts.skipped", count = g.omitidas));
    }
    Ok(ImportReport {
        added: g.escritas,
        warnings: avisos,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_cuenta_del_host_es_la_que_pide_la_conexion() {
        let mut h = SessionConfig {
            host: "h".into(),
            port: 2222,
            user: Some("u".into()),
            protocol: Protocol::Ssh,
            ..Default::default()
        };
        assert_eq!(host_account(&h).as_deref(), Some("password:u@h:2222"));
        h.protocol = Protocol::Rdp;
        h.user = None;
        assert_eq!(host_account(&h).as_deref(), Some("password:@h:2222"));
        h.protocol = Protocol::Telnet;
        assert_eq!(host_account(&h), None);
    }

    fn host(name: &str) -> SessionConfig {
        SessionConfig {
            name: name.into(),
            host: "10.0.0.1".into(),
            port: 22,
            ..Default::default()
        }
    }

    #[test]
    fn valida_nombre_puerto_host_y_protocolo() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "..", "a/b", "a\\b", "x:y"] {
            assert_eq!(
                save_in(dir.path(), host(bad), None).unwrap_err().kind,
                ErrorKind::Invalid,
                "{bad:?}"
            );
        }
        let mut h = host("ok");
        h.port = 0;
        assert_eq!(
            save_in(dir.path(), h, None).unwrap_err().kind,
            ErrorKind::Invalid
        );
        let mut h = host("ok");
        h.host = " ".into();
        assert_eq!(
            save_in(dir.path(), h, None).unwrap_err().kind,
            ErrorKind::Invalid
        );
        for (addr, user) in [("a\u{1b}[201~b", None), ("a", Some("u\rreboot"))] {
            let mut h = host("ok");
            h.host = addr.into();
            h.user = user.map(Into::into);
            assert_eq!(validate(&h).unwrap_err().kind, ErrorKind::Invalid);
        }
        let mut h = host("ok");
        h.protocol = Protocol::Tn3270;
        assert_eq!(
            save_in(dir.path(), h, None).unwrap_err().kind,
            ErrorKind::Unsupported
        );
        assert!(list_in(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn normaliza_carpeta_y_rechaza_rutas() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = host("a");
        h.folder = "/clientes//acme/".into();
        save_in(dir.path(), h, None).unwrap();
        assert_eq!(list_in(dir.path()).unwrap()[0].folder, "clientes/acme");
        let mut h = host("b");
        h.folder = "clientes/../x".into();
        assert_eq!(
            save_in(dir.path(), h, None).unwrap_err().kind,
            ErrorKind::Invalid
        );
    }

    #[test]
    fn renombrar_borra_el_anterior_y_no_pisa() {
        let dir = tempfile::tempdir().unwrap();
        save_in(dir.path(), host("uno"), None).unwrap();
        save_in(dir.path(), host("otro"), None).unwrap();
        // Renombrar a un nombre ocupado: rechazo, nada se borra.
        let e = save_in(dir.path(), host("otro"), Some("uno".into())).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert_eq!(list_in(dir.path()).unwrap().len(), 2);
        // Renombrar a uno libre: el anterior desaparece.
        save_in(dir.path(), host("dos"), Some("uno".into())).unwrap();
        let names: Vec<_> = list_in(dir.path())
            .unwrap()
            .into_iter()
            .map(|h| h.name)
            .collect();
        assert_eq!(names, ["dos", "otro"]);
    }

    #[test]
    fn borrar_es_idempotente_y_valida_el_nombre() {
        let dir = tempfile::tempdir().unwrap();
        save_in(dir.path(), host("uno"), None).unwrap();
        let keep = |_: &str| -> friki_core::Result<()> { Ok(()) };
        delete_in(dir.path(), "uno", keep).unwrap();
        delete_in(dir.path(), "uno", keep).unwrap();
        assert!(list_in(dir.path()).unwrap().is_empty());
        assert_eq!(
            delete_in(dir.path(), "../uno", keep).unwrap_err().kind,
            ErrorKind::Invalid
        );
    }

    #[test]
    fn borrar_un_host_olvida_su_contrasena() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = host("uno");
        h.user = Some("ana".into());
        let account = friki_core::secrets::password_account("ana", &h.host, h.port);
        save_in(dir.path(), h, None).unwrap();
        let mut forgotten = Vec::new();
        delete_in(dir.path(), "uno", |a| {
            forgotten.push(a.to_string());
            Ok(())
        })
        .unwrap();
        assert_eq!(forgotten, [account]);
    }

    #[test]
    fn retirar_la_clave_guardada_solo_con_la_huella_confirmada() {
        let dir = tempfile::tempdir().unwrap();
        let h = host("uno");
        let known = dir.path().join("known_hosts");
        let key = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        let line = if h.port == 22 {
            format!("{} ssh-ed25519 {key}\n", h.host)
        } else {
            format!("[{}]:{} ssh-ed25519 {key}\n", h.host, h.port)
        };
        std::fs::write(&known, &line).unwrap();
        save_in(dir.path(), h, None).unwrap();
        let saved = host_keys_in(dir.path(), &known, "uno").unwrap();
        assert!(saved.keys[0].fingerprint.starts_with("SHA256:"));
        forget_host_keys_in(dir.path(), &known, "uno", &["SHA256:otra".into()]).unwrap();
        assert_eq!(std::fs::read_to_string(&known).unwrap(), line);
        let print = saved.keys[0].fingerprint.clone();
        forget_host_keys_in(dir.path(), &known, "uno", &[print]).unwrap();
        assert!(
            host_keys_in(dir.path(), &known, "uno")
                .unwrap()
                .keys
                .is_empty()
        );
    }

    #[test]
    fn importa_sin_pisar() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("ssh_config");
        std::fs::write(
            &cfg,
            "Host web\n  HostName 10.0.0.2\n  User root\n  Port 2222\n\nHost db\n  HostName 10.0.0.3\n",
        )
        .unwrap();
        let hosts = dir.path().join("sessions");
        let r = import_in(&hosts, &cfg).unwrap();
        assert_eq!(r.added, 2);
        let r = import_in(&hosts, &cfg).unwrap();
        assert_eq!(r.added, 0);
        assert!(r.warnings.iter().any(|w| w.contains("2 omitidas")));
        assert_eq!(find_in(&hosts, "web").unwrap().port, 2222);
    }
}
