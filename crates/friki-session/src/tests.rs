use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use friki_core::config::{AuthMethod, Protocol, SessionConfig};
use friki_core::known_hosts::HostKey;
use friki_ssh::AuthPrompter;

use super::*;

/// Asker falso: responde en orden con lo programado y apunta lo que se le preguntó.
#[derive(Clone, Default)]
struct Fake {
    prompts: Arc<Mutex<Vec<Prompt>>>,
    replies: Arc<Mutex<VecDeque<Option<Reply>>>>,
}

impl Fake {
    fn with(replies: Vec<Option<Reply>>) -> Self {
        Self {
            replies: Arc::new(Mutex::new(replies.into())),
            ..Default::default()
        }
    }
    fn asked(&self) -> Vec<Prompt> {
        self.prompts.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl Asker for Fake {
    async fn ask(&self, p: Prompt) -> Option<Reply> {
        self.prompts.lock().unwrap().push(p);
        self.replies.lock().unwrap().pop_front().flatten()
    }
}

fn secret(s: &str) -> Option<Reply> {
    Some(Reply::Secret(Some(Zeroizing::new(s.into()))))
}

#[tokio::test]
async fn prompter_maps_password_and_passphrase() {
    let f = Fake::with(vec![secret("pw"), secret("pp")]);
    let p = Prompter::new(f.clone(), "destino");
    assert_eq!(
        p.password("u", "h").await.as_deref().map(String::as_str),
        Some("pw")
    );
    let pp = p.passphrase(Path::new("/k/id")).await;
    assert_eq!(pp.as_deref().map(String::as_str), Some("pp"));
    assert_eq!(
        f.asked(),
        vec![
            Prompt::Password {
                user: "u".into(),
                host: "h".into(),
                port: 0
            },
            Prompt::Passphrase {
                key_path: "/k/id".into()
            }
        ]
    );
}

#[tokio::test]
async fn prompter_no_answer_or_wrong_reply_is_none() {
    let p = Prompter::new(
        Fake::with(vec![None, Some(Reply::HostKey(HostKeyDecision::Reject))]),
        "d",
    );
    assert!(p.password("u", "h").await.is_none());
    assert!(p.password("u", "h").await.is_none());
    assert!(p.passphrase(Path::new("k")).await.is_none());
}

#[tokio::test]
async fn prompter_kbd_uses_asking_host() {
    let f = Fake::with(vec![Some(Reply::Multi(Some(vec![Zeroizing::new(
        "123".into(),
    )])))]);
    let p = Prompter::new(f.clone(), "destino");
    let r = p
        .keyboard_interactive_for("salto", "n", "i", &[("Code: ".into(), false)])
        .await;
    assert_eq!(r.map(|v| v.len()), Some(1));
    assert_eq!(
        f.asked(),
        vec![Prompt::KbdInteractive {
            host: "salto".into(),
            name: "n".into(),
            instructions: "i".into(),
            prompts: vec![KbdPrompt {
                text: "Code: ".into(),
                echo: false
            }]
        }]
    );
    // Sin salto indicado, el destino.
    let f = Fake::with(vec![]);
    let p = Prompter::new(f.clone(), "destino");
    assert!(p.keyboard_interactive("", "", &[]).await.is_none());
    assert!(matches!(&f.asked()[0], Prompt::KbdInteractive { host, .. } if host == "destino"));
}

fn key(b64: &str) -> HostKey {
    HostKey {
        algorithm: "ssh-ed25519".into(),
        base64: b64.into(),
    }
}

#[tokio::test]
async fn verifier_asks_saves_and_detects_change() {
    let d = tempfile::tempdir().unwrap();
    let kh = d.path().join("known_hosts");
    let f = Fake::with(vec![
        Some(Reply::HostKey(HostKeyDecision::AcceptAndSave)),
        None,
        Some(Reply::HostKey(HostKeyDecision::AcceptOnce)),
    ]);
    let v = verifier(f.clone(), kh.clone());
    let a = key("AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    // Desconocida: pregunta y guarda.
    assert_eq!(v.verify("h", 22, &a).await, HostKeyDecision::AcceptAndSave);
    assert!(matches!(&f.asked()[0], Prompt::HostKeyUnknown { host, port: 22, .. } if host == "h"));
    // Conocida: no pregunta.
    assert_eq!(v.verify("h", 22, &a).await, HostKeyDecision::AcceptOnce);
    assert_eq!(f.asked().len(), 1);
    // Cambiada y sin respuesta: rechaza, con la huella anterior en el prompt.
    let b = key("AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
    assert_eq!(v.verify("h", 22, &b).await, HostKeyDecision::Reject);
    let asked = f.asked();
    match &asked[1] {
        Prompt::HostKeyChanged {
            fingerprint,
            previous_fingerprint,
            ..
        } => assert_ne!(fingerprint, previous_fingerprint),
        p => panic!("{p:?}"),
    }
}

#[tokio::test]
async fn open_stream_local_shell_and_tn3270_gate() {
    let s = SessionConfig {
        protocol: Protocol::LocalShell,
        local_command: Some("echo hi".into()),
        ..Default::default()
    };
    let (o, mut r) = open_stream(Fake::default(), &s, PathBuf::new(), (80, 24))
        .await
        .unwrap();
    assert!(o.conn.is_none() && o.forwards.is_empty() && o.size == (80, 24));
    assert!(r.next_event().await.is_some());
}

// --- SSH real (scripts/test-sshd.sh): sin FRIKI_TEST_* se salta; con FRIKI_TEST_REQUIRED=1 falla.

fn ssh_env() -> Option<(SessionConfig, PathBuf, String)> {
    let v = |n: &str| std::env::var(n).ok().filter(|s| !s.is_empty());
    let e = (|| {
        Some((
            v("FRIKI_TEST_HOST")?,
            v("FRIKI_TEST_PORT")?.parse::<u16>().ok()?,
            v("FRIKI_TEST_USER")?,
            v("FRIKI_TEST_PASSWORD")?,
            PathBuf::from(v("FRIKI_TEST_KNOWN_HOSTS")?),
        ))
    })();
    let Some((host, port, user, pw, kh)) = e else {
        assert!(
            std::env::var("FRIKI_TEST_REQUIRED").as_deref() != Ok("1"),
            "FRIKI_TEST_REQUIRED=1 y falta alguna variable FRIKI_TEST_*"
        );
        eprintln!("SALTADA (no ejecutada): falta alguna variable FRIKI_TEST_*");
        return None;
    };
    let cfg = SessionConfig {
        host,
        port,
        user: Some(user),
        auth: vec![AuthMethod::Password],
        connect_timeout_secs: 10,
        ..Default::default()
    };
    Some((cfg, kh, pw))
}

#[tokio::test]
#[ignore = "necesita scripts/test-sshd.sh"]
async fn ssh_open_stream_with_fake_asker() {
    let Some((cfg, kh, pw)) = ssh_env() else {
        return;
    };
    // known_hosts propio y vacío: la clave se pregunta y se acepta.
    let d = tempfile::tempdir().unwrap();
    let kh = d.path().join(kh.file_name().unwrap());
    let f = Fake::with(vec![
        Some(Reply::HostKey(HostKeyDecision::AcceptAndSave)),
        secret(&pw),
    ]);
    let (o, mut r) = open_stream(f.clone(), &cfg, kh, (80, 24)).await.unwrap();
    let conn = o.conn.clone().expect("conexión SSH");
    // La misma conexión sirve para otros canales (SFTP, exec).
    assert_eq!(conn.exec("echo ok").await.unwrap().stdout, b"ok\n");
    assert!(r.next_event().await.is_some());
    let asked = f.asked();
    assert!(matches!(asked[0], Prompt::HostKeyUnknown { .. }));
    assert!(matches!(asked[1], Prompt::Password { .. }));
    disconnect(conn).await;
}

fn kbd(texts: &[(&str, bool)]) -> Vec<(String, bool)> {
    texts.iter().map(|(t, e)| ((*t).into(), *e)).collect()
}

fn values(v: Option<Vec<Zeroizing<String>>>) -> Option<Vec<String>> {
    v.map(|v| v.into_iter().map(|z| z.as_str().to_string()).collect())
}

#[test]
fn otp_matches_is_case_insensitive_and_empty_pattern_matches_nothing() {
    let p = kbd(&[("Password: ", false), ("Verification CODE: ", true)]);
    assert_eq!(otp_matches(&p, "code"), vec![false, true]);
    assert_eq!(otp_matches(&p, ""), vec![false, false]);
    assert_eq!(otp_matches(&p, "pin"), vec![false, false]);
}

#[test]
fn otp_all_prompts_matched_leaves_nothing_to_ask() {
    let p = kbd(&[("Verification code: ", true), ("Code again: ", false)]);
    let m = otp_matches(&p, "code");
    assert!(unmatched(&p, &m).is_empty());
    let out = merge_answers(&m, "123456", Vec::new());
    assert_eq!(values(out), Some(vec!["123456".into(), "123456".into()]));
}

#[tokio::test]
async fn otp_mixed_password_and_code_asks_only_password_and_keeps_order() {
    let p = kbd(&[("Password: ", false), ("Verification code: ", true)]);
    let m = otp_matches(&p, "code");
    let rest = unmatched(&p, &m);
    // Solo la contraseña llega al asker.
    assert_eq!(rest, kbd(&[("Password: ", false)]));
    let f = Fake::with(vec![Some(Reply::Multi(Some(vec![Zeroizing::new(
        "pw".into(),
    )])))]);
    let asked = Prompter::new(f.clone(), "h")
        .ask_kbd("h", "", "", &rest)
        .await;
    assert_eq!(asked.as_ref().map(|v| v[0].as_str()), Some("pw"));
    let out = merge_answers(&m, "654321", asked.unwrap());
    assert_eq!(values(out), Some(vec!["pw".into(), "654321".into()]));

    // Con el código delante, la respuesta de la contraseña sigue en su sitio.
    let p = kbd(&[("Verification code: ", true), ("Password: ", false)]);
    let m = otp_matches(&p, "code");
    let out = merge_answers(&m, "654321", vec![Zeroizing::new("pw".into())]);
    assert_eq!(values(out), Some(vec!["654321".into(), "pw".into()]));
}

#[test]
fn otp_merge_rejects_wrong_answer_count() {
    let m = vec![true, false];
    assert!(merge_answers(&m, "1", Vec::new()).is_none());
    let two = vec![Zeroizing::new("a".into()), Zeroizing::new("b".into())];
    assert!(merge_answers(&m, "1", two).is_none());
}

#[tokio::test]
async fn otp_used_once_then_asks_for_everything() {
    // Ronda 2 (el código ya se envió): el asker recibe todos los prompts, incluido el del código.
    let f = Fake::with(vec![Some(Reply::Multi(Some(vec![
        Zeroizing::new("pw".into()),
        Zeroizing::new("otra".into()),
    ])))]);
    let p = Prompter::new(f.clone(), "h").with_otp(Some(OtpLink {
        entry: "no-existe".into(),
        prompt: "code".into(),
    }));
    p.otp_used.store(true, Ordering::SeqCst);
    let r = p
        .keyboard_interactive_for(
            "h",
            "",
            "",
            &[
                ("Password: ".into(), false),
                ("Verification code: ".into(), true),
            ],
        )
        .await;
    assert_eq!(values(r), Some(vec!["pw".into(), "otra".into()]));
    assert_eq!(
        f.asked(),
        vec![Prompt::KbdInteractive {
            host: "h".into(),
            name: String::new(),
            instructions: String::new(),
            prompts: vec![
                KbdPrompt {
                    text: "Password: ".into(),
                    echo: false
                },
                KbdPrompt {
                    text: "Verification code: ".into(),
                    echo: true
                },
            ],
        }]
    );
}

#[test]
fn otp_only_for_the_session_destination() {
    let p = Prompter::new(Fake::with(vec![]), "destino").with_otp(Some(OtpLink {
        entry: "e".into(),
        prompt: "code".into(),
    }));
    assert!(p.otp_applies("destino"));
    // Un salto de ProxyJump que pide un código no recibe el del destino.
    assert!(!p.otp_applies("salto"));
    p.otp_used.store(true, Ordering::SeqCst);
    assert!(!p.otp_applies("destino"));
    assert!(!Prompter::new(Fake::with(vec![]), "destino").otp_applies("destino"));
}

#[tokio::test]
async fn kbd_que_solo_pide_la_contrasena_se_pregunta_como_contrasena() {
    let f = Fake::with(vec![secret("pw")]);
    let p = Prompter::new(f.clone(), "h");
    let r = p
        .keyboard_interactive_on("u", "h", 2222, "", "", &[("Password: ".into(), false)])
        .await;
    assert_eq!(values(r), Some(vec!["pw".into()]));
    assert_eq!(
        f.asked(),
        vec![Prompt::Password {
            user: "u".into(),
            host: "h".into(),
            port: 2222
        }]
    );
}

#[tokio::test]
async fn kbd_que_pide_otra_cosa_no_recibe_la_contrasena() {
    let raros: [&[(String, bool)]; 5] = [
        &[("One-time password: ".into(), false)],
        &[("New password: ".into(), false)],
        &[("Verification code: ".into(), false)],
        &[("Password: ".into(), true)],
        &[("Password: ".into(), false), ("Code: ".into(), false)],
    ];
    for prompts in raros {
        let f = Fake::with(vec![]);
        let p = Prompter::new(f.clone(), "h");
        p.keyboard_interactive_on("u", "h", 22, "", "", prompts)
            .await;
        assert!(
            matches!(f.asked()[0], Prompt::KbdInteractive { .. }),
            "{prompts:?}"
        );
    }
    // OTP vinculado con el texto «password»: sigue el camino del código.
    let f = Fake::with(vec![]);
    let d = tempfile::tempdir().unwrap();
    let mut p = Prompter::new(f.clone(), "h").with_otp(Some(OtpLink {
        entry: "no-existe".into(),
        prompt: "password".into(),
    }));
    p.otp_dir = d.path().into();
    p.keyboard_interactive_on("u", "h", 22, "", "", &[("Password: ".into(), false)])
        .await;
    assert!(matches!(f.asked()[0], Prompt::KbdInteractive { .. }));
    assert!(
        d.path().join("otp.toml.lock").exists(),
        "se usa esa carpeta"
    );
}
