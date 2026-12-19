//! Idioma de la CLI: elección al arrancar y traducción de la ayuda de clap en tiempo de ejecución.
//! Cadenas en `locales/{es,en}/{cli,msg}.json`. Ver `docs/I18N.md`.

use clap::{Command, CommandFactory, FromArgMatches};
use friki_core::config::load_app_config;
use friki_i18n::{Catalog, catalog};

use crate::cli::Cli;

pub static CATALOG: Catalog = catalog!("cli", "msg");

/// Valor de `--lang` en los argumentos (sin pasar por clap: hace falta antes de construir la ayuda).
fn lang_flag(args: &[String]) -> Option<String> {
    let mut it = args.iter().skip(1).take_while(|a| *a != "--");
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--lang=") {
            return Some(v.to_string());
        }
        if a == "--lang" {
            return it.next().cloned();
        }
    }
    None
}

/// `--lang` > `language` de `config.toml` (si no es `auto`) > `FRIKI_LANG` > sistema > inglés.
pub fn init_lang(args: &[String]) -> friki_i18n::Lang {
    let cfg = load_app_config(&friki_core::paths::app_config_file())
        .map(|c| c.language)
        .ok();
    friki_i18n::init(lang_flag(args).or(cfg).as_deref())
}

/// Sustituye `about`, `long_about` y la ayuda de cada argumento por su traducción cuando existe la
/// clave `cli.<subcomando>[.<subcomando>].about|long_about|args.<id>`; si no, queda el doc comment.
pub fn localize(cmd: Command) -> Command {
    walk(cmd, "cli")
}

fn walk(mut cmd: Command, prefix: &str) -> Command {
    let text = |k: String| CATALOG.lookup(&k).map(str::to_string);
    if let Some(t) = text(format!("{prefix}.about")) {
        cmd = cmd.about(t);
    }
    if let Some(t) = text(format!("{prefix}.long_about")) {
        cmd = cmd.long_about(t);
    }
    let ids: Vec<String> = cmd
        .get_arguments()
        .map(|a| a.get_id().to_string())
        .collect();
    for id in ids {
        if let Some(t) = text(format!("{prefix}.args.{id}")) {
            cmd = cmd.mut_arg(id, |a| a.help(t));
        }
    }
    let subs: Vec<String> = cmd
        .get_subcommands()
        .map(|s| s.get_name().to_string())
        .collect();
    for name in subs {
        let p = format!("{prefix}.{name}");
        cmd = cmd.mut_subcommand(&name, |s| walk(s, &p));
    }
    cmd
}

/// Como `Cli::try_parse`, con la ayuda en el idioma activo.
pub fn try_parse() -> Result<Cli, clap::Error> {
    let m = localize(Cli::command()).try_get_matches()?;
    Cli::from_arg_matches(&m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use friki_i18n::{Lang, set_lang};

    #[test]
    fn lang_flag_con_espacio_igual_y_tras_doble_guion() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            lang_flag(&a(&["friki", "--lang", "en", "ls"])),
            Some("en".into())
        );
        assert_eq!(
            lang_flag(&a(&["friki", "ls", "--lang=es"])),
            Some("es".into())
        );
        assert_eq!(lang_flag(&a(&["friki", "--", "--lang", "en"])), None);
    }

    #[test]
    fn la_ayuda_sale_en_el_idioma_activo() {
        // Un solo test toca el idioma global de este binario de pruebas.
        set_lang(Lang::En);
        let en = localize(Cli::command()).render_long_help().to_string();
        assert!(en.contains("SSH terminal client"), "{en}");
        assert!(en.contains("Run a remote command"), "{en}");
        set_lang(Lang::Es);
        let es = localize(Cli::command()).render_long_help().to_string();
        assert!(es.contains("Cliente SSH de terminal"), "{es}");
        let keygen = localize(Cli::command())
            .find_subcommand("keygen")
            .unwrap()
            .clone()
            .render_long_help()
            .to_string();
        assert!(
            keygen.contains("Comentario de la clave pública"),
            "{keygen}"
        );
    }
}
