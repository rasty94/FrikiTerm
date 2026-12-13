//! OTP integrado: entradas (metadatos en `otp.toml`, secretos en el llavero) y códigos actuales.
//! El secreto solo viaja webview → Rust en `otp_add`; nunca vuelve ni aparece en los errores.

use std::time::{SystemTime, UNIX_EPOCH};

use friki_core::otp::{self, Kind, OtpEntry};
use friki_core::paths;

use crate::dto::{OtpAddReq, OtpCode};
use crate::error::{CmdError, ErrorKind};

const MAX_TEXT: usize = 64;
const MAX_PERIOD: u32 = 300;
/// Los ids salen del slug del core (alfanumérico y guiones, más un sufijo `-n`).
const MAX_ID: usize = 100;

/// Reglas de alta (la UI las espeja en `otp-logic.ts`). No toca el llavero.
fn check_entry(e: &OtpEntry) -> Result<(), CmdError> {
    let label = e.label.chars().count();
    if label == 0 || label > MAX_TEXT {
        return Err(CmdError::invalid(
            "la etiqueta debe tener entre 1 y 64 caracteres",
        ));
    }
    if e.issuer
        .as_ref()
        .is_some_and(|i| i.chars().count() > MAX_TEXT)
    {
        return Err(CmdError::invalid(
            "el emisor no puede pasar de 64 caracteres",
        ));
    }
    if !(6..=8).contains(&e.digits) {
        return Err(CmdError::invalid("los dígitos deben ser 6, 7 u 8"));
    }
    let periodo_ok = match e.kind {
        Kind::Totp { period } => (1..=MAX_PERIOD).contains(&period),
        Kind::Hotp { .. } => true,
    };
    if !periodo_ok {
        return Err(CmdError::invalid(
            "el periodo debe estar entre 1 y 300 segundos",
        ));
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), CmdError> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(CmdError::invalid("id de entrada no válido"))
    }
}

/// Convierte el alta en entrada + secreto decodificado. Errores sin secreto ni URI.
fn to_entry(req: OtpAddReq) -> Result<(OtpEntry, Vec<u8>), CmdError> {
    let (entry, secret) = match req {
        OtpAddReq::Uri { uri } => otp::parse_uri(&uri)?,
        OtpAddReq::Manual {
            label,
            issuer,
            secret,
            digits,
            period,
            algorithm,
        } => {
            let secret = otp::decode_secret(&secret)?;
            let entry = OtpEntry {
                id: String::new(),
                label: label.trim().to_string(),
                issuer: issuer
                    .map(|i| i.trim().to_string())
                    .filter(|i| !i.is_empty()),
                algorithm,
                digits,
                kind: Kind::Totp { period },
            };
            (entry, secret)
        }
    };
    check_entry(&entry)?;
    Ok((entry, secret))
}

/// Ejecuta la operación bloqueante de friki-core (llavero y ficheros) fuera del runtime async.
async fn blocking<T, E, F>(f: F) -> Result<T, CmdError>
where
    T: Send + 'static,
    E: Into<CmdError> + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?
        .map_err(Into::into)
}

/// Metadatos de las entradas (sin secretos).
#[tauri::command]
pub async fn otp_list() -> Result<Vec<OtpEntry>, CmdError> {
    blocking(|| otp::list(&paths::config_dir())).await
}

/// Añade una entrada desde una URI `otpauth://` o a mano. Devuelve solo los metadatos.
#[tauri::command]
pub async fn otp_add(req: OtpAddReq) -> Result<OtpEntry, CmdError> {
    let (entry, secret) = to_entry(req)?;
    blocking(move || otp::add(&paths::config_dir(), entry, &secret)).await
}

#[tauri::command]
pub async fn otp_remove(id: String) -> Result<(), CmdError> {
    check_id(&id)?;
    blocking(move || otp::remove(&paths::config_dir(), &id)).await
}

/// Código actual. En HOTP avanza el contador: solo lo pide el botón «Generar».
#[tauri::command]
pub async fn otp_code(id: String) -> Result<OtpCode, CmdError> {
    check_id(&id)?;
    blocking(move || {
        let dir = paths::config_dir();
        let period = match otp::list(&dir)?.iter().find(|e| e.id == id).map(|e| e.kind) {
            Some(Kind::Totp { period }) => period,
            Some(Kind::Hotp { .. }) => 0,
            None => return Err(CmdError::new(ErrorKind::Notfound, "entrada no encontrada")),
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| CmdError::new(ErrorKind::Other, e.to_string()))?
            .as_secs();
        let (code, remaining) = otp::code(&dir, &id, now)?;
        Ok(OtpCode {
            code,
            remaining,
            period,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use friki_core::otp::Algorithm;

    fn manual(secret: &str, digits: u8, period: u32, label: &str) -> OtpAddReq {
        OtpAddReq::Manual {
            label: label.into(),
            issuer: Some("  Acme ".into()),
            secret: secret.to_string().into(),
            digits,
            period,
            algorithm: Algorithm::Sha256,
        }
    }

    #[test]
    fn uri_se_convierte_sin_tocar_el_llavero() {
        let req: OtpAddReq = serde_json::from_str(
            r#"{"kind":"uri","uri":"otpauth://totp/Acme:ana?secret=JBSWY3DPEHPK3PXP"}"#,
        )
        .unwrap();
        let (e, secret) = to_entry(req).unwrap();
        assert_eq!(e.label, "ana");
        assert_eq!(e.issuer.as_deref(), Some("Acme"));
        assert_eq!(e.kind, Kind::Totp { period: 30 });
        assert_eq!(secret.len(), 10);
    }

    #[test]
    fn manual_valida_y_normaliza() {
        let (e, _) = to_entry(manual("JBSWY3DPEHPK3PXP", 6, 30, " ana ")).unwrap();
        assert_eq!(e.label, "ana");
        assert_eq!(e.issuer.as_deref(), Some("Acme"));
        assert_eq!(e.algorithm, Algorithm::Sha256);
        // Emisor vacío = sin emisor.
        let req = OtpAddReq::Manual {
            label: "x".into(),
            issuer: Some("  ".into()),
            secret: "JBSWY3DPEHPK3PXP".to_string().into(),
            digits: 8,
            period: 300,
            algorithm: Algorithm::Sha1,
        };
        let (e, _) = to_entry(req).unwrap();
        assert_eq!(e.issuer, None);

        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 5, 30, "ana")).is_err());
        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 6, 0, "ana")).is_err());
        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 6, 301, "ana")).is_err());
        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 6, 30, "   ")).is_err());
        let largo = "a".repeat(65);
        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 6, 30, &largo)).is_err());
        assert!(to_entry(manual("JBSWY3DPEHPK3PXP", 6, 30, &"a".repeat(64))).is_ok());
    }

    #[test]
    fn el_error_no_repite_el_secreto() {
        let secreto = "NO-ES-BASE32!!";
        let err = to_entry(manual(secreto, 6, 30, "ana")).unwrap_err();
        assert!(!err.message.contains("NO-ES"), "{}", err.message);
        let err = to_entry(OtpAddReq::Uri {
            uri: "otpauth://totp/x?secret=NO-ES-BASE32!!&algorithm=md5"
                .to_string()
                .into(),
        })
        .unwrap_err();
        assert!(!err.message.contains("NO-ES"), "{}", err.message);
    }

    #[test]
    fn ids_solo_slugs() {
        assert!(check_id("acme-2").is_ok());
        assert!(check_id("").is_err());
        assert!(check_id("../otp").is_err());
        assert!(check_id(&"a".repeat(MAX_ID + 1)).is_err());
    }
}
