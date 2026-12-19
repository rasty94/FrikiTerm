//! Idioma de la interfaz (español original, inglés traducido).
//!
//! * El idioma activo es global al proceso (`init` / `set_lang` / `lang`).
//! * Cada crate tiene sus cadenas en `locales/{es,en}/<área>.json` (JSON anidado) y las
//!   declara con [`catalog!`]; la clave completa es `<área>.<ruta.anidada>`.
//! * Falta una clave en el idioma activo: se usa el español; si tampoco está, la propia clave.
//!
//! Se prefirió un módulo propio a `rust-i18n`: ese crate arrastra `serde_yaml` (sin mantenimiento,
//! `cargo deny` con `unmaintained = "all"` lo rechaza) y un árbol de dependencias de compilación
//! mucho mayor que los ~150 líneas que necesitamos. Ver `docs/I18N.md`.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
        }
    }

    /// Preferencia explícita: solo `es` o `en` (admite `es_ES.UTF-8`, `en-US`…). `auto` y el resto: `None`.
    pub fn parse(s: &str) -> Option<Lang> {
        let s = s.trim().to_ascii_lowercase();
        let (head, rest) = s.split_at(s.len().min(2));
        if rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        match head {
            "es" => Some(Lang::Es),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// Idioma del sistema: empieza por `es` → español; cualquier otro → inglés.
    fn from_system(s: &str) -> Lang {
        if s.trim().to_ascii_lowercase().starts_with("es") {
            Lang::Es
        } else {
            Lang::En
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0); // 0 = es (original; así las pruebas sin `init` son deterministas), 1 = en

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 0 {
        Lang::Es
    } else {
        Lang::En
    }
}

pub fn set_lang(l: Lang) {
    LANG.store(u8::from(l == Lang::En), Ordering::Relaxed);
}

/// Decide el idioma: preferencia explícita > `FRIKI_LANG` > sistema > inglés. Pura, para probarla.
pub fn resolve(pref: Option<&str>, friki_lang: Option<&str>, system: Option<&str>) -> Lang {
    pref.and_then(Lang::parse)
        .or_else(|| friki_lang.and_then(Lang::parse))
        .or_else(|| system.map(Lang::from_system))
        .unwrap_or(Lang::En)
}

/// Fija y devuelve el idioma global. `pref`: `Some("es"|"en")` explícito; `None`/`"auto"`: entorno.
pub fn init(pref: Option<&str>) -> Lang {
    let l = resolve(
        pref,
        std::env::var("FRIKI_LANG").ok().as_deref(),
        sys_locale::get_locale().as_deref(),
    );
    set_lang(l);
    l
}

/// Fichero de un catálogo: (área, JSON español, JSON inglés).
pub type File = (&'static str, &'static str, &'static str);

/// Cadenas de un crate. Se declara como `static` con [`catalog!`].
pub struct Catalog {
    files: &'static [File],
    maps: OnceLock<[HashMap<String, String>; 2]>,
}

impl Catalog {
    pub const fn new(files: &'static [File]) -> Self {
        Self {
            files,
            maps: OnceLock::new(),
        }
    }

    fn maps(&self) -> &[HashMap<String, String>; 2] {
        self.maps.get_or_init(|| {
            let load = |i: usize| {
                let mut m = HashMap::new();
                for f in self.files {
                    let src = if i == 0 { f.1 } else { f.2 };
                    flatten_str(f.0, src, &mut m)
                        .unwrap_or_else(|e| panic!("locales {} ({i}): {e}", f.0));
                }
                m
            };
            [load(0), load(1)]
        })
    }

    /// Texto sin interpolar en el idioma activo (con respaldo al español), si existe la clave.
    pub fn lookup(&self, key: &str) -> Option<&str> {
        self.lookup_in(lang(), key)
    }

    /// Como [`Catalog::lookup`] pero en un idioma dado, sin tocar el global (para pruebas en paralelo).
    pub fn lookup_in(&self, l: Lang, key: &str) -> Option<&str> {
        let m = self.maps();
        let first = if l == Lang::Es { 0 } else { 1 };
        m[first]
            .get(key)
            .or_else(|| m[0].get(key))
            .map(String::as_str)
    }

    /// Traduce `key` y sustituye `{nombre}` por los argumentos. Sin clave: devuelve la clave.
    pub fn tr(&self, key: &str, args: &[(&str, String)]) -> String {
        let mut out = self.lookup(key).unwrap_or(key).to_string();
        for (name, value) in args {
            out = out.replace(&format!("{{{name}}}"), value);
        }
        out
    }

    /// Claves de cada idioma, para las pruebas de completitud.
    pub fn keys(&self) -> [Vec<&str>; 2] {
        let m = self.maps();
        [0, 1].map(|i| m[i].keys().map(String::as_str).collect())
    }
}

/// Aplana un JSON anidado a `área.a.b` → texto. Solo admite objetos y cadenas.
pub fn flatten_str(area: &str, src: &str, out: &mut HashMap<String, String>) -> Result<(), String> {
    fn walk(
        prefix: &str,
        v: serde_json::Value,
        out: &mut HashMap<String, String>,
    ) -> Result<(), String> {
        match v {
            serde_json::Value::String(s) => {
                out.insert(prefix.to_string(), s);
                Ok(())
            }
            serde_json::Value::Object(o) => o
                .into_iter()
                .try_for_each(|(k, v)| walk(&format!("{prefix}.{k}"), v, out)),
            _ => Err(format!("`{prefix}`: solo se admiten objetos y cadenas")),
        }
    }
    let v: serde_json::Value = serde_json::from_str(src).map_err(|e| e.to_string())?;
    walk(area, v, out)
}

/// `static CAT: Catalog = friki_i18n::catalog!("errores", "ui");` lee `locales/{es,en}/<área>.json`
/// del crate que lo invoca.
#[macro_export]
macro_rules! catalog {
    ($($area:literal),+ $(,)?) => {
        $crate::Catalog::new(&[$((
            $area,
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/es/", $area, ".json")),
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/en/", $area, ".json")),
        )),+])
    };
}

/// `t!(CAT, "area.clave")` o `t!(CAT, "area.clave", nombre = valor, ...)`.
#[macro_export]
macro_rules! t {
    ($cat:expr, $key:expr) => { $cat.tr($key, &[]) };
    ($cat:expr, $key:expr, $($n:ident = $v:expr),+ $(,)?) => {
        $cat.tr($key, &[$((stringify!($n), ($v).to_string())),+])
    };
}

#[cfg(test)]
mod tests;
