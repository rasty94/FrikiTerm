//! Preferencias de escritorio (`desktop.toml`) y apertura de enlaces en el navegador del SO.

use std::fs;
use std::io::Write;
use std::path::Path;

use friki_core::config::{Protocol, SessionConfig};
use friki_xfer::queue::QueueOptions;

use crate::dto::DesktopSettings;
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;

const MAX_FILE: u64 = 64 * 1024;
const MAX_URL: usize = 2048;

fn file() -> std::path::PathBuf {
    friki_core::paths::config_dir().join("desktop.toml")
}

pub fn validate(s: &DesktopSettings) -> Result<(), CmdError> {
    if !(8..=32).contains(&s.font_size) {
        return Err(CmdError::invalid(t!("app.settings.font_size")));
    }
    if s.scrollback > 100_000 {
        return Err(CmdError::invalid(t!("app.settings.scrollback")));
    }
    if s.font_family.len() > 200 || s.font_family.chars().any(char::is_control) {
        return Err(CmdError::invalid(t!("app.settings.font_family")));
    }
    if !matches!(s.language.as_str(), "auto" | "es" | "en") {
        return Err(CmdError::invalid(t!("app.settings.language")));
    }
    if !(1..=300).contains(&s.ssh_timeout)
        || s.ssh_keepalive > 3600
        || !(1..=100).contains(&s.ssh_keepalive_max)
        || s.ssh_reconnect > 100
    {
        return Err(CmdError::invalid(t!("app.settings.ssh")));
    }
    if !(1..=8).contains(&s.sftp_jobs)
        || !(1..=16).contains(&s.sftp_files)
        || s.sftp_retries > 20
        || s.sftp_limit > 1_000_000
    {
        return Err(CmdError::invalid(t!("app.settings.sftp")));
    }
    Ok(())
}

/// Ajustes guardados en este momento.
pub fn current() -> DesktopSettings {
    load(&file())
}

impl DesktopSettings {
    /// Pone los valores generales de SSH donde la sesión conserva el de fábrica. Los TOML de sesión
    /// escriben siempre el plazo y el keepalive, así que no se distingue «sin tocar» de «puesto a
    /// mano al valor de fábrica».
    pub fn apply_ssh(&self, mut cfg: SessionConfig) -> SessionConfig {
        if cfg.protocol != Protocol::Ssh {
            return cfg;
        }
        let d = SessionConfig::default();
        if cfg.connect_timeout_secs == d.connect_timeout_secs {
            cfg.connect_timeout_secs = self.ssh_timeout;
        }
        if cfg.keepalive_secs == d.keepalive_secs {
            cfg.keepalive_secs = Some(self.ssh_keepalive);
        }
        if cfg.keepalive_max == d.keepalive_max {
            cfg.keepalive_max = self.ssh_keepalive_max;
        }
        if cfg.reconnect_attempts == d.reconnect_attempts {
            cfg.reconnect_attempts = self.ssh_reconnect;
        }
        cfg
    }

    pub fn queue_options(&self) -> QueueOptions {
        QueueOptions {
            parallel: self.sftp_jobs,
            files: self.sftp_files,
            retries: self.sftp_retries,
            bandwidth: (self.sftp_limit > 0).then_some(self.sftp_limit * 1024),
        }
    }
}

/// Fija el idioma del backend al arrancar, según `desktop.toml` (`auto` = sistema).
pub fn init_language() {
    friki_i18n::init(Some(&current().language));
}

/// Cambia el idioma de los mensajes del backend (la interfaz lo avisa al cambiar el ajuste).
#[tauri::command]
pub async fn set_language(lang: String) -> Result<(), CmdError> {
    if !matches!(lang.as_str(), "auto" | "es" | "en") {
        return Err(CmdError::invalid(t!("app.settings.language")));
    }
    friki_i18n::init(Some(&lang));
    Ok(())
}

/// Falta el fichero, no se puede leer o no valida: valores por defecto (nunca bloquea la app).
pub fn load(path: &Path) -> DesktopSettings {
    let Ok(meta) = fs::metadata(path) else {
        return DesktopSettings::default();
    };
    if meta.len() > MAX_FILE {
        return DesktopSettings::default();
    }
    fs::read_to_string(path)
        .ok()
        .and_then(|t| toml::from_str::<DesktopSettings>(&t).ok())
        .filter(|s| validate(s).is_ok())
        .unwrap_or_default()
}

/// Escritura atómica: temporal junto al destino y `rename`.
pub fn store(path: &Path, s: &DesktopSettings) -> Result<(), CmdError> {
    validate(s)?;
    let text =
        toml::to_string_pretty(s).map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let tmp = path.with_extension("toml.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[tauri::command]
pub async fn settings_get() -> Result<DesktopSettings, CmdError> {
    Ok(current())
}

#[tauri::command]
pub async fn settings_save(settings: DesktopSettings) -> Result<(), CmdError> {
    store(&file(), &settings)
}

/// Solo http/https, una línea, sin espacios ni caracteres de control.
pub fn check_url(url: &str) -> Result<(), CmdError> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    match rest {
        Some(r)
            if !r.is_empty()
                && url.len() <= MAX_URL
                && !url.chars().any(|c| c.is_control() || c.is_whitespace()) =>
        {
            Ok(())
        }
        _ => Err(CmdError::invalid(t!("app.settings.only_http"))),
    }
}

#[tauri::command]
pub async fn open_url(app: tauri::AppHandle, url: String) -> Result<(), CmdError> {
    check_url(&url)?;
    // Android no tiene `xdg-open`: el plugin opener lanza el Intent del navegador.
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url(&url, None::<&str>)
            .map_err(|e| CmdError::new(ErrorKind::Other, t!("app.settings.open_browser", e = e)))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        open_with_system(&url)
    }
}

#[cfg(not(target_os = "android"))]
fn open_with_system(url: &str) -> Result<(), CmdError> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        // rundll32 evita pasar la URL por cmd.exe (metacaracteres como `&`).
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url)
        .spawn()
        .map(|mut c| {
            // Se recoge en segundo plano para no dejar zombis.
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        })
        .map_err(|e| CmdError::new(ErrorKind::Other, t!("app.settings.open_browser", e = e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{CursorStyle, RightClick, ThemePref};

    #[test]
    fn missing_file_gives_defaults() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            load(&d.path().join("nope.toml")),
            DesktopSettings::default()
        );
    }

    #[test]
    fn roundtrip_and_atomic_overwrite() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/desktop.toml");
        let s = DesktopSettings {
            theme: ThemePref::Dark,
            font_size: 16,
            cursor_style: CursorStyle::Bar,
            right_click: RightClick::Paste,
            copy_on_select: true,
            ..Default::default()
        };
        store(&p, &s).unwrap();
        assert_eq!(load(&p), s);
        store(&p, &DesktopSettings::default()).unwrap();
        assert_eq!(load(&p), DesktopSettings::default());
        assert_eq!(fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn unknown_and_missing_fields() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("d.toml");
        fs::write(&p, "futuro = 1\nfontSize = 20\n").unwrap();
        let s = load(&p);
        assert_eq!(s.font_size, 20);
        assert_eq!(s.scrollback, 10_000);
    }

    #[test]
    fn invalid_values_rejected_and_ignored_on_load() {
        let bad = DesktopSettings {
            font_size: 99,
            ..Default::default()
        };
        assert!(validate(&bad).is_err());
        let bad = DesktopSettings {
            scrollback: 1_000_000,
            ..Default::default()
        };
        assert!(store(&std::env::temp_dir().join("never.toml"), &bad).is_err());
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("d.toml");
        fs::write(&p, "fontSize = 2\n").unwrap();
        assert_eq!(load(&p), DesktopSettings::default());
        fs::write(&p, "theme = \"neon\"\n").unwrap();
        assert_eq!(load(&p), DesktopSettings::default());
    }

    #[test]
    fn generales_solo_donde_el_host_no_tiene_valor_propio() {
        let s = DesktopSettings {
            ssh_timeout: 60,
            ssh_keepalive: 0,
            ssh_keepalive_max: 5,
            ssh_reconnect: 4,
            ..Default::default()
        };
        let c = s.apply_ssh(SessionConfig::default());
        assert_eq!(
            (
                c.connect_timeout_secs,
                c.keepalive_secs,
                c.keepalive_max,
                c.reconnect_attempts
            ),
            (60, Some(0), 5, 4)
        );
        let own = SessionConfig {
            connect_timeout_secs: 7,
            keepalive_secs: None,
            keepalive_max: 9,
            reconnect_attempts: 1,
            ..Default::default()
        };
        assert_eq!(s.apply_ssh(own.clone()), own);
        let telnet = SessionConfig {
            protocol: Protocol::Telnet,
            ..Default::default()
        };
        assert_eq!(s.apply_ssh(telnet.clone()), telnet);
        // De fábrica no cambia nada.
        let d = SessionConfig::default();
        assert_eq!(DesktopSettings::default().apply_ssh(d.clone()), d);
    }

    #[test]
    fn opciones_de_la_cola() {
        let d = DesktopSettings::default();
        assert_eq!(d.queue_options(), QueueOptions::default());
        let s = DesktopSettings {
            sftp_limit: 500,
            ..d
        };
        assert_eq!(s.queue_options().bandwidth, Some(512_000));
        for bad in [
            DesktopSettings {
                sftp_jobs: 0,
                ..Default::default()
            },
            DesktopSettings {
                sftp_files: 17,
                ..Default::default()
            },
            DesktopSettings {
                ssh_timeout: 0,
                ..Default::default()
            },
        ] {
            assert!(validate(&bad).is_err());
        }
    }

    #[test]
    fn url_whitelist() {
        assert!(check_url("https://example.com/a?b=1&c=2").is_ok());
        assert!(check_url("http://localhost:8080").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "ssh://h",
            "https://a b",
            "https://a\nb",
            "mailto:a@b",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }
}
