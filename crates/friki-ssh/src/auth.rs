//! Autenticación en el orden de `cfg.auth`.
//!
//! Presupuesto: `max_auth_attempts` cuenta peticiones al usuario (contraseña,
//! passphrase, rondas de keyboard-interactive). Las identidades de agente y los
//! ficheros de clave no cuentan ahí: tienen un tope propio, como el de un servidor.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use friki_core::config::{AuthMethod, SessionConfig};
use friki_i18n::t;
use russh::client::{AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::ssh_key::{Certificate, PrivateKey};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, load_secret_key};
use russh::{MethodKind, MethodSet};

use crate::errors::classify;
use crate::i18n::CATALOG;
use crate::session::Handler;
use crate::{AuthPrompter, Error, Result};

/// Intentos de passphrase por fichero de clave.
const PASSPHRASE_TRIES: usize = 3;
/// Identidades (agente + ficheros) que se prueban como máximo.
const KEY_TRIES: u32 = 16;
/// Rondas de keyboard-interactive por intento.
const KBD_ROUNDS: u32 = 8;

struct State<'a> {
    handle: &'a mut Handle<Handler>,
    user: &'a str,
    host: &'a str,
    port: u16,
    prompter: &'a dyn AuthPrompter,
    rejected: &'a AtomicBool,
    warnings: &'a mut Vec<String>,
    /// Peticiones al usuario que quedan.
    left: u32,
    exhausted: bool,
    /// Identidades de clave que quedan.
    key_left: u32,
    /// Métodos que el servidor aún acepta (se conoce tras el primer fallo).
    offered: Option<MethodSet>,
    /// `legacy_algorithms`: única forma de que se firme RSA con SHA-1.
    legacy: bool,
}

impl State<'_> {
    fn offers(&self, kind: MethodKind) -> bool {
        self.offered.as_ref().is_none_or(|m| m.contains(&kind))
    }

    fn err(&self, e: russh::Error) -> Error {
        classify(e, self.rejected.load(Ordering::SeqCst))
    }

    /// Consume una petición al usuario; `false` si ya no quedan.
    fn spend(&mut self) -> bool {
        if self.left == 0 {
            self.exhausted = true;
            return false;
        }
        self.left -= 1;
        true
    }

    /// Consume un intento de identidad; `false` si se alcanzó el tope.
    fn spend_key(&mut self) -> bool {
        if self.key_left == 0 {
            return false;
        }
        self.key_left -= 1;
        true
    }

    /// `true` = autenticado.
    fn record(&mut self, r: AuthResult) -> bool {
        match r {
            AuthResult::Success => true,
            AuthResult::Failure {
                remaining_methods, ..
            } => {
                self.offered = Some(remaining_methods);
                false
            }
        }
    }
}

pub(crate) async fn authenticate(
    handle: &mut Handle<Handler>,
    cfg: &SessionConfig,
    user: &str,
    prompter: &dyn AuthPrompter,
    rejected: &AtomicBool,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let mut st = State {
        handle,
        user,
        host: &cfg.host,
        port: cfg.port,
        prompter,
        rejected,
        warnings,
        left: cfg.max_auth_attempts,
        exhausted: false,
        key_left: KEY_TRIES,
        offered: None,
        legacy: cfg!(feature = "legacy") && cfg.legacy_algorithms,
    };
    #[cfg(not(feature = "pkcs11"))]
    if cfg.pkcs11_provider.is_some() {
        st.warnings.push(t!(CATALOG, "auth.pkcs11_ignored"));
    }
    #[cfg(not(all(feature = "gssapi", unix)))]
    if cfg.gssapi {
        st.warnings.push(t!(CATALOG, "auth.gssapi_ignored"));
    }
    // GSSAPI va antes que los demás métodos (como OpenSSH); no gasta presupuesto.
    #[cfg(all(feature = "gssapi", unix))]
    if cfg.gssapi && try_gssapi(&mut st, cfg.gssapi_delegate).await? {
        return Ok(());
    }
    for method in &cfg.auth {
        let done = match method {
            AuthMethod::Agent => try_agent(&mut st).await?,
            AuthMethod::PublicKey => {
                #[cfg(feature = "pkcs11")]
                if let Some(p) = &cfg.pkcs11_provider
                    && try_pkcs11(&mut st, p).await?
                {
                    return Ok(());
                }
                try_keys(&mut st, &cfg.identity_files, &cfg.certificate_files).await?
            }
            AuthMethod::KeyboardInteractive => try_kbd(&mut st).await?,
            AuthMethod::Password => try_password(&mut st).await?,
        };
        if done {
            return Ok(());
        }
    }
    let why = if st.exhausted {
        t!(CATALOG, "auth.exhausted")
    } else {
        t!(CATALOG, "auth.no_method")
    };
    Err(Error::Auth(t!(
        CATALOG,
        "auth.failed",
        why = why,
        user = user,
        host = cfg.host
    )))
}

/// La contraseña se repite mientras quede presupuesto y el usuario la dé.
async fn try_password(st: &mut State<'_>) -> Result<bool> {
    while st.offers(MethodKind::Password) && st.spend() {
        let Some(pw) = st.prompter.password_on(st.user, st.host, st.port).await else {
            return Ok(false);
        };
        // `pw` (Zeroizing) se borra al salir; russh recibe una copia suya.
        let r = st
            .handle
            .authenticate_password(st.user, pw.as_str())
            .await
            .map_err(|e| st.err(e))?;
        if st.record(r) {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn try_kbd(st: &mut State<'_>) -> Result<bool> {
    if !st.offers(MethodKind::KeyboardInteractive) {
        return Ok(false);
    }
    let mut resp = st
        .handle
        .authenticate_keyboard_interactive_start(st.user, None)
        .await
        .map_err(|e| st.err(e))?;
    let mut rounds = 0;
    loop {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods, ..
            } => {
                st.offered = Some(remaining_methods);
                return Ok(false);
            }
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                rounds += 1;
                if rounds > KBD_ROUNDS {
                    st.warnings
                        .push(t!(CATALOG, "auth.kbd_rounds", max = KBD_ROUNDS));
                    return Ok(false);
                }
                let answers: Vec<String> = if prompts.is_empty() {
                    Vec::new()
                } else {
                    if !st.spend() {
                        return Ok(false);
                    }
                    let ps: Vec<(String, bool)> =
                        prompts.into_iter().map(|p| (p.prompt, p.echo)).collect();
                    match st
                        .prompter
                        .keyboard_interactive_on(
                            st.user,
                            st.host,
                            st.port,
                            &name,
                            &instructions,
                            &ps,
                        )
                        .await
                    {
                        Some(a) if a.len() == ps.len() => {
                            a.iter().map(|s| s.as_str().to_owned()).collect()
                        }
                        _ => return Ok(false),
                    }
                };
                resp = st
                    .handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| st.err(e))?;
            }
        }
    }
}

fn default_identities() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return Vec::new();
    };
    let ssh = PathBuf::from(home).join(".ssh");
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .iter()
        .map(|n| ssh.join(n))
        .filter(|p| p.is_file())
        .collect()
}

/// Hash para firmar con RSA según lo que anuncia el servidor (`server-sig-algs`).
/// `None` = `ssh-rsa` (SHA-1), solo con `legacy`.
fn pick_rsa_hash(announced: Option<Option<HashAlg>>, legacy: bool) -> Option<HashAlg> {
    announced
        .flatten()
        .or_else(|| (!legacy).then_some(HashAlg::Sha256))
}

/// `pick_rsa_hash` para una clave de algoritmo `alg`, con aviso si el servidor no anuncia rsa-sha2.
async fn rsa_hash(st: &mut State<'_>, alg: Algorithm) -> Result<Option<HashAlg>> {
    if !matches!(alg, Algorithm::Rsa { .. }) {
        return Ok(None);
    }
    let announced = st
        .handle
        .best_supported_rsa_hash()
        .await
        .map_err(|e| st.err(e))?;
    let hash = pick_rsa_hash(announced, st.legacy);
    if announced.flatten().is_none() {
        let w = match hash {
            None => t!(CATALOG, "auth.rsa_sha1"),
            Some(_) => t!(CATALOG, "auth.rsa_sha2_only"),
        };
        if !st.warnings.contains(&w) {
            st.warnings.push(w);
        }
    }
    Ok(hash)
}

async fn try_keys(st: &mut State<'_>, files: &[PathBuf], cert_files: &[PathBuf]) -> Result<bool> {
    if !st.offers(MethodKind::PublicKey) {
        return Ok(false);
    }
    let files = if files.is_empty() {
        default_identities()
    } else {
        files.to_vec()
    };
    for path in files {
        let Some(key) = load_key(st, &path).await else {
            continue;
        };
        let hash = rsa_hash(st, key.algorithm()).await?;
        let key = Arc::new(key);
        // Como OpenSSH: primero el certificado de la clave, después la clave sola.
        for cert in certificates_for(&key, &path, cert_files) {
            if !st.spend_key() {
                return Ok(false);
            }
            let r = st
                .handle
                .authenticate_openssh_cert(st.user, key.clone(), cert)
                .await
                .map_err(|e| st.err(e))?;
            if st.record(r) {
                return Ok(true);
            }
        }
        if !st.spend_key() {
            break;
        }
        let r = st
            .handle
            .authenticate_publickey(st.user, PrivateKeyWithHashAlg::new(key, hash))
            .await
            .map_err(|e| st.err(e))?;
        if st.record(r) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Certificados de usuario de `key`: `<clave>-cert.pub` junto al fichero y los de
/// `certificate_files` cuya clave pública coincide. Los ilegibles o ajenos se ignoran.
fn certificates_for(key: &PrivateKey, path: &Path, extra: &[PathBuf]) -> Vec<Certificate> {
    let mut name = path.as_os_str().to_owned();
    name.push("-cert.pub");
    std::iter::once(PathBuf::from(name))
        .chain(extra.iter().cloned())
        .filter_map(|p| Certificate::read_file(&p).ok())
        .filter(|c| c.public_key() == key.public_key().key_data())
        .collect()
}

/// `gssapi-with-mic` con el ticket Kerberos del usuario (`kinit`). Sin ticket o sin KDC
/// se avisa y se sigue con el resto de métodos.
#[cfg(all(feature = "gssapi", unix))]
async fn try_gssapi(st: &mut State<'_>, delegate: bool) -> Result<bool> {
    use crate::gssapi::{Gssapi, krb5_oid_der};

    if !st.offers(MethodKind::GssapiWithMic) {
        return Ok(false);
    }
    let mut g = match Gssapi::new(st.host, delegate) {
        Ok(g) => g,
        Err(e) => {
            st.warnings.push(format!("GSSAPI: {e}"));
            return Ok(false);
        }
    };
    let r = st
        .handle
        .authenticate_gssapi_with_mic(st.user, vec![krb5_oid_der()], &mut g)
        .await;
    if let Some(m) = g.server_error.take() {
        st.warnings.push(t!(CATALOG, "auth.gssapi_server", msg = m));
    }
    match r {
        Ok(r) => Ok(st.record(r)),
        Err(e) => {
            st.warnings.push(format!("GSSAPI: {e}"));
            Ok(false)
        }
    }
}

/// Claves de un token PKCS#11 (`pkcs11_provider`). El PIN viene del llavero
/// (`pkcs11-pin:<etiqueta>`) o se pide; nunca de la configuración. Un PIN erróneo
/// no se reintenta: gastaría intentos del token.
#[cfg(feature = "pkcs11")]
async fn try_pkcs11(st: &mut State<'_>, path: &std::path::Path) -> Result<bool> {
    use crate::pkcs11::Module;
    use zeroize::Zeroizing;

    let module = match Module::load(path) {
        Ok(m) => m,
        Err(e) => {
            st.warnings.push(format!("PKCS#11 {}: {e}", path.display()));
            return Ok(false);
        }
    };
    for t in module.tokens() {
        let pin: Option<Zeroizing<String>> = if t.needs_pin {
            match friki_core::secrets::get(&format!("pkcs11-pin:{}", t.label)) {
                Ok(Some(p)) => Some(Zeroizing::new(p)),
                _ => {
                    if !st.spend() {
                        return Ok(false);
                    }
                    let Some(p) = st.prompter.pin(&t.label).await else {
                        continue;
                    };
                    Some(p)
                }
            }
        } else {
            None
        };
        let mut signer = match module.open(&t, pin.as_ref().map(|p| p.as_str())) {
            Ok(s) => s,
            Err(e) => {
                st.warnings.push(format!("PKCS#11 {}: {e}", t.label));
                continue;
            }
        };
        for key in signer.public_keys() {
            if !st.spend_key() {
                return Ok(false);
            }
            let hash = rsa_hash(st, key.algorithm()).await?;
            match st
                .handle
                .authenticate_publickey_with(st.user, key, hash, &mut signer)
                .await
            {
                Ok(r) => {
                    if st.record(r) {
                        return Ok(true);
                    }
                }
                Err(e) => st.warnings.push(format!("PKCS#11 {}: {e}", t.label)),
            }
        }
    }
    Ok(false)
}

/// Una clave privada legible por grupo u otros no se usa (como OpenSSH).
#[cfg(unix)]
fn too_open(path: &std::path::Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode();
    (mode & 0o077 != 0).then_some(mode & 0o777)
}

#[cfg(not(unix))]
fn too_open(_path: &std::path::Path) -> Option<u32> {
    None
}

/// Carga la clave; pide passphrase si está cifrada. `None` = no usable.
async fn load_key(st: &mut State<'_>, path: &std::path::Path) -> Option<russh::keys::PrivateKey> {
    if let Some(mode) = too_open(path) {
        st.warnings.push(t!(
            CATALOG,
            "auth.key_perms",
            path = path.display(),
            mode = format!("{mode:03o}")
        ));
        return None;
    }
    match load_secret_key(path, None) {
        Ok(k) => return Some(k),
        Err(russh::keys::Error::KeyIsEncrypted) => {}
        Err(_) => return None,
    }
    for _ in 0..PASSPHRASE_TRIES {
        if !st.spend() {
            return None;
        }
        let pass = st.prompter.passphrase(path).await?;
        if let Ok(k) = load_secret_key(path, Some(pass.as_str())) {
            return Some(k);
        }
    }
    None
}

/// Agente: `SSH_AUTH_SOCK` (socket Unix; en Windows, pipe con nombre), y en Windows
/// además el pipe del agente de OpenSSH y por último Pageant.
async fn try_agent(st: &mut State<'_>) -> Result<bool> {
    if !st.offers(MethodKind::PublicKey) {
        return Ok(false);
    }
    // Sin agente (sin SSH_AUTH_SOCK, socket muerto): se pasa al siguiente método.
    #[cfg(unix)]
    {
        let Ok(agent) = russh::keys::agent::client::AgentClient::connect_env().await else {
            return Ok(false);
        };
        use_agent(st, agent).await
    }
    #[cfg(windows)]
    {
        use russh::keys::agent::client::AgentClient;
        for path in agent_pipes() {
            if let Ok(agent) = AgentClient::connect_named_pipe(path).await {
                return use_agent(st, agent).await;
            }
        }
        let Ok(agent) = AgentClient::connect_pageant().await else {
            return Ok(false);
        };
        use_agent(st, agent).await
    }
}

/// Pipes de agente candidatos en Windows, por orden.
#[cfg(windows)]
pub(crate) fn agent_pipes() -> Vec<std::ffi::OsString> {
    let mut v = Vec::new();
    if let Some(s) = std::env::var_os("SSH_AUTH_SOCK").filter(|s| !s.is_empty()) {
        v.push(s);
    }
    v.push(r"\\.\pipe\openssh-ssh-agent".into());
    v
}

async fn use_agent<S>(
    st: &mut State<'_>,
    mut agent: russh::keys::agent::client::AgentClient<S>,
) -> Result<bool>
where
    S: russh::keys::agent::client::AgentStream + Unpin + Send,
{
    use russh::keys::agent::AgentIdentity;

    let Ok(ids) = agent.request_identities().await else {
        return Ok(false);
    };
    for id in ids {
        // Certificado cargado en el agente (`ssh-add` con su `-cert.pub`).
        if let AgentIdentity::Certificate { certificate, .. } = id {
            if !st.spend_key() {
                break;
            }
            let hash = rsa_hash(st, certificate.algorithm()).await?;
            if let Ok(r) = st
                .handle
                .authenticate_certificate_with(st.user, certificate, hash, &mut agent)
                .await
                && st.record(r)
            {
                return Ok(true);
            }
            continue;
        }
        let AgentIdentity::PublicKey { key, .. } = id else {
            continue;
        };
        if !st.spend_key() {
            break;
        }
        let hash = rsa_hash(st, key.algorithm()).await?;
        // Un agente que se niega a firmar solo descarta esa identidad.
        if let Ok(r) = st
            .handle
            .authenticate_publickey_with(st.user, key, hash, &mut agent)
            .await
            && st.record(r)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn keygen(args: &[&str]) -> bool {
        Command::new("ssh-keygen")
            .args(["-q", "-N", ""])
            .args(args)
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn descubre_cert_junto_a_la_clave_y_ignora_ajenos_o_basura() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n).to_string_lossy().into_owned();
        let (ca, k, otra) = (p("ca"), p("id"), p("otra"));
        if !(keygen(&["-t", "ed25519", "-f", &ca])
            && keygen(&["-t", "ed25519", "-f", &k])
            && keygen(&["-t", "ed25519", "-f", &otra])
            && keygen(&["-s", &ca, "-I", "t", "-n", "u", &format!("{k}.pub")])
            && keygen(&["-s", &ca, "-I", "o", "-n", "u", &format!("{otra}.pub")]))
        {
            eprintln!("SALTADA: ssh-keygen no disponible");
            return;
        }
        let key = load_secret_key(&k, None).unwrap();
        let path = Path::new(&k);
        // Sin certificado explícito: solo `id-cert.pub`.
        assert_eq!(certificates_for(&key, path, &[]).len(), 1);
        // El certificado de otra clave no se asocia; un fichero basura o ausente, tampoco.
        std::fs::write(p("basura-cert.pub"), "no es un certificado").unwrap();
        let extra = [
            PathBuf::from(p("otra-cert.pub")),
            PathBuf::from(p("basura-cert.pub")),
            PathBuf::from(p("no-existe-cert.pub")),
        ];
        assert_eq!(certificates_for(&key, path, &extra).len(), 1);
        // Un certificado explícito de la propia clave sí cuenta, aunque esté en otro sitio.
        std::fs::rename(p("id-cert.pub"), p("suelto.pub")).unwrap();
        let extra = [PathBuf::from(p("suelto.pub"))];
        assert_eq!(certificates_for(&key, path, &extra).len(), 1);
        assert!(certificates_for(&key, path, &[]).is_empty());
    }
    #[test]
    fn rsa_solo_firma_con_sha1_en_modo_heredado() {
        for announced in [None, Some(None)] {
            assert_eq!(pick_rsa_hash(announced, false), Some(HashAlg::Sha256));
            assert_eq!(pick_rsa_hash(announced, true), None);
        }
        let best = Some(Some(HashAlg::Sha512));
        assert_eq!(pick_rsa_hash(best, true), Some(HashAlg::Sha512));
    }
}
