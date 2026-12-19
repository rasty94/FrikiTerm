//! Recorre el árbol de clap y exige que toda ayuda tenga clave en `cli.json` en español e inglés,
//! y que la inglesa no sea el texto español. Un solo test: toca el idioma global del proceso.
use clap::{Command, CommandFactory};
use friki_cli::cli::Cli;
use friki_cli::i18n::CATALOG;
use friki_i18n::{Lang, set_lang};

/// (clave, texto de respaldo de clap) de cada about, long_about y argumento con ayuda.
fn recoger(c: &Command, prefix: &str, out: &mut Vec<(String, String)>) {
    if let Some(a) = c.get_about() {
        out.push((format!("{prefix}.about"), a.to_string()));
    }
    if let Some(a) = c.get_long_about() {
        out.push((format!("{prefix}.long_about"), a.to_string()));
    }
    for a in c.get_arguments() {
        let id = a.get_id().as_str();
        if id == "help" || id == "version" {
            continue;
        }
        if let Some(h) = a.get_long_help().or(a.get_help()) {
            out.push((format!("{prefix}.args.{id}"), h.to_string()));
        }
    }
    for s in c.get_subcommands().filter(|s| s.get_name() != "help") {
        recoger(s, &format!("{prefix}.{}", s.get_name()), out);
    }
}

#[test]
fn toda_la_ayuda_esta_traducida_en_es_y_en() {
    let mut items = Vec::new();
    recoger(&Cli::command(), "cli", &mut items);
    assert!(
        items.len() > 100,
        "el recorrido encontró {} textos",
        items.len()
    );
    let [es_keys, en_keys] = CATALOG.keys();
    for (k, _) in &items {
        assert!(es_keys.contains(&k.as_str()), "falta {k} en es/cli.json");
        assert!(en_keys.contains(&k.as_str()), "falta {k} en en/cli.json");
    }
    // Un texto sin letras latinas propias (p. ej. `[user@]host[:port]`) puede coincidir en ambos idiomas.
    let igual_ok = ["`[user@]host[:port]`"];
    for (k, clap_txt) in &items {
        set_lang(Lang::Es);
        let es = CATALOG.lookup(k).unwrap().to_string();
        assert_eq!(&es, clap_txt, "{k}: es/cli.json difiere del doc comment");
        set_lang(Lang::En);
        let en = CATALOG.lookup(k).unwrap();
        assert!(
            en != es || igual_ok.contains(&en),
            "{k} sin traducir al inglés: {en}"
        );
    }
    set_lang(Lang::Es);
}
