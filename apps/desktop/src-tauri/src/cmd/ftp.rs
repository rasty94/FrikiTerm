//! Hosts FTP y FTPS: conexión con la contraseña del llavero o preguntada, y certificados sin
//! autoridad conocida aceptados por su huella, con el mismo diálogo que las claves de host de SSH.

use std::path::Path;
use std::sync::Arc;

use friki_core::cert_trust::{self, CertTrust};
use friki_core::config::SessionConfig;
use friki_session::{Asker, HostKeyDecision, Prompt, Reply};
use friki_xfer::ftp::{FtpOptions, open};
use friki_xfer::{Error, RemoteFs};
use zeroize::Zeroizing;

use super::term::DeskAsker;
use crate::error::{CmdError, ErrorKind};
use crate::i18n::t;
use crate::state::AppState;

/// Etiqueta de estos certificados en el fichero de huellas.
const ALGORITHM: &str = "ftp-x509";
/// Intentos de contraseña (el primero puede salir del llavero).
const MAX_ATTEMPTS: u32 = 3;

pub async fn connect(
    state: &AppState,
    cfg: &SessionConfig,
    known: &Path,
) -> Result<Arc<dyn RemoteFs>, CmdError> {
    let desk = DeskAsker::new(state.clone());
    let user = cfg.user.as_deref().filter(|u| !u.trim().is_empty());
    let mut opts = FtpOptions {
        host: cfg.host.trim().to_string(),
        port: cfg.port,
        user: user.unwrap_or("anonymous").to_string(),
        security: cfg.ftp_security,
        passive: !cfg.ftp_active,
        encoding: cfg.encoding.clone(),
        tls_revocation: cfg.tls_revocation.clone(),
        trusted_cert: None,
    };
    let mut attempts = 1;
    let mut password = password(&desk, cfg, user).await?;
    loop {
        match open(&opts, &password).await {
            Ok(fs) => {
                desk.commit();
                return Ok(Arc::from(fs));
            }
            // El motor se para aquí antes de mandar la contraseña.
            Err(Error::UntrustedCert { der, reason }) => {
                accept_cert(&desk, cfg, known, &der, &reason).await?;
                opts.trusted_cert = Some(der);
            }
            Err(Error::PermissionDenied(m)) => {
                if user.is_none() || attempts == MAX_ATTEMPTS {
                    return Err(CmdError::new(ErrorKind::Auth, m));
                }
                attempts += 1;
                password = self::password(&desk, cfg, user).await?;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

async fn password(
    desk: &DeskAsker,
    cfg: &SessionConfig,
    user: Option<&str>,
) -> Result<Zeroizing<String>, CmdError> {
    let Some(user) = user else {
        // Costumbre del acceso anónimo: algún servidor rechaza una contraseña vacía.
        return Ok(Zeroizing::new("anonymous@".into()));
    };
    let prompt = Prompt::Password {
        user: user.into(),
        host: cfg.host.clone(),
        port: cfg.port,
    };
    match desk.ask(prompt).await {
        Some(Reply::Secret(Some(p))) => Ok(p),
        _ => Err(CmdError::new(ErrorKind::Auth, t!("ftp.no_password"))),
    }
}

async fn accept_cert(
    desk: &DeskAsker,
    cfg: &SessionConfig,
    known: &Path,
    der: &[u8],
    reason: &str,
) -> Result<(), CmdError> {
    let store = |e: friki_core::Error| CmdError::new(ErrorKind::Other, e.to_string());
    let rejected = || CmdError::new(ErrorKind::Hostkey, t!("ftp.cert_rejected", e = reason));
    let (host, port) = (cfg.host.clone(), cfg.port);
    let algorithm = t!("ftp.tls_cert").to_string();
    let mut changed = false;
    let prompt = match cert_trust::check(known, ALGORITHM, &host, port, der).map_err(store)? {
        CertTrust::Known => return Ok(()),
        CertTrust::Revoked => return Err(rejected()),
        CertTrust::Unknown { fingerprint } => Prompt::HostKeyUnknown {
            host,
            port,
            algorithm,
            fingerprint,
        },
        CertTrust::Changed {
            fingerprint,
            previous_fingerprint,
        } => {
            changed = true;
            Prompt::HostKeyChanged {
                host,
                port,
                algorithm,
                fingerprint,
                previous_fingerprint,
            }
        }
    };
    match desk.ask(prompt).await {
        Some(Reply::HostKey(HostKeyDecision::AcceptOnce)) => Ok(()),
        // Uno que cambia se acepta solo esta vez, como en RDP: guardarlo taparía el siguiente aviso.
        Some(Reply::HostKey(HostKeyDecision::AcceptAndSave)) if changed => Ok(()),
        Some(Reply::HostKey(HostKeyDecision::AcceptAndSave)) => {
            cert_trust::remember(known, ALGORITHM, &cfg.host, port, der).map_err(store)
        }
        _ => Err(rejected()),
    }
}
