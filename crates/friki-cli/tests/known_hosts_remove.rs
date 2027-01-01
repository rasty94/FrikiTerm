//! Sin terminal no se puede confirmar: `known-hosts remove` enseña la huella y no toca nada.

#[test]
fn sin_confirmacion_no_se_retira() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("known_hosts");
    let text = "[srv]:2222 ssh-ed25519 QQ==\n";
    std::fs::write(&file, text).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_friki"))
        .env("FRIKI_HOME", d.path())
        .args([
            "--lang",
            "en",
            "known-hosts",
            "remove",
            "srv",
            "--port",
            "2222",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("srv:2222 ssh-ed25519 SHA256:"), "{stdout}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}
