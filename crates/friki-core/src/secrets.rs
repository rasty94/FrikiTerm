//! Secretos en el llavero del sistema (Keychain, Secret Service, Credential Manager;
//! en Android, cifrados con una clave del Keystore). Nunca en texto plano ni con cifrado
//! propio (TODO.md §8).

#[cfg(not(target_os = "android"))]
use keyring::{Entry, Error as KeyringError};
#[cfg(target_os = "android")]
use keyring_core::{Entry, Error as KeyringError};

use crate::{Error, Result};

pub const SERVICE: &str = "FrikiTerm";

fn entry(account: &str) -> Result<Entry> {
    #[cfg(target_os = "android")]
    android_store()?;
    Entry::new(SERVICE, account).map_err(|e| Error::Secret(e.to_string()))
}

/// keyring-core no tiene almacén por defecto: se instala el de Android la primera vez.
/// Si falla (contexto de la app aún sin iniciar), se reintenta en la siguiente llamada.
#[cfg(target_os = "android")]
fn android_store() -> Result<()> {
    static READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if READY.get().is_none() {
        let store = android_native_keyring_store::Store::new()
            .map_err(|e| Error::Secret(format!("Android Keystore: {e}")))?;
        keyring_core::set_default_store(store);
        let _ = READY.set(());
    }
    Ok(())
}

/// Cuenta del llavero de la contraseña de un servidor.
pub fn password_account(user: &str, host: &str, port: u16) -> String {
    format!("password:{user}@{host}:{port}")
}

pub fn get(account: &str) -> Result<Option<String>> {
    match entry(account)?.get_password() {
        Ok(s) => Ok(Some(s)),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(e) => Err(Error::Secret(e.to_string())),
    }
}

pub fn set(account: &str, secret: &str) -> Result<()> {
    entry(account)?
        .set_password(secret)
        .map_err(|e| Error::Secret(e.to_string()))
}

/// Borrar un secreto inexistente no es un error.
pub fn delete(account: &str) -> Result<()> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(Error::Secret(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "toca el llavero real del sistema"]
    fn roundtrip_real_keyring() {
        if std::env::var("FRIKI_TEST_KEYRING").as_deref() != Ok("1") {
            eprintln!("omitida: define FRIKI_TEST_KEYRING=1 para usar el llavero real");
            return;
        }
        let acct = "friki-core-test-account";
        set(acct, "s3cr3t").unwrap();
        assert_eq!(get(acct).unwrap().as_deref(), Some("s3cr3t"));
        delete(acct).unwrap();
        assert_eq!(get(acct).unwrap(), None);
        delete(acct).unwrap();
    }
}
