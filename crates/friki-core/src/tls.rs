//! Verificador de certificados de servidor con revocación por CRL (TODO.md §9).
//!
//! Se apoya en `WebPkiServerVerifier` de rustls. OCSP no se hace: webpki ignora la respuesta
//! grapada y la consulta en línea exigiría un cliente HTTP propio.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, CertificateRevocationListDer, ServerName, UnixTime};
use rustls::{
    CertificateError, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
};

use crate::config::{RevocationMode, TlsRevocation};
use crate::i18n::CATALOG;
use crate::{Error, Result};
use friki_i18n::t;

/// Texto (en español) que debe mostrarse si tras el handshake [`Degraded`] está activo;
/// [`soft_notice`] lo da en el idioma activo.
pub const SOFT_NOTICE: &str =
    "TLS: ninguna CRL permitió comprobar la revocación del certificado (modo suave); aceptado";

/// [`SOFT_NOTICE`] en el idioma activo.
pub fn soft_notice() -> String {
    t!(CATALOG, "net.tls.soft_notice")
}

/// Se activa cuando el modo suave aceptó un certificado cuya revocación no se pudo comprobar.
pub type Degraded = Arc<AtomicBool>;

fn bad(msg: String) -> Error {
    Error::Parse {
        path: "tls_revocation".into(),
        msg,
    }
}

fn load_crls(cfg: &TlsRevocation) -> Result<Vec<CertificateRevocationListDer<'static>>> {
    let mut out = Vec::new();
    for f in &cfg.crl_files {
        let data = std::fs::read(f)?;
        let n = out.len();
        if data.starts_with(b"-----BEGIN") {
            for c in CertificateRevocationListDer::pem_slice_iter(&data) {
                out.push(c.map_err(|e| {
                    bad(t!(CATALOG, "net.tls.crl_read", file = f.display(), err = e))
                })?);
            }
        } else {
            out.push(CertificateRevocationListDer::from(data));
        }
        if out.len() == n {
            return Err(bad(t!(CATALOG, "net.tls.crl_none", file = f.display())));
        }
    }
    Ok(out)
}

/// `None` con el modo `Off`: el llamador usa `with_root_certificates` como siempre. Con modo
/// activo y sin CRL configuradas es un error (nada que comprobar), nunca un aviso callado.
pub fn revocation_verifier(
    roots: RootCertStore,
    provider: Arc<CryptoProvider>,
    cfg: &TlsRevocation,
) -> Result<Option<(Arc<dyn ServerCertVerifier>, Degraded)>> {
    if cfg.mode == RevocationMode::Off {
        return Ok(None);
    }
    if cfg.crl_files.is_empty() {
        return Err(bad(t!(CATALOG, "net.tls.no_crl_files")));
    }
    let crls = load_crls(cfg)?;
    let roots = Arc::new(roots);
    let build = |lax: bool| {
        let mut b = WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
            .with_crls(crls.clone());
        if lax {
            b = b.allow_unknown_revocation_status();
        }
        b.build().map_err(|e| bad(e.to_string()))
    };
    let degraded = Degraded::default();
    let v: Arc<dyn ServerCertVerifier> = if cfg.mode == RevocationMode::Strict {
        build(false)?
    } else {
        Arc::new(Soft {
            strict: build(false)?,
            lax: build(true)?,
            degraded: degraded.clone(),
        })
    };
    Ok(Some((v, degraded)))
}

/// Primero estricto; si el único fallo es «estado desconocido», reintenta sin esa exigencia
/// y lo deja anotado. Cualquier otro error (incluido `Revoked`) se propaga.
#[derive(Debug)]
struct Soft {
    strict: Arc<WebPkiServerVerifier>,
    lax: Arc<WebPkiServerVerifier>,
    degraded: Degraded,
}

impl ServerCertVerifier for Soft {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        match self.strict.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Err(TlsError::InvalidCertificate(CertificateError::UnknownRevocationStatus)) => {
                let ok = self.lax.verify_server_cert(
                    end_entity,
                    intermediates,
                    server_name,
                    ocsp_response,
                    now,
                )?;
                self.degraded.store(true, Ordering::Relaxed);
                Ok(ok)
            }
            r => r,
        }
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.strict.verify_tls12_signature(m, c, d)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.strict.verify_tls13_signature(m, c, d)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.strict.supported_verify_schemes()
    }
}
