//! Un comando registrado sin permiso compila y falla solo en la app empaquetada: las tres listas deben coincidir.

use std::collections::BTreeSet;

/// Texto entre `open` y el primer `close` posterior.
fn between<'a>(src: &'a str, open: &str, close: &str) -> &'a str {
    let rest = src.split_once(open).expect(open).1;
    rest.split_once(close).expect(close).0
}

#[test]
fn comandos_registrados_declarados_y_permitidos_coinciden() {
    let registered: BTreeSet<String> =
        between(include_str!("../src/lib.rs"), "generate_handler![", "]")
            .split(',')
            .filter_map(|p| p.trim().rsplit("::").next())
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect();
    let declared: BTreeSet<String> =
        between(include_str!("../build.rs"), "COMMANDS: &[&str] = &[", "];")
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect();
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let allowed: BTreeSet<String> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p.as_str()?.strip_prefix("allow-"))
        .map(|p| p.replace('-', "_"))
        .collect();

    assert!(registered.len() > 50, "lista mal leída: {registered:?}");
    assert_eq!(registered, declared, "lib.rs frente a build.rs");
    assert_eq!(
        registered, allowed,
        "lib.rs frente a capabilities/main.json"
    );
}
