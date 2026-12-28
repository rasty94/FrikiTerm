//! Rutas de la aplicación según la plataforma (XDG, `~/Library/Application Support`, `%APPDATA%`).
//! `FRIKI_HOME` las sustituye todas (útil para pruebas).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

static APP_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Directorio que fija la app donde la plataforma no da uno (Android: el privado de la app).
/// Solo cuenta la primera llamada; `FRIKI_HOME` sigue ganando.
pub fn set_config_dir(dir: PathBuf) {
    let _ = APP_DIR.set(dir);
}

pub fn config_dir() -> PathBuf {
    resolve_config_dir(
        std::env::var_os("FRIKI_HOME"),
        APP_DIR.get().cloned().or_else(|| {
            directories::ProjectDirs::from("", "", "FrikiTerm")
                .map(|d| d.config_dir().to_path_buf())
        }),
    )
}

/// Lógica pura: `FRIKI_HOME` no vacío gana; si no, el directorio de la plataforma.
fn resolve_config_dir(friki_home: Option<OsString>, platform: Option<PathBuf>) -> PathBuf {
    if let Some(home) = friki_home.filter(|v| !v.is_empty()) {
        return PathBuf::from(home);
    }
    // ponytail: sin HOME resoluble caemos al directorio actual
    platform.unwrap_or_else(|| PathBuf::from(".friki"))
}

pub fn sessions_dir() -> PathBuf {
    config_dir().join("sessions")
}

pub fn known_hosts_file() -> PathBuf {
    config_dir().join("known_hosts")
}

/// Huellas de los certificados TLS de servidores FTPS (mismo formato que `known_hosts`).
pub fn known_ftp_hosts_file() -> PathBuf {
    config_dir().join("known_ftp_hosts")
}

/// Huellas de los certificados TLS de servidores RDP (mismo formato que `known_hosts`).
pub fn known_rdp_hosts_file() -> PathBuf {
    config_dir().join("known_rdp_hosts")
}

pub fn logs_dir() -> PathBuf {
    config_dir().join("logs")
}

/// Claves privadas generadas por la aplicación.
pub fn keys_dir() -> PathBuf {
    config_dir().join("keys")
}

/// Snippets guardados.
pub fn snippets_file() -> PathBuf {
    config_dir().join("snippets.toml")
}

/// Barras de botones (`[[bar]]`), junto a los snippets.
pub fn buttonbars_file() -> PathBuf {
    config_dir().join("buttonbars.toml")
}

/// Configuración global (`AppConfig`).
pub fn app_config_file() -> PathBuf {
    config_dir().join("config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friki_home_overrides_platform_dir() {
        let want = PathBuf::from("/plat/FrikiTerm");
        let plat = Some(want.clone());
        assert_eq!(
            resolve_config_dir(Some("/tmp/friki-x".into()), plat.clone()),
            PathBuf::from("/tmp/friki-x")
        );
        // Vacío = como no definido.
        assert_eq!(
            resolve_config_dir(Some("".into()), plat.clone()),
            want.clone()
        );
        assert_eq!(resolve_config_dir(None, plat.clone()), want);
        assert_eq!(resolve_config_dir(None, None), PathBuf::from(".friki"));
    }

    #[test]
    fn derived_paths_hang_from_config_dir() {
        let base = config_dir();
        assert_eq!(sessions_dir(), base.join("sessions"));
        assert_eq!(known_hosts_file(), base.join("known_hosts"));
        assert_eq!(logs_dir(), base.join("logs"));
        assert_eq!(keys_dir(), base.join("keys"));
        assert_eq!(snippets_file(), base.join("snippets.toml"));
    }
}
