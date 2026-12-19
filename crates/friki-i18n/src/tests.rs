use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[test]
fn resolve_prefiere_explicito_luego_variable_luego_sistema() {
    assert_eq!(resolve(Some("en"), Some("es"), Some("es-ES")), Lang::En);
    assert_eq!(resolve(None, Some("es"), Some("en-US")), Lang::Es);
    assert_eq!(resolve(Some("auto"), None, Some("es_ES.UTF-8")), Lang::Es);
    assert_eq!(resolve(None, Some("fr"), Some("ES-mx")), Lang::Es);
}

#[test]
fn resolve_cae_a_ingles() {
    assert_eq!(resolve(None, None, Some("fr-FR")), Lang::En);
    assert_eq!(resolve(None, None, None), Lang::En);
    assert_eq!(resolve(Some("xx"), Some(""), None), Lang::En);
    // `esperanto`/`est` no son español: solo `es` seguido de separador cuenta como preferencia explícita.
    assert_eq!(Lang::parse("est"), None);
}

#[test]
fn init_con_preferencia_fija_el_idioma_global() {
    // Un solo test toca el global para no pelearse con otros en paralelo.
    assert_eq!(init(Some("es")), Lang::Es);
    assert_eq!(lang(), Lang::Es);
    assert_eq!(init(Some("en")), Lang::En);
    assert_eq!(lang(), Lang::En);
    static CAT: Catalog = Catalog::new(&[(
        "t",
        r#"{"hola":"Hola, {n}","solo_es":"Solo es","a":{"b":"x"}}"#,
        r#"{"hola":"Hello, {n}","a":{"b":"y"}}"#,
    )]);
    assert_eq!(t!(CAT, "t.hola", n = "Ana"), "Hello, Ana");
    assert_eq!(t!(CAT, "t.a.b"), "y");
    assert_eq!(t!(CAT, "t.solo_es"), "Solo es"); // respaldo al español
    assert_eq!(t!(CAT, "t.nada"), "t.nada"); // sin clave: la clave
    set_lang(Lang::Es);
    assert_eq!(t!(CAT, "t.hola", n = 3), "Hola, 3");
}

/// Todos los `locales/` del repo (crates y backend de Desktop): mismos ficheros, mismas claves
/// y mismos `{marcadores}` en es y en.
#[test]
fn todas_las_claves_existen_en_los_dos_idiomas() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(raiz.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path().join("locales"))
        .filter(|p| p.is_dir())
        .collect();
    let tauri = raiz.join("apps/desktop/src-tauri/locales");
    if tauri.is_dir() {
        dirs.push(tauri);
    }
    let mut fallos = Vec::new();
    for d in dirs {
        let cargar = |lang: &str| -> BTreeMap<String, BTreeMap<String, String>> {
            let mut r = BTreeMap::new();
            for e in std::fs::read_dir(d.join(lang)).into_iter().flatten() {
                let p = e.unwrap().path();
                let area = p.file_stem().unwrap().to_str().unwrap().to_string();
                let mut m = HashMap::new();
                flatten_str(&area, &std::fs::read_to_string(&p).unwrap(), &mut m)
                    .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                r.insert(area, m.into_iter().collect());
            }
            r
        };
        let (es, en) = (cargar("es"), cargar("en"));
        let areas: BTreeSet<_> = es.keys().chain(en.keys()).collect();
        for a in areas {
            let (e, n) = (es.get(a), en.get(a));
            let (Some(e), Some(n)) = (e, n) else {
                fallos.push(format!(
                    "{}: falta el fichero `{a}.json` en {}",
                    d.display(),
                    if e.is_none() { "es" } else { "en" }
                ));
                continue;
            };
            for (k, v) in e {
                match n.get(k) {
                    None => fallos.push(format!("{}: `{k}` no está en en/", d.display())),
                    Some(t) if marcadores(v) != marcadores(t) => fallos.push(format!(
                        "{}: `{k}` tiene marcadores distintos en es y en",
                        d.display()
                    )),
                    _ => {}
                }
            }
            fallos.extend(
                n.keys()
                    .filter(|k| !e.contains_key(*k))
                    .map(|k| format!("{}: `{k}` no está en es/", d.display())),
            );
        }
    }
    assert!(fallos.is_empty(), "{}", fallos.join("\n"));
}

fn marcadores(s: &str) -> BTreeSet<&str> {
    s.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}').map(|x| x.0))
        .collect()
}

/// Las claves literales del código (`"área.clave"` y `m!("clave")` de la CLI) existen en los
/// `locales/` de su crate: una errata se vería en pantalla como la clave en vez del texto.
/// Las claves construidas en tiempo de ejecución (`format!`) no se comprueban.
#[test]
fn las_claves_del_codigo_existen() {
    fn rs(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten() {
            let p = e.unwrap().path();
            if p.is_dir() {
                rs(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut crates: Vec<PathBuf> = std::fs::read_dir(raiz.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    crates.push(raiz.join("apps/desktop/src-tauri"));
    let mut fallos = Vec::new();
    let mut vistas = 0;
    for c in crates.iter().filter(|c| c.join("locales/es").is_dir()) {
        let mut claves = HashMap::new();
        let mut areas = BTreeSet::new();
        for e in std::fs::read_dir(c.join("locales/es")).unwrap() {
            let p = e.unwrap().path();
            let area = p.file_stem().unwrap().to_str().unwrap().to_string();
            flatten_str(&area, &std::fs::read_to_string(&p).unwrap(), &mut claves).unwrap();
            areas.insert(area);
        }
        let mut ficheros = Vec::new();
        rs(&c.join("src"), &mut ficheros);
        rs(&c.join("tests"), &mut ficheros);
        for f in ficheros {
            let src = std::fs::read_to_string(&f).unwrap();
            for (n, linea) in src.lines().enumerate() {
                if linea.trim_start().starts_with("//") {
                    continue;
                }
                let mut usadas: Vec<String> = linea
                    .split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|s| {
                        s.contains('.')
                            && !s.ends_with('.')
                            && s.chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                            && s.split('.').next().is_some_and(|a| areas.contains(a))
                            && ![".toml", ".json", ".rs"].iter().any(|x| s.ends_with(x))
                    })
                    .map(str::to_string)
                    .collect();
                for (i, _) in linea.match_indices("m!(\"") {
                    let resto = &linea[i + 4..];
                    if let Some(k) = resto.split('"').next() {
                        usadas.push(format!("msg.{k}"));
                    }
                }
                for k in usadas {
                    vistas += 1;
                    if !claves.contains_key(&k) {
                        fallos.push(format!("{}:{}: `{k}`", f.display(), n + 1));
                    }
                }
            }
        }
    }
    assert!(
        vistas > 500,
        "solo {vistas} claves vistas: ¿cambió la forma de usarlas?"
    );
    assert!(
        fallos.is_empty(),
        "claves que no existen:\n{}",
        fallos.join("\n")
    );
}
