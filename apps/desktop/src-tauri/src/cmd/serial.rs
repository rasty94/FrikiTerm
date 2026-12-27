//! Puertos serie y selector de ficheros de identidad para el formulario de hosts.

use tauri::AppHandle;

use crate::dto::SerialPortInfo;
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;

/// Descripción orientativa a partir del nombre del dispositivo (sin tocar el hardware).
fn describe(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    if n.contains("bluetooth") {
        "Bluetooth".into()
    } else if n.contains("usb") || n.contains("acm") {
        "USB".into()
    } else if n.starts_with("com") {
        t!("app.serial.com_port")
    } else {
        String::new()
    }
}

/// Nombres de `friki_serial::list_ports` a la forma que espera la UI (pura: se prueba sin hardware).
pub fn to_port_infos(names: Vec<String>) -> Vec<SerialPortInfo> {
    names
        .into_iter()
        .map(|name| SerialPortInfo {
            description: describe(&name),
            name,
        })
        .collect()
}

/// Lista los puertos serie, igual que `friki serial list`.
#[tauri::command]
pub async fn serial_ports() -> Result<Vec<SerialPortInfo>, CmdError> {
    // La enumeración es bloqueante (sysfs / IOKit): fuera del runtime async.
    if cfg!(target_os = "android") {
        return crate::error::not_on_android(&t!("app.serial.title"));
    }
    tokio::task::spawn_blocking(|| friki_serial::list_ports().map(to_port_infos))
        .await
        .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?
        .map_err(CmdError::from)
}

/// Diálogo de fichero para una clave privada, empezando en `~/.ssh`. `None` si se cancela.
/// En Android no hay rutas: la clave elegida se importa al almacén de la app y se devuelve esa.
#[tauri::command]
pub async fn pick_identity_file(app: AppHandle) -> Result<Option<String>, CmdError> {
    #[cfg(target_os = "android")]
    return Ok(crate::cmd::keys::android::import_picked(&app)
        .await?
        .map(|(_, p)| p.to_string_lossy().into_owned()));
    #[cfg(not(target_os = "android"))]
    pick_identity_desktop(app).await
}

#[cfg(not(target_os = "android"))]
async fn pick_identity_desktop(app: AppHandle) -> Result<Option<String>, CmdError> {
    use crate::cmd::sftp::home;
    use tauri_plugin_dialog::DialogExt;
    use tokio::sync::oneshot;
    let start = home()?.join(".ssh");
    let (tx, rx) = oneshot::channel();
    app.dialog()
        .file()
        .set_directory(start)
        .pick_file(move |p| {
            let _ = tx.send(p.and_then(|p| p.into_path().ok()));
        });
    let picked = rx.await.ok().flatten();
    Ok(picked.map(|p| p.to_string_lossy().into_owned()))
}

/// Carpeta que el usuario quiere compartir con un equipo RDP (diálogo nativo).
#[tauri::command]
pub async fn pick_rdp_folder(app: AppHandle) -> Result<Option<String>, CmdError> {
    #[cfg(target_os = "android")]
    {
        let _ = app;
        Ok(None) // Sin RDP en Android.
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog()
            .file()
            .set_directory(crate::cmd::sftp::home()?)
            .pick_folder(move |p| {
                let _ = tx.send(p.and_then(|p| p.into_path().ok()));
            });
        let picked = rx.await.ok().flatten();
        Ok(picked.map(|p| p.to_string_lossy().into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapea_nombres_con_descripcion_orientativa() {
        let v = to_port_infos(vec![
            "/dev/ttyUSB0".into(),
            "/dev/ttyS0".into(),
            "/dev/cu.Bluetooth-Incoming-Port".into(),
            "COM3".into(),
        ]);
        let nd = |n: &str, d: &str| SerialPortInfo {
            name: n.into(),
            description: d.into(),
        };
        assert_eq!(v[0], nd("/dev/ttyUSB0", "USB"));
        assert_eq!(v[1], nd("/dev/ttyS0", ""));
        assert_eq!(v[2], nd("/dev/cu.Bluetooth-Incoming-Port", "Bluetooth"));
        assert_eq!(v[3], nd("COM3", "Puerto COM"));
        assert!(to_port_infos(Vec::new()).is_empty());
    }
}
