// Andamiaje: los registros y marcadores los usan las tareas de la oleada 2.
#![allow(dead_code)]

mod cmd;
mod dto;
pub mod error;
mod i18n;
#[cfg(test)]
mod integration;
mod state;

use cmd::{fwd, hosts, info, keys, lan, meta, otp, rdp, serial, settings, sftp, term, tools};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Android: leer los `content://` del selector de ficheros y abrir enlaces (no hay xdg-open).
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(keys::android::name_plugin());
    builder
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            // En Android no hay HOME: la configuración va al directorio privado de la app.
            #[cfg(mobile)]
            {
                use tauri::Manager;
                friki_core::paths::set_config_dir(_app.path().app_config_dir()?);
            }
            settings::init_language();
            Ok(())
        })
        .manage(state::AppState::default())
        // Misma lista que build.rs (lista blanca) y capabilities/main.json.
        .invoke_handler(tauri::generate_handler![
            hosts::app_subscribe,
            keys::app_to_back,
            hosts::prompt_answer,
            hosts::hosts_list,
            hosts::host_save,
            hosts::host_password_set,
            hosts::host_delete,
            hosts::host_keys_saved,
            hosts::host_keys_forget,
            tools::host_check,
            tools::host_wake,
            info::host_info,
            lan::lan_networks,
            lan::lan_scan,
            lan::lan_stop,
            lan::lan_mac,
            hosts::hosts_import_ssh_config,
            hosts::hosts_import,
            term::term_open,
            term::term_write,
            term::term_resize,
            term::term_close,
            term::term_ack,
            term::term_send_files,
            term::term_send_cancel,
            term::conn_open,
            term::conn_close,
            sftp::sftp_open,
            sftp::sftp_home,
            sftp::local_root,
            sftp::local_pick_root,
            sftp::fs_list,
            sftp::fs_mkdir,
            sftp::fs_rename,
            sftp::fs_remove,
            sftp::xfer_enqueue,
            sftp::xfer_upload_paths,
            sftp::pick_upload_files,
            sftp::xfer_cancel,
            sftp::xfer_pause,
            keys::keys_list,
            keys::key_generate,
            keys::key_import,
            keys::key_install,
            keys::snippets_list,
            keys::snippets_save,
            keys::buttonbars_list,
            keys::buttonbars_save,
            fwd::fwd_list,
            fwd::fwd_start,
            fwd::fwd_stop,
            meta::hosts_meta,
            otp::otp_list,
            otp::otp_add,
            otp::otp_remove,
            otp::otp_code,
            settings::settings_get,
            settings::settings_save,
            settings::set_language,
            settings::open_url,
            serial::serial_ports,
            serial::pick_identity_file,
            serial::pick_rdp_folder,
            term::term_log_start,
            term::term_log_stop,
            term::reveal_path,
            rdp::rdp_open,
            rdp::rdp_input,
            rdp::rdp_close,
        ])
        .run(tauri::generate_context!())
        .expect("error al arrancar FrikiTerm");
}

#[cfg(test)]
mod tests {
    #[test]
    fn android_no_copia_ni_transfiere_los_datos() {
        let manifest = include_str!("../gen/android/app/src/main/AndroidManifest.xml");
        assert!(manifest.contains(r#"android:allowBackup="false""#));
        assert!(manifest.contains(r#"android:dataExtractionRules="@xml/data_extraction_rules""#));
        let rules = include_str!("../gen/android/app/src/main/res/xml/data_extraction_rules.xml");
        for section in ["cloud-backup", "device-transfer"] {
            let body = rules.split(&format!("<{section}>")).nth(1).unwrap();
            let body = body.split(&format!("</{section}>")).next().unwrap();
            for domain in ["root", "file", "database", "sharedpref", "external"] {
                assert!(body.contains(&format!(r#"<exclude domain="{domain}" path="." />"#)));
            }
        }
    }
}
