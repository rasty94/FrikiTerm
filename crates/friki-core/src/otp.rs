//! Códigos de un solo uso: HOTP (RFC 4226) y TOTP (RFC 6238), y el almacén de entradas.
//! El secreto vive en el llavero (cuenta `otp:{id}`, en Base32); `otp.toml` solo tiene metadatos.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use hmac::{EagerHash, Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, fsutil, secrets};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Algorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Kind {
    Totp {
        #[serde(default = "default_period")]
        period: u32,
    },
    Hotp {
        counter: u64,
    },
}

/// Metadatos de una entrada OTP. El secreto no está aquí: ver `secrets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtpEntry {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    #[serde(default)]
    pub algorithm: Algorithm,
    #[serde(default = "default_digits")]
    pub digits: u8,
    pub kind: Kind,
}

fn default_digits() -> u8 {
    6
}

fn default_period() -> u32 {
    30
}

fn otp_err(key: &str) -> Error {
    Error::Otp(crate::i18n::CATALOG.tr(key, &[]))
}

impl OtpEntry {
    /// Rangos que necesita el generador: 6..=8 dígitos y periodo mayor que 0.
    fn check(&self) -> Result<()> {
        if !(6..=8).contains(&self.digits) {
            return Err(otp_err("otp.digits_range"));
        }
        if let Kind::Totp { period: 0 } = self.kind {
            return Err(otp_err("otp.period_zero"));
        }
        Ok(())
    }
}

fn hmac_digest(key: &[u8], msg: &[u8], alg: Algorithm) -> Vec<u8> {
    fn run<D: EagerHash>(key: &[u8], msg: &[u8]) -> Vec<u8> {
        // HMAC admite claves de cualquier longitud: no falla nunca.
        let mut mac =
            <Hmac<D> as KeyInit>::new_from_slice(key).expect("HMAC acepta cualquier clave");
        mac.update(msg);
        mac.finalize().into_bytes().to_vec()
    }
    match alg {
        Algorithm::Sha1 => run::<sha1::Sha1>(key, msg),
        Algorithm::Sha256 => run::<sha2::Sha256>(key, msg),
        Algorithm::Sha512 => run::<sha2::Sha512>(key, msg),
    }
}

/// Código HOTP (RFC 4226 §5.3) de `digits` dígitos con ceros a la izquierda.
/// `digits` debe estar entre 6 y 8 (lo comprueban los llamadores).
pub fn hotp(secret: &[u8], counter: u64, digits: u8, alg: Algorithm) -> String {
    debug_assert!((6..=8).contains(&digits));
    let mac = hmac_digest(secret, &counter.to_be_bytes(), alg);
    let off = usize::from(mac[mac.len() - 1] & 0x0f);
    let bin = u32::from_be_bytes([mac[off] & 0x7f, mac[off + 1], mac[off + 2], mac[off + 3]]);
    let code = bin % 10u32.pow(u32::from(digits));
    format!("{code:0width$}", width = usize::from(digits))
}

/// Código TOTP (RFC 6238): HOTP con contador `tiempo / periodo`. `period` debe ser > 0.
pub fn totp(secret: &[u8], unix_time: u64, period: u32, digits: u8, alg: Algorithm) -> String {
    debug_assert!(period > 0);
    hotp(secret, unix_time / u64::from(period), digits, alg)
}

/// Decodifica Base32 (RFC 4648) ignorando espacios, mayúsculas/minúsculas y el relleno `=`.
pub fn decode_secret(b32: &str) -> Result<Vec<u8>> {
    let clean: Zeroizing<String> = Zeroizing::new(
        b32.chars()
            .filter(|c| !c.is_whitespace() && *c != '=')
            .map(|c| c.to_ascii_uppercase())
            .collect(),
    );
    if clean.is_empty() {
        return Err(otp_err("otp.secret_empty"));
    }
    data_encoding::BASE32_NOPAD
        .decode(clean.as_bytes())
        .map_err(|_| otp_err("otp.secret_base32"))
}

fn percent_decode(s: &str) -> Result<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b
                .get(i + 1..i + 3)
                .filter(|h| h.iter().all(u8::is_ascii_hexdigit));
            let byte = hex
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| otp_err("otp.uri_escape"))?;
            out.push(byte);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| otp_err("otp.uri_utf8"))
}

/// Parsea `otpauth://totp|hotp/Emisor:cuenta?secret=…&issuer=…&algorithm=…&digits=…&period=…|counter=…`.
/// Devuelve la entrada con `id` vacío (lo asigna `add`) y el secreto decodificado.
/// Los errores nunca incluyen el secreto ni el texto de la URI.
pub fn parse_uri(uri: &str) -> Result<(OtpEntry, Vec<u8>)> {
    let rest = uri
        .trim()
        .strip_prefix("otpauth://")
        .ok_or_else(|| otp_err("otp.not_otpauth"))?;
    let (path, query) = rest
        .split_once('?')
        .ok_or_else(|| otp_err("otp.query_missing"))?;
    let (kind_name, label) = path
        .split_once('/')
        .ok_or_else(|| otp_err("otp.label_missing"))?;
    let label = percent_decode(label)?;

    let mut params = HashMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        params.insert(k.to_ascii_lowercase(), Zeroizing::new(percent_decode(v)?));
    }
    let param = |k: &str| params.get(k).map(|v| v.as_str()).filter(|v| !v.is_empty());

    // El emisor del parámetro `issuer` gana al del prefijo de la etiqueta.
    let (label_issuer, account) = match label.split_once(':') {
        Some((i, a)) => (Some(i.trim()), a.trim()),
        None => (None, label.trim()),
    };
    if account.is_empty() {
        return Err(otp_err("otp.label_empty"));
    }
    let issuer = param("issuer")
        .or(label_issuer.filter(|i| !i.is_empty()))
        .map(str::to_string);

    let algorithm = match param("algorithm").map(str::to_ascii_uppercase).as_deref() {
        None | Some("SHA1") => Algorithm::Sha1,
        Some("SHA256") => Algorithm::Sha256,
        Some("SHA512") => Algorithm::Sha512,
        Some(_) => return Err(otp_err("otp.algorithm")),
    };
    let digits = match param("digits") {
        None => default_digits(),
        Some(d) => d.parse().map_err(|_| otp_err("otp.digits_invalid"))?,
    };
    let kind = match kind_name.to_ascii_lowercase().as_str() {
        "totp" => Kind::Totp {
            period: match param("period") {
                None => default_period(),
                Some(p) => p.parse().map_err(|_| otp_err("otp.period_invalid"))?,
            },
        },
        "hotp" => Kind::Hotp {
            counter: param("counter")
                .ok_or_else(|| otp_err("otp.counter_missing"))?
                .parse()
                .map_err(|_| otp_err("otp.counter_invalid"))?,
        },
        _ => return Err(otp_err("otp.type_unknown")),
    };
    let secret = decode_secret(param("secret").ok_or_else(|| otp_err("otp.secret_missing"))?)?;

    let entry = OtpEntry {
        id: String::new(),
        label: account.to_string(),
        issuer,
        algorithm,
        digits,
        kind,
    };
    entry.check()?;
    Ok((entry, secret))
}

const STORE_FILE: &str = "otp.toml";

#[derive(Serialize, Deserialize, Default)]
struct StoreFile {
    #[serde(default)]
    entries: Vec<OtpEntry>,
}

fn store_path(dir: &Path) -> PathBuf {
    dir.join(STORE_FILE)
}

fn account(id: &str) -> String {
    format!("otp:{id}")
}

/// Lee `otp.toml` (inexistente = sin entradas).
fn read_store(dir: &Path) -> Result<Vec<OtpEntry>> {
    let text = match std::fs::read_to_string(store_path(dir)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let f: StoreFile = toml::from_str(&text).map_err(|e| Error::Parse {
        path: STORE_FILE.into(),
        msg: e.to_string(),
    })?;
    Ok(f.entries)
}

/// Escribe `otp.toml` de forma atómica. Solo metadatos: nunca secretos.
fn write_store(dir: &Path, entries: &[OtpEntry]) -> Result<()> {
    let text = toml::to_string_pretty(&StoreFile {
        entries: entries.to_vec(),
    })
    .map_err(|e| Error::Parse {
        path: STORE_FILE.into(),
        msg: e.to_string(),
    })?;
    fsutil::write_atomic(&store_path(dir), text.as_bytes())
}

/// Slug de la etiqueta (ASCII en minúsculas, guiones), sin repetir ids existentes.
fn unique_id(label: &str, existing: &[OtpEntry]) -> String {
    let mut slug = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let base = match slug.trim_end_matches('-') {
        "" => "otp".to_string(),
        s => s.to_string(),
    };
    let mut id = base.clone();
    let mut n = 2;
    while existing.iter().any(|e| e.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Entradas guardadas en `dir/otp.toml`.
pub fn list(dir: &Path) -> Result<Vec<OtpEntry>> {
    read_store(dir)
}

/// Añade una entrada. Con `id` vacío se genera uno a partir de la etiqueta.
/// El secreto se guarda en el llavero; el TOML solo recibe los metadatos.
pub fn add(dir: &Path, mut entry: OtpEntry, secret: &[u8]) -> Result<OtpEntry> {
    entry.check()?;
    fsutil::with_lock(&store_path(dir), || {
        let mut entries = read_store(dir)?;
        if entry.id.is_empty() {
            entry.id = unique_id(&entry.label, &entries);
        } else if entries.iter().any(|e| e.id == entry.id) {
            return Err(otp_err("otp.id_exists"));
        }
        secrets::set(
            &account(&entry.id),
            &Zeroizing::new(data_encoding::BASE32_NOPAD.encode(secret)),
        )?;
        entries.push(entry.clone());
        if let Err(e) = write_store(dir, &entries) {
            // Sin metadatos el secreto no sirve de nada: no dejarlo huérfano en el llavero.
            let _ = secrets::delete(&account(&entry.id));
            return Err(e);
        }
        Ok(entry)
    })
}

/// Borra la entrada y su secreto del llavero. Un id inexistente no es un error.
pub fn remove(dir: &Path, id: &str) -> Result<()> {
    fsutil::with_lock(&store_path(dir), || {
        let mut entries = read_store(dir)?;
        let before = entries.len();
        entries.retain(|e| e.id != id);
        if entries.len() != before {
            write_store(dir, &entries)?;
        }
        secrets::delete(&account(id))
    })
}

/// Código actual de la entrada `id` y segundos hasta que cambia (0 en HOTP).
/// En HOTP avanza el contador y lo guarda antes de devolver el código, para no repetirlo.
pub fn code(dir: &Path, id: &str, now: u64) -> Result<(String, u32)> {
    fsutil::with_lock(&store_path(dir), || {
        let mut entries = read_store(dir)?;
        let entry = entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| otp_err("otp.not_found"))?;
        entry.check()?;
        let b32 = secrets::get(&account(id))?.ok_or_else(|| otp_err("otp.no_secret"))?;
        let b32 = Zeroizing::new(b32);
        let secret = Zeroizing::new(decode_secret(&b32)?);
        let (digits, alg) = (entry.digits, entry.algorithm);
        let (out, is_hotp) = match &mut entry.kind {
            Kind::Totp { period } => {
                let left = *period - (now % u64::from(*period)) as u32;
                ((totp(&secret, now, *period, digits, alg), left), false)
            }
            Kind::Hotp { counter } => {
                let c = hotp(&secret, *counter, digits, alg);
                *counter = counter
                    .checked_add(1)
                    .ok_or_else(|| otp_err("otp.counter_exhausted"))?;
                ((c, 0), true)
            }
        };
        if is_hotp {
            write_store(dir, &entries)?;
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_SECRET: &[u8] = b"12345678901234567890";

    fn totp_entry(period: u32, digits: u8, alg: Algorithm) -> OtpEntry {
        OtpEntry {
            id: "t".into(),
            label: "t".into(),
            issuer: None,
            algorithm: alg,
            digits,
            kind: Kind::Totp { period },
        }
    }

    #[test]
    fn hotp_rfc4226_appendix_d() {
        let want = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, code) in want.iter().enumerate() {
            assert_eq!(
                hotp(RFC_SECRET, counter as u64, 6, Algorithm::Sha1),
                *code,
                "contador {counter}"
            );
        }
    }

    #[test]
    fn totp_rfc6238_appendix_b() {
        // Semillas de 20, 32 y 64 bytes según el RFC (una por algoritmo).
        let s256: &[u8] = b"12345678901234567890123456789012";
        let s512: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";
        let cases: [(Algorithm, &[u8], [&str; 6]); 3] = [
            (
                Algorithm::Sha1,
                RFC_SECRET,
                [
                    "94287082", "07081804", "14050471", "89005924", "69279037", "65353130",
                ],
            ),
            (
                Algorithm::Sha256,
                s256,
                [
                    "46119246", "68084774", "67062674", "91819424", "90698825", "77737706",
                ],
            ),
            (
                Algorithm::Sha512,
                s512,
                [
                    "90693936", "25091201", "99943326", "93441116", "38618901", "47863826",
                ],
            ),
        ];
        let times = [
            59u64,
            1_111_111_109,
            1_111_111_111,
            1_234_567_890,
            2_000_000_000,
            20_000_000_000,
        ];
        for (alg, seed, codes) in cases {
            for (t, code) in times.iter().zip(codes) {
                assert_eq!(totp(seed, *t, 30, 8, alg), code, "{alg:?} t={t}");
            }
        }
    }

    #[test]
    fn totp_pads_with_zeros_and_respects_period() {
        // 07081804 empieza por cero: el relleno debe conservarse.
        assert_eq!(
            totp(RFC_SECRET, 1_111_111_109, 30, 8, Algorithm::Sha1),
            "07081804"
        );
        // Dentro del mismo periodo el código no cambia.
        assert_eq!(
            totp(RFC_SECRET, 60, 60, 6, Algorithm::Sha1),
            totp(RFC_SECRET, 119, 60, 6, Algorithm::Sha1)
        );
    }

    #[test]
    fn base32_decodes_rfc4648_and_tolerates_formatting() {
        assert_eq!(decode_secret("MZXW6===").unwrap(), b"foo");
        assert_eq!(decode_secret("MZXW6").unwrap(), b"foo");
        let want = b"Hello!\xde\xad\xbe\xef";
        assert_eq!(decode_secret("JBSWY3DPEHPK3PXP").unwrap(), want);
        assert_eq!(decode_secret(" jbsw y3dp  ehpk3pxp ").unwrap(), want);
    }

    #[test]
    fn base32_rejects_bad_input() {
        assert!(decode_secret("").is_err());
        assert!(decode_secret("  = ").is_err());
        assert!(decode_secret("1").is_err()); // el '1' no está en el alfabeto
        assert!(decode_secret("!!!").is_err());
    }

    #[test]
    fn parse_totp_uri_with_all_parameters() {
        let uri = "otpauth://totp/ACME%20Co:john%40example.com?secret=JBSWY3DPEHPK3PXP\
                   &issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60";
        let (e, secret) = parse_uri(uri).unwrap();
        assert_eq!(e.label, "john@example.com");
        assert_eq!(e.issuer.as_deref(), Some("ACME Co"));
        assert_eq!(e.algorithm, Algorithm::Sha256);
        assert_eq!(e.digits, 8);
        assert_eq!(e.kind, Kind::Totp { period: 60 });
        assert_eq!(secret, b"Hello!\xde\xad\xbe\xef");
        assert!(e.id.is_empty());
    }

    #[test]
    fn parse_uri_defaults_and_issuer_from_label() {
        let (e, _) = parse_uri("otpauth://totp/Ejemplo:ana?secret=MZXW6").unwrap();
        assert_eq!(e.label, "ana");
        assert_eq!(e.issuer.as_deref(), Some("Ejemplo"));
        assert_eq!(e.algorithm, Algorithm::Sha1);
        assert_eq!(e.digits, 6);
        assert_eq!(e.kind, Kind::Totp { period: 30 });
    }

    #[test]
    fn parse_hotp_uri() {
        let (e, secret) = parse_uri("otpauth://hotp/cuenta?secret=MZXW6===&counter=5").unwrap();
        assert_eq!(e.kind, Kind::Hotp { counter: 5 });
        assert_eq!(e.issuer, None);
        assert_eq!(secret, b"foo");
    }

    #[test]
    fn parse_uri_rejects_bad_input_without_echoing_secret() {
        let bad = [
            "https://example.com/?secret=MZXW6",
            "otpauth://steam/x?secret=MZXW6",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=",
            "otpauth://totp/x?secret=!!!",
            "otpauth://totp/x?secret=MZXW6&digits=5",
            "otpauth://totp/x?secret=MZXW6&digits=abc",
            "otpauth://totp/x?secret=MZXW6&period=0",
            "otpauth://totp/x?secret=MZXW6&algorithm=MD5",
            "otpauth://hotp/x?secret=MZXW6",
            "otpauth://totp/?secret=MZXW6",
            "otpauth://totp/x?secret=MZXW6%ZZ",
        ];
        for uri in bad {
            assert!(parse_uri(uri).is_err(), "debía fallar: {uri}");
        }
        let err = parse_uri("otpauth://totp/x?secret=MZXW6&digits=5")
            .unwrap_err()
            .to_string();
        assert!(
            !err.contains("MZXW6"),
            "el error no debe incluir el secreto: {err}"
        );
    }

    #[test]
    fn unique_id_slugs_and_dedupes() {
        let mut existing = vec![];
        assert_eq!(unique_id("ACME Co: john@x", &existing), "acme-co-john-x");
        existing.push(OtpEntry {
            id: "acme-co-john-x".into(),
            ..totp_entry(30, 6, Algorithm::Sha1)
        });
        assert_eq!(unique_id("ACME Co: john@x", &existing), "acme-co-john-x-2");
        assert_eq!(unique_id("¿¿??", &[]), "otp");
    }

    #[test]
    fn store_roundtrip_in_tempdir() {
        let d = tempfile::tempdir().unwrap();
        let entries = vec![
            OtpEntry {
                id: "a".into(),
                label: "ana".into(),
                issuer: Some("Ejemplo".into()),
                algorithm: Algorithm::Sha512,
                digits: 8,
                kind: Kind::Totp { period: 60 },
            },
            OtpEntry {
                id: "b".into(),
                label: "bruno".into(),
                issuer: None,
                algorithm: Algorithm::Sha1,
                digits: 6,
                kind: Kind::Hotp { counter: 42 },
            },
        ];
        write_store(d.path(), &entries).unwrap();
        assert_eq!(read_store(d.path()).unwrap(), entries);
        assert_eq!(list(d.path()).unwrap(), entries);
    }

    #[test]
    fn store_missing_file_is_empty_and_defaults_apply() {
        let d = tempfile::tempdir().unwrap();
        assert!(list(d.path()).unwrap().is_empty());
        std::fs::write(
            d.path().join(STORE_FILE),
            "[[entries]]\nid = \"x\"\nlabel = \"y\"\nkind = { type = \"totp\" }\n",
        )
        .unwrap();
        let e = list(d.path()).unwrap().pop().unwrap();
        assert_eq!(e.digits, 6);
        assert_eq!(e.algorithm, Algorithm::Sha1);
        assert_eq!(e.kind, Kind::Totp { period: 30 });
    }

    #[test]
    fn store_rejects_broken_toml() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(STORE_FILE), "[[entries]\n").unwrap();
        assert!(matches!(list(d.path()), Err(Error::Parse { .. })));
    }

    #[test]
    fn entry_check_limits() {
        assert!(totp_entry(30, 5, Algorithm::Sha1).check().is_err());
        assert!(totp_entry(30, 9, Algorithm::Sha1).check().is_err());
        assert!(totp_entry(0, 6, Algorithm::Sha1).check().is_err());
        assert!(totp_entry(30, 8, Algorithm::Sha512).check().is_ok());
    }
}
