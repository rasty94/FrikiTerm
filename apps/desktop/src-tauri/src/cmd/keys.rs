//! Llavero (claves SSH), snippets y barras de botones.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use russh::keys::ssh_key::{HashAlg, PrivateKey, PublicKey};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

use crate::cmd::sftp::home;
use crate::dto::{ButtonBar, ButtonRef, ConnId, KeyInfo, Snippet};
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;
use crate::state::AppState;

/// Tope para ficheros de clave y de snippets (no confiar en el tamaño).
const MAX_KEY_FILE: u64 = 64 * 1024;
const MAX_SNIPPETS_FILE: u64 = 512 * 1024;
const MAX_SNIPPETS: usize = 500;
const MAX_SNIPPET_CMD: usize = 8192;

/// Nombre de fichero de clave: sin separadores y sin `.pub` (si no, `keys_list` la vería como pública).
fn check_key_name(name: &str) -> Result<(), CmdError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && !name.ends_with(".pub")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(CmdError::invalid(t!("keys.bad_key_name")))
    }
}

fn write_new(path: &Path, data: &[u8]) -> Result<(), CmdError> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)?.write_all(data)?;
    Ok(())
}

/// Carpetas que se escanean: `~/.ssh` (si hay directorio personal; en Android no) y `config_dir/keys`.
fn scan_dirs() -> Vec<PathBuf> {
    let ssh = home().ok().map(|h| h.join(".ssh"));
    ssh.into_iter()
        .chain([friki_core::paths::keys_dir()])
        .collect()
}

/// Cifrada según el propio fichero; sin privada o ilegible, `false`.
fn is_encrypted(private: &Path) -> bool {
    let small = fs::metadata(private).is_ok_and(|m| m.len() <= MAX_KEY_FILE);
    small
        && fs::read_to_string(private)
            .ok()
            .and_then(|t| PrivateKey::from_openssh(&t).ok())
            .is_some_and(|k| k.is_encrypted())
}

/// Datos públicos de un `.pub`; `None` si no es una clave pública OpenSSH.
fn key_info(pub_path: &Path) -> Option<KeyInfo> {
    // `<clave>-cert.pub` es el certificado de una clave, no una clave más.
    if pub_path.to_str()?.ends_with("-cert.pub")
        || !fs::metadata(pub_path).is_ok_and(|m| m.len() <= MAX_KEY_FILE)
    {
        return None;
    }
    let text = fs::read_to_string(pub_path).ok()?;
    let key = PublicKey::from_openssh(text.trim()).ok()?;
    let private = pub_path.to_str()?.strip_suffix(".pub")?;
    Some(KeyInfo {
        path: pub_path.to_string_lossy().into_owned(),
        algorithm: key.algorithm().as_str().to_string(),
        comment: key.comment().to_string(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        encrypted: is_encrypted(Path::new(private)),
    })
}

fn scan(dirs: &[PathBuf]) -> Vec<KeyInfo> {
    let mut out: Vec<KeyInfo> = dirs
        .iter()
        .filter_map(|d| fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(".pub")) && p.is_file())
        .filter_map(|p| key_info(&p))
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn keys_list_op() -> Result<Vec<KeyInfo>, CmdError> {
    Ok(scan(&scan_dirs()))
}

/// La clave a instalar tiene que venir de `keys_list`: nada de rutas libres.
fn find_key<'a>(list: &'a [KeyInfo], path: &str) -> Result<&'a KeyInfo, CmdError> {
    list.iter()
        .find(|k| k.path == path)
        .ok_or_else(|| CmdError::invalid(t!("keys.not_listed")))
}

pub fn key_generate_in(
    dir: &Path,
    name: &str,
    comment: &str,
    passphrase: Option<&str>,
) -> Result<KeyInfo, CmdError> {
    check_key_name(name)?;
    if comment.len() > 256 || comment.chars().any(char::is_control) {
        return Err(CmdError::invalid(t!("keys.bad_comment")));
    }
    let path = dir.join(name);
    if path.exists() {
        return Err(CmdError::invalid(t!("keys.key_exists")));
    }
    let mut pub_path = path.clone().into_os_string();
    pub_path.push(".pub");
    friki_ssh::keys::generate_ed25519(&path, comment, passphrase)?;
    key_info(Path::new(&pub_path))
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("keys.generated_unreadable")))
}

#[tauri::command]
pub async fn keys_list(_state: State<'_, AppState>) -> Result<Vec<KeyInfo>, CmdError> {
    keys_list_op()
}

#[tauri::command]
pub async fn key_generate(
    _state: State<'_, AppState>,
    name: String,
    comment: String,
    passphrase: Option<Zeroizing<String>>,
) -> Result<KeyInfo, CmdError> {
    key_generate_in(
        &friki_core::paths::keys_dir(),
        &name,
        &comment,
        passphrase.as_ref().map(|p| p.as_str()),
    )
}

/// Copia una privada OpenSSH a `keys_dir` (0600) y deriva su `.pub`. Rechaza lo que no sea clave.
pub fn key_import_in(dir: &Path, src: &Path) -> Result<KeyInfo, CmdError> {
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CmdError::invalid(t!("keys.bad_name")))?;
    check_key_name(name)?;
    let md = fs::metadata(src)?;
    if !md.is_file() || md.len() > MAX_KEY_FILE {
        return Err(CmdError::invalid(t!("keys.not_key_file")));
    }
    key_import_text(dir, name, &Zeroizing::new(fs::read_to_string(src)?))
}

/// Como `key_import_in`, con el contenido ya leído (Android lo lee de un `content://`).
pub fn key_import_text(dir: &Path, name: &str, text: &str) -> Result<KeyInfo, CmdError> {
    check_key_name(name)?;
    let key =
        PrivateKey::from_openssh(text).map_err(|_| CmdError::invalid(t!("keys.not_openssh")))?;
    let public = key
        .public_key()
        .to_openssh()
        .map_err(|_| CmdError::invalid(t!("keys.pub_not_derivable")))?;

    fs::create_dir_all(dir)?;
    let dst = dir.join(name);
    if dst.exists() {
        return Err(CmdError::invalid(t!("keys.key_exists")));
    }
    let mut pub_path = dst.clone().into_os_string();
    pub_path.push(".pub");
    let pub_path = PathBuf::from(pub_path);
    write_new(&dst, text.as_bytes())?;
    write_new(&pub_path, format!("{public}\n").as_bytes())?;
    key_info(&pub_path)
        .ok_or_else(|| CmdError::new(ErrorKind::Other, t!("keys.imported_unreadable")))
}

#[tauri::command]
pub async fn key_import(app: AppHandle) -> Result<Option<KeyInfo>, CmdError> {
    #[cfg(target_os = "android")]
    return Ok(android::import_picked(&app).await?.map(|(info, _)| info));
    #[cfg(not(target_os = "android"))]
    {
        let Some(src) = crate::cmd::sftp::pick(&app, false).await else {
            return Ok(None);
        };
        key_import_in(&friki_core::paths::keys_dir(), &src).map(Some)
    }
}

/// Nombre para una clave que llega por `content://`: el último tramo de la URI ya decodificado
/// (`…/document/primary%3ADownload%2Fid_ed25519` -> `id_ed25519`). Si no sirve (o es un id
/// numérico del proveedor), `clave`; si está cogido, se le añade `-2`, `-3`…
pub fn import_name(uri: &str, taken: impl Fn(&str) -> bool) -> String {
    let last = uri.rsplit('/').next().unwrap_or_default();
    let bytes = last.as_bytes();
    let mut dec = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(b)) => {
                dec.push(b);
                i += 3;
            }
            (b, _) => {
                dec.push(b);
                i += 1;
            }
        }
    }
    let dec = String::from_utf8_lossy(&dec);
    unique_name(&dec, taken)
}

/// Nombre de clave a partir de un candidato (nombre real del fichero o tramo de URI): solo se
/// queda con el último componente (`/` y `:` no pasan), y si no es válido o es numérico, `clave`.
/// Si está cogido, se le añade `-2`, `-3`…
pub fn unique_name(cand: &str, taken: impl Fn(&str) -> bool) -> String {
    let cand = cand.rsplit(['/', ':']).next().unwrap_or_default();
    let base = if check_key_name(cand).is_ok() && !cand.chars().all(|c| c.is_ascii_digit()) {
        cand.to_string()
    } else {
        "clave".to_string()
    };
    let mut name = base.clone();
    let mut n = 2;
    while taken(&name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// Android: `moveTaskToBack` (la app sigue viva en segundo plano). En escritorio, no-op.
#[tauri::command]
pub fn app_to_back(_app: AppHandle) -> Result<(), CmdError> {
    #[cfg(target_os = "android")]
    android::to_back(&_app)?;
    Ok(())
}

#[cfg(target_os = "android")]
pub mod android {
    use super::*;
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::FsExt;

    struct NamePlugin(tauri::plugin::PluginHandle<tauri::Wry>);

    #[derive(Serialize)]
    struct NameArgs<'a> {
        uri: &'a str,
    }

    #[derive(Deserialize)]
    struct NameReply {
        name: Option<String>,
    }

    /// Plugin Android propio (`NamePlugin.kt`): `OpenableColumns.DISPLAY_NAME` de una URI. Ni el
    /// plugin dialog ni el fs devuelven el nombre del fichero. Se llama desde Rust, sin ACL.
    pub fn name_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
        tauri::plugin::Builder::new("friki-names")
            .setup(|app, api| {
                use tauri::Manager;
                let h = api.register_android_plugin("io.github.rasty94.frikiterm", "NamePlugin")?;
                app.manage(NamePlugin(h));
                let _ = APP.set(app.clone());
                Ok(())
            })
            .build()
    }

    // Para `keep_alive`, que se llama desde las tareas de terminal (sin `AppHandle`).
    static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();
    static KEEP_ALIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[derive(Serialize)]
    struct KeepAliveArgs {
        count: usize,
        // Textos de la notificación en el idioma de la app (los recursos de Android siguen al sistema).
        channel: String,
        text: String,
    }

    /// Servicio en primer plano mientras haya terminales abiertas (`KeepAliveService.kt`): sin él,
    /// Android corta la red de la app a los pocos segundos en segundo plano.
    pub fn keep_alive(count: impl FnOnce() -> usize) {
        use tauri::Manager;
        let Some(h) = APP.get().and_then(|a| a.try_state::<NamePlugin>()) else {
            return;
        };
        // Cuenta y llamada bajo el mismo cerrojo: el último en llamar deja el estado real.
        let _g = KEEP_ALIVE.lock().unwrap_or_else(|e| e.into_inner());
        let count = count();
        let text = if count == 1 {
            t!("android.sessions_one")
        } else {
            t!("android.sessions_many", n = count)
        };
        let args = KeepAliveArgs {
            count,
            channel: t!("android.channel"),
            text,
        };
        if let Err(e) =
            h.0.run_mobile_plugin::<serde_json::Value>("keepAlive", args)
        {
            eprintln!("{}", t!("keys.foreground_service", count = count, e = e));
        }
    }

    pub fn to_back(app: &AppHandle) -> Result<(), CmdError> {
        use tauri::Manager;
        let h = app
            .try_state::<NamePlugin>()
            .ok_or_else(|| CmdError::unsupported("moveTaskToBack"))?;
        h.0.run_mobile_plugin::<serde_json::Value>("moveTaskToBack", ())
            .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?;
        Ok(())
    }

    fn display_name(app: &AppHandle, uri: &str) -> Option<String> {
        use tauri::Manager;
        let h = app.try_state::<NamePlugin>()?;
        let r: NameReply =
            h.0.run_mobile_plugin("getDisplayName", NameArgs { uri })
                .ok()?;
        r.name.filter(|n| !n.is_empty())
    }

    /// El selector de Android devuelve un `content://`, no una ruta: se lee con el plugin fs y
    /// la clave se copia al almacén de la app. Devuelve su ficha y la ruta de la privada.
    pub async fn import_picked(app: &AppHandle) -> Result<Option<(KeyInfo, PathBuf)>, CmdError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().pick_file(move |p| {
            let _ = tx.send(p);
        });
        let Some(fp) = rx.await.ok().flatten() else {
            return Ok(None);
        };
        let dir = friki_core::paths::keys_dir();
        let uri = fp.to_string();
        let taken = |n: &str| dir.join(n).exists();
        // Nombre real (ContentResolver); si falla, el tramo de la URI como hasta ahora.
        let name = match display_name(app, &uri) {
            Some(real) => unique_name(&real, taken),
            None => import_name(&uri, taken),
        };
        let bytes = Zeroizing::new(app.fs().read(fp)?);
        if bytes.len() as u64 > MAX_KEY_FILE {
            return Err(CmdError::invalid(t!("keys.not_key_file")));
        }
        let text =
            std::str::from_utf8(&bytes).map_err(|_| CmdError::invalid(t!("keys.not_openssh")))?;
        let info = key_import_text(&dir, &name, text)?;
        Ok(Some((info, dir.join(&name))))
    }
}

/// Instala la clave pública (de `keys_list`) en el `authorized_keys` remoto. `false` = ya estaba.
#[tauri::command]
pub async fn key_install(
    state: State<'_, AppState>,
    conn: ConnId,
    key_path: String,
) -> Result<bool, CmdError> {
    key_install_op(&state, conn, &key_path).await
}

pub async fn key_install_op(
    state: &AppState,
    conn: ConnId,
    key_path: &str,
) -> Result<bool, CmdError> {
    let c = state.conn(conn)?;
    let list = keys_list_op()?;
    let key = find_key(&list, key_path)?;
    let line = friki_session::pubkey::read_pubkey(Path::new(&key.path))
        .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?
        .ok_or_else(|| CmdError::invalid(t!("keys.not_public_key")))?;
    friki_session::pubkey::install(&c, &line)
        .await
        .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))
}

// ------------------------------------------------------------------ snippets

/// Formato del fichero: `[[snippet]] name = "..." command = "..."`.
#[derive(Serialize, Deserialize, Default)]
struct SnippetsFile {
    #[serde(default, rename = "snippet")]
    snippets: Vec<Snippet>,
}

fn check_snippets(list: &[Snippet]) -> Result<(), CmdError> {
    if list.len() > MAX_SNIPPETS {
        return Err(CmdError::invalid(t!("keys.too_many_snippets")));
    }
    let mut names = std::collections::HashSet::new();
    for s in list {
        let name = s.name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err(CmdError::invalid(t!("keys.bad_snippet_name")));
        }
        if !names.insert(name) {
            return Err(CmdError::invalid(t!("keys.dup_name", name = name)));
        }
        if s.command.trim().is_empty()
            || s.command.len() > MAX_SNIPPET_CMD
            || s.command.contains('\0')
        {
            return Err(CmdError::invalid(t!("keys.bad_snippet_cmd")));
        }
    }
    Ok(())
}

pub fn snippets_load(path: &Path) -> Result<Vec<Snippet>, CmdError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    if fs::metadata(path)?.len() > MAX_SNIPPETS_FILE {
        return Err(CmdError::invalid(t!("keys.snippets_too_big")));
    }
    let text = fs::read_to_string(path)?;
    let file: SnippetsFile =
        toml::from_str(&text).map_err(|e| CmdError::invalid(t!("keys.snippets_parse", e = e)))?;
    check_snippets(&file.snippets)?;
    Ok(file.snippets)
}

/// Escritura atómica: temporal 0600 junto al destino y `rename`.
pub fn snippets_store(path: &Path, list: &[Snippet]) -> Result<(), CmdError> {
    check_snippets(list)?;
    let text = toml::to_string_pretty(&SnippetsFile {
        snippets: list.to_vec(),
    })
    .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let _ = fs::remove_file(&tmp);
    write_new(&tmp, text.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[tauri::command]
pub async fn snippets_list(_state: State<'_, AppState>) -> Result<Vec<Snippet>, CmdError> {
    snippets_load(&friki_core::paths::snippets_file())
}

#[tauri::command]
pub async fn snippets_save(
    _state: State<'_, AppState>,
    snippets: Vec<Snippet>,
) -> Result<(), CmdError> {
    snippets_store(&friki_core::paths::snippets_file(), &snippets)
}

// ------------------------------------------------------------------ barras de botones

const MAX_BARS: usize = 50;
const MAX_BUTTONS: usize = 100;
const MAX_BAR_TEXT: usize = 64;
const MAX_BUTTON_TEXT: usize = 1024;

/// Barras de ejemplo mientras no exista `buttonbars.toml` (guardar, aunque sea vacío, las sustituye).
fn example_bars() -> Vec<ButtonBar> {
    let b = |label: &str, text: &str, newline: bool| ButtonRef {
        label: label.into(),
        snippet: String::new(),
        text: text.into(),
        newline,
    };
    let bar = |name: &str, buttons: Vec<ButtonRef>| ButtonBar {
        name: name.into(),
        buttons,
    };
    vec![
        bar(
            "Linux",
            vec![
                b("Uptime", "uptime", true),
                b(&t!("keys.bar_disk"), "df -h", true),
                b(&t!("keys.bar_memory"), "free -h", true),
                b(&t!("keys.bar_processes"), "top", true),
                b("Ctrl+C", "\\x03", false),
                b(&t!("keys.bar_clear"), "clear", true),
            ],
        ),
        bar(
            &t!("keys.bar_network"),
            vec![
                b("IPs", "ip -br addr", true),
                b(&t!("keys.bar_routes"), "ip route", true),
                b(&t!("keys.bar_ports"), "ss -tulpn", true),
                b("DNS", "cat /etc/resolv.conf", true),
            ],
        ),
        bar(
            "Docker",
            vec![
                b(&t!("keys.bar_containers"), "docker ps", true),
                b(&t!("keys.bar_images"), "docker images", true),
                b(&t!("keys.bar_space"), "docker system df", true),
            ],
        ),
    ]
}

/// Formato del fichero: `[[bar]] name = "..." [[bar.buttons]] label = "..." snippet = "..." newline = true`.
#[derive(Serialize, Deserialize, Default)]
struct ButtonBarsFile {
    #[serde(default, rename = "bar")]
    bars: Vec<ButtonBar>,
}

/// Mismas reglas que `validateButtonBars` de `src/lib/buttonbar-logic.ts`.
fn check_text(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.chars().count() <= MAX_BAR_TEXT && !t.chars().any(char::is_control)
}

fn check_button_bars(list: &[ButtonBar]) -> Result<(), CmdError> {
    if list.len() > MAX_BARS {
        return Err(CmdError::invalid(t!("keys.too_many_bars")));
    }
    let mut names = std::collections::HashSet::new();
    for bar in list {
        let name = bar.name.trim();
        if !check_text(name) {
            return Err(CmdError::invalid(t!("keys.bad_bar_name")));
        }
        if !names.insert(name) {
            return Err(CmdError::invalid(t!("keys.dup_bar", name = name)));
        }
        if bar.buttons.len() > MAX_BUTTONS {
            return Err(CmdError::invalid(t!("keys.too_many_buttons", name = name)));
        }
        for b in &bar.buttons {
            if !check_text(&b.label) {
                return Err(CmdError::invalid(t!("keys.bad_button_label", name = name)));
            }
            // Un botón envía un snippet o un texto propio: uno de los dos tiene que estar.
            let ok = if b.snippet.is_empty() {
                !b.text.is_empty() && b.text.chars().count() <= MAX_BUTTON_TEXT
            } else {
                check_text(&b.snippet)
            };
            if !ok {
                return Err(CmdError::invalid(t!(
                    "keys.button_needs",
                    label = b.label.trim(),
                    name = name
                )));
            }
        }
    }
    Ok(())
}

pub fn button_bars_load(path: &Path) -> Result<Vec<ButtonBar>, CmdError> {
    if !path.exists() {
        return Ok(example_bars());
    }
    if fs::metadata(path)?.len() > MAX_SNIPPETS_FILE {
        return Err(CmdError::invalid(t!("keys.bars_too_big")));
    }
    let text = fs::read_to_string(path)?;
    let file: ButtonBarsFile =
        toml::from_str(&text).map_err(|e| CmdError::invalid(t!("keys.bars_parse", e = e)))?;
    check_button_bars(&file.bars)?;
    Ok(file.bars)
}

/// Escritura atómica, igual que `snippets_store`.
pub fn button_bars_store(path: &Path, list: &[ButtonBar]) -> Result<(), CmdError> {
    check_button_bars(list)?;
    let text = toml::to_string_pretty(&ButtonBarsFile {
        bars: list.to_vec(),
    })
    .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let _ = fs::remove_file(&tmp);
    write_new(&tmp, text.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[tauri::command]
pub async fn buttonbars_list(_state: State<'_, AppState>) -> Result<Vec<ButtonBar>, CmdError> {
    button_bars_load(&friki_core::paths::buttonbars_file())
}

#[tauri::command]
pub async fn buttonbars_save(
    _state: State<'_, AppState>,
    bars: Vec<ButtonBar>,
) -> Result<(), CmdError> {
    button_bars_store(&friki_core::paths::buttonbars_file(), &bars)
}

#[cfg(test)]
mod tests {
    #[test]
    fn import_name_from_content_uris() {
        let none = |_: &str| false;
        let dl = "content://com.android.externalstorage.documents/document/primary%3ADownload%2Fid_ed25519";
        assert_eq!(super::import_name(dl, none), "id_ed25519");
        // Id numérico del proveedor de descargas o nombre no válido: nombre genérico.
        assert_eq!(
            super::import_name("content://downloads/document/msf%3A1234", none),
            "clave"
        );
        assert_eq!(
            super::import_name("content://x/document/mi%20clave", none),
            "clave"
        );
        assert_eq!(
            super::import_name("content://x/document/id_rsa.pub", none),
            "clave"
        );
        // Escape roto: se queda tal cual y no rompe.
        assert_eq!(
            super::import_name("content://x/document/%ZZ", none),
            "clave"
        );
        // Nombre cogido: sufijo.
        let taken = |n: &str| n == "id_ed25519" || n == "id_ed25519-2";
        assert_eq!(super::import_name(dl, taken), "id_ed25519-3");
    }

    #[test]
    fn unique_name_real_names_never_paths() {
        let none = |_: &str| false;
        assert_eq!(super::unique_name("mi_clave.pem", none), "mi_clave.pem");
        assert_eq!(super::unique_name("..", none), "clave");
        assert_eq!(super::unique_name("/", none), "clave");
        assert_eq!(super::unique_name("../../id_rsa", none), "id_rsa");
        assert_eq!(super::unique_name("a/..", none), "clave");
        assert_eq!(super::unique_name("", none), "clave");
        assert_eq!(super::unique_name("id_rsa", |n| n == "id_rsa"), "id_rsa-2");
    }

    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let p = std::env::temp_dir()
                .join(format!("friki-keys-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn genera_lista_e_importa_claves() {
        let t = Tmp::new("gen");
        let dir = t.0.join("keys");
        let k = key_generate_in(&dir, "id_test", "yo@equipo", None).unwrap();
        assert_eq!(k.algorithm, "ssh-ed25519");
        assert_eq!(k.comment, "yo@equipo");
        assert!(k.fingerprint.starts_with("SHA256:"));
        assert!(!k.encrypted);
        let p = key_generate_in(&dir, "id_pass", "", Some("secreto")).unwrap();
        assert!(p.encrypted);
        assert!(key_generate_in(&dir, "id_test", "", None).is_err());
        assert!(key_generate_in(&dir, "../x", "", None).is_err());
        assert!(key_generate_in(&dir, "a.pub", "", None).is_err());

        // Un .pub inválido y un fichero sin .pub no aparecen.
        fs::write(dir.join("basura.pub"), "no es una clave\n").unwrap();
        fs::write(dir.join("solo_priv"), "x").unwrap();
        // Un certificado (`-cert.pub`) tampoco es una clave suelta.
        fs::copy(dir.join("id_test.pub"), dir.join("id_test-cert.pub")).unwrap();
        let list = scan(std::slice::from_ref(&dir));
        let names: Vec<_> = list
            .iter()
            .map(|k| k.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(names, ["id_pass.pub", "id_test.pub"]);
        assert!(
            list.iter()
                .find(|k| k.path.ends_with("id_pass.pub"))
                .unwrap()
                .encrypted
        );

        // Importar: copia 0600 y deriva el .pub; un no-clave se rechaza.
        let src = dir.join("id_test");
        let imp = key_import_in(&t.0.join("imp"), &src).unwrap();
        assert!(imp.fingerprint == k.fingerprint);
        assert!(key_import_in(&t.0.join("imp"), &dir.join("id_pass.pub")).is_err());
        fs::write(t.0.join("texto"), "hola").unwrap();
        assert!(key_import_in(&t.0.join("imp"), &t.0.join("texto")).is_err());
    }

    #[test]
    fn find_key_solo_acepta_listadas() {
        let list = vec![KeyInfo {
            path: "/k/a.pub".into(),
            algorithm: "ssh-ed25519".into(),
            comment: String::new(),
            fingerprint: String::new(),
            encrypted: false,
        }];
        assert!(find_key(&list, "/k/a.pub").is_ok());
        assert!(find_key(&list, "/etc/passwd").is_err());
    }

    #[test]
    fn snippets_roundtrip_y_validacion() {
        let t = Tmp::new("snip");
        let path = t.0.join("snippets.toml");
        assert!(snippets_load(&path).unwrap().is_empty());
        let s = |n: &str, c: &str| Snippet {
            name: n.into(),
            command: c.into(),
        };
        let list = vec![s("uptime", "uptime"), s("df", "df -h\nfree -m")];
        snippets_store(&path, &list).unwrap();
        assert_eq!(snippets_load(&path).unwrap(), list);

        assert!(snippets_store(&path, &[s("", "x")]).is_err());
        assert!(snippets_store(&path, &[s("  ", "x")]).is_err());
        assert!(snippets_store(&path, &[s("a", "x"), s("a", "y")]).is_err());
        assert!(snippets_store(&path, &[s("a", "  ")]).is_err());
        assert!(snippets_store(&path, &[s("a", "x\0")]).is_err());
        let big = "x".repeat(MAX_SNIPPET_CMD + 1);
        assert!(snippets_store(&path, &[s("a", &big)]).is_err());
        // Un fallo de validación no toca el fichero bueno.
        assert_eq!(snippets_load(&path).unwrap(), list);
    }

    #[test]
    fn barras_de_botones_roundtrip_y_validacion() {
        let t = Tmp::new("bars");
        let path = t.0.join("buttonbars.toml");
        // Sin fichero: barras de ejemplo, que pasan su propia validación.
        let ejemplos = button_bars_load(&path).unwrap();
        assert_eq!(ejemplos.len(), 3);
        check_button_bars(&ejemplos).unwrap();
        // Guardar una lista vacía sustituye los ejemplos.
        button_bars_store(&path, &[]).unwrap();
        assert!(button_bars_load(&path).unwrap().is_empty());
        let btn = |l: &str, s: &str, nl: bool| ButtonRef {
            label: l.into(),
            snippet: s.into(),
            text: String::new(),
            newline: nl,
        };
        let bar = |n: &str, b: Vec<ButtonRef>| ButtonBar {
            name: n.into(),
            buttons: b,
        };
        let list = vec![
            bar(
                "sistema",
                vec![btn("Uptime", "uptime", true), btn("Disco", "df", false)],
            ),
            bar("vacia", vec![]),
        ];
        button_bars_store(&path, &list).unwrap();
        assert_eq!(button_bars_load(&path).unwrap(), list);

        // Un snippet que ya no existe no es error: lo decide la UI.
        let con_borrado = vec![bar("a", vec![btn("x", "borrado", true)])];
        assert!(button_bars_store(&path, &con_borrado).is_ok());
        assert!(button_bars_store(&path, &[bar("", vec![])]).is_err());
        assert!(button_bars_store(&path, &[bar("a", vec![]), bar(" a ", vec![])]).is_err());
        assert!(button_bars_store(&path, &[bar("a", vec![btn(" ", "uptime", true)])]).is_err());
        assert!(button_bars_store(&path, &[bar("a", vec![btn("x", "", true)])]).is_err());
        // Texto propio: vale sin snippet, con límite de longitud; se conserva al guardar.
        let texto = |t: &str| ButtonRef {
            text: t.into(),
            ..btn("t", "", false)
        };
        let con_texto = vec![bar("a", vec![texto("\\x03")])];
        button_bars_store(&path, &con_texto).unwrap();
        assert_eq!(button_bars_load(&path).unwrap(), con_texto);
        let largo = "x".repeat(MAX_BUTTON_TEXT + 1);
        assert!(button_bars_store(&path, &[bar("a", vec![texto(&largo)])]).is_err());
        let muchos: Vec<ButtonRef> = (0..=MAX_BUTTONS)
            .map(|i| btn(&format!("b{i}"), "uptime", false))
            .collect();
        assert!(button_bars_store(&path, &[bar("a", muchos)]).is_err());
        let muchas: Vec<ButtonBar> = (0..=MAX_BARS)
            .map(|i| bar(&format!("b{i}"), vec![]))
            .collect();
        assert!(button_bars_store(&path, &muchas).is_err());
        // Un fallo de validación no toca el fichero bueno.
        assert_eq!(button_bars_load(&path).unwrap(), con_texto);
    }
}
