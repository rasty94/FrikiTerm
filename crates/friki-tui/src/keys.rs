//! Atajos configurables: prefijo + tecla -> acción, con la semántica de `AppConfig`.
//! Lógica pura de entrada, sin E/S.

use crossterm::event::{KeyEvent, KeyEventKind};
use friki_core::config::AppConfig;
use friki_term::{Key, Modifiers, parse_chord};

use crate::i18n::{CATALOG, t};
use crate::input::{pressed, translate_key};

type Chord = (Key, Modifiers);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewTab,
    ClosePane,
    NextTab,
    PrevTab,
    SplitHorizontal,
    SplitVertical,
    FocusNext,
    FocusPrev,
    ScrollUp,
    ScrollDown,
    Sessions,
    RenameTab,
    Search,
    CopyMode,
    ZmodemSend,
    KermitSend,
    KermitRecv,
    RunScript,
    Language,
    Help,
    Quit,
}

/// (nombre en `AppConfig.bindings`, acción); la descripción está en `keys.actions.<nombre>`.
const ACTIONS: [(&str, Action); 21] = [
    ("new-tab", Action::NewTab),
    ("close-pane", Action::ClosePane),
    ("next-tab", Action::NextTab),
    ("prev-tab", Action::PrevTab),
    ("split-horizontal", Action::SplitHorizontal),
    ("split-vertical", Action::SplitVertical),
    ("focus-next", Action::FocusNext),
    ("focus-prev", Action::FocusPrev),
    ("scroll-up", Action::ScrollUp),
    ("scroll-down", Action::ScrollDown),
    ("sessions", Action::Sessions),
    ("rename-tab", Action::RenameTab),
    ("search", Action::Search),
    ("copy-mode", Action::CopyMode),
    ("zmodem-send", Action::ZmodemSend),
    ("kermit-send", Action::KermitSend),
    ("kermit-recv", Action::KermitRecv),
    ("run-script", Action::RunScript),
    ("language", Action::Language),
    ("help", Action::Help),
    ("quit", Action::Quit),
];

fn name_of(a: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(_, x)| *x == a)
        .map_or("?", |(n, _)| *n)
}

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Default::default()
    }
}

/// Forma canónica para comparar: letras en minúscula con `shift` si eran mayúsculas;
/// símbolos sin `shift` (los terminales no lo marcan igual para `"` o `%`); `Ctrl+5`
/// (byte 0x1d en terminales clásicos) es `Ctrl+]`.
fn canon((key, m): Chord) -> Chord {
    match key {
        Key::Char(c) if c.is_alphabetic() => (
            Key::Char(c.to_lowercase().next().unwrap_or(c)),
            Modifiers {
                shift: m.shift || c.is_uppercase(),
                ..m
            },
        ),
        Key::Char('5') if m.ctrl => (Key::Char(']'), m),
        Key::Char(_) => (key, Modifiers { shift: false, ..m }),
        Key::BackTab => (key, Modifiers { shift: true, ..m }),
        _ => (key, m),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOut {
    /// Tecla normal: enviar al remoto del panel con foco.
    Forward(Key, Modifiers),
    /// Se pulsó el prefijo: esperar la siguiente tecla.
    Armed,
    /// Prefijo dos veces: enviar el prefijo al remoto.
    Literal(Key, Modifiers),
    Do(Action),
    /// Tecla desconocida tras el prefijo: se descarta.
    Cancel,
    /// Soltar/repetir el prefijo o teclas sin equivalente: nada.
    Ignore,
}

pub struct Keymap {
    /// Tal como está en la configuración (es lo que se envía con prefijo doble).
    prefix_raw: Chord,
    prefix: Chord,
    prefix_text: String,
    binds: Vec<(Chord, Action, String)>,
    armed: bool,
    warnings: Vec<String>,
}

impl Keymap {
    /// Un prefijo no válido cae al de `AppConfig::default()`; un atajo no válido, repetido
    /// (tras interpretarlo con `friki_term::parse_chord` y normalizarlo) o igual al prefijo
    /// se ignora. Todo ello queda en `warnings()`.
    pub fn new(cfg: &AppConfig) -> Self {
        let default = AppConfig::default();
        let mut warnings = Vec::new();
        let (raw, prefix_text) = match parse_chord(&cfg.prefix) {
            Some(c) => (c, cfg.prefix.clone()),
            None => {
                warnings.push(t!(
                    CATALOG,
                    "keys.invalid_prefix",
                    prefix = cfg.prefix,
                    default = default.prefix
                ));
                (
                    parse_chord(&default.prefix).unwrap_or((Key::Char(']'), ctrl())),
                    default.prefix.clone(),
                )
            }
        };
        let prefix = canon(raw);
        let mut binds: Vec<(Chord, Action, String)> = Vec::new();
        for (name, action) in ACTIONS {
            let Some(text) = cfg.bindings.get(name) else {
                continue;
            };
            let Some(chord) = parse_chord(text).map(canon) else {
                warnings.push(t!(
                    CATALOG,
                    "keys.invalid_binding",
                    name = name,
                    text = text
                ));
                continue;
            };
            if chord == prefix {
                warnings.push(t!(
                    CATALOG,
                    "keys.binding_is_prefix",
                    name = name,
                    text = text
                ));
            } else if let Some((_, other, _)) = binds.iter().find(|(b, ..)| *b == chord) {
                warnings.push(t!(
                    CATALOG,
                    "keys.binding_duplicate",
                    name = name,
                    text = text,
                    other = name_of(*other)
                ));
            } else {
                binds.push((chord, action, text.clone()));
            }
        }
        Self {
            prefix_raw: raw,
            prefix,
            prefix_text,
            binds,
            armed: false,
            warnings,
        }
    }

    /// Problemas de la configuración de atajos (ignorados, no fatales).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }

    /// Procesa una tecla por la máquina de estados del prefijo.
    pub fn feed(&mut self, ev: &KeyEvent) -> KeyOut {
        if !pressed(ev) {
            return KeyOut::Ignore;
        }
        let Some(raw) = translate_key(ev) else {
            return if std::mem::take(&mut self.armed) {
                KeyOut::Cancel
            } else {
                KeyOut::Ignore
            };
        };
        let c = canon(raw);
        let is_prefix = c == self.prefix;
        if ev.kind == KeyEventKind::Repeat && is_prefix {
            return KeyOut::Ignore; // repetir el prefijo no cambia el estado
        }
        if !self.armed {
            if is_prefix {
                self.armed = true;
                return KeyOut::Armed;
            }
            return KeyOut::Forward(raw.0, raw.1);
        }
        self.armed = false;
        if is_prefix {
            return KeyOut::Literal(self.prefix_raw.0, self.prefix_raw.1);
        }
        self.binds
            .iter()
            .find(|(b, ..)| *b == c)
            .map_or(KeyOut::Cancel, |(_, a, _)| KeyOut::Do(*a))
    }

    /// Texto del atajo de una acción (vacío si no está asignada).
    pub fn key_for(&self, action: Action) -> &str {
        self.binds
            .iter()
            .find(|(_, a, _)| *a == action)
            .map_or("", |(_, _, t)| t.as_str())
    }

    /// Resumen para la barra de estado.
    pub fn hint(&self) -> String {
        t!(
            CATALOG,
            "keys.hint",
            p = self.prefix_text,
            q = self.key_for(Action::Quit),
            h = self.key_for(Action::Help)
        )
    }

    pub fn help_lines(&self) -> Vec<String> {
        let p = &self.prefix_text;
        let mut v = vec![t!(CATALOG, "keys.help_title", p = p)];
        for (name, action) in ACTIONS {
            let k = self.key_for(action);
            if !k.is_empty() {
                let desc = t!(CATALOG, &format!("keys.actions.{name}"));
                v.push(format!("  {p} {k:<10} {desc}"));
            }
        }
        v.push(t!(CATALOG, "keys.help_send_prefix", p = p));
        v.push(t!(CATALOG, "keys.help_close"));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers};

    fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }
    fn plain(c: char) -> KeyEvent {
        k(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn pre() -> KeyEvent {
        k(KeyCode::Char(']'), KeyModifiers::CONTROL)
    }

    #[test]
    fn default_bindings_parse_with_friki_term() {
        let cfg = AppConfig::default();
        assert!(parse_chord(&cfg.prefix).is_some());
        for (action, key) in &cfg.bindings {
            assert!(parse_chord(key).is_some(), "{action}: {key}");
        }
        assert!(Keymap::new(&cfg).warnings().is_empty());
    }

    #[test]
    fn invalid_and_repeated_chords_warn_and_are_ignored() {
        let mut cfg = AppConfig::default();
        cfg.bindings.insert("help".into(), "ctrl+".into()); // no válida
        cfg.bindings.insert("focus-next".into(), "shift+o".into());
        cfg.bindings.insert("focus-prev".into(), "O".into()); // mismo que `shift+o`
        cfg.bindings.insert("quit".into(), "ctrl+5".into()); // = prefijo (ctrl+])
        let mut km = Keymap::new(&cfg);
        let w = km.warnings().join("\n");
        assert!(w.contains("`help`") && w.contains("no válido"), "{w}");
        assert!(w.contains("`focus-prev`") && w.contains("repite"), "{w}");
        assert!(w.contains("`quit`") && w.contains("prefijo"), "{w}");
        assert_eq!(km.key_for(Action::Help), "");
        assert_eq!(km.key_for(Action::Quit), "");
        assert_eq!(km.key_for(Action::FocusNext), "shift+o"); // gana el primero (orden de ACTIONS)
        km.feed(&pre());
        assert_eq!(km.feed(&plain('O')), KeyOut::Do(Action::FocusNext));
    }

    fn map() -> Keymap {
        Keymap::new(&AppConfig::default())
    }

    #[test]
    fn routes_default_bindings() {
        let mut km = map();
        assert_eq!(
            km.feed(&plain('a')),
            KeyOut::Forward(Key::Char('a'), Modifiers::default())
        );
        for (ev, act) in [
            (plain('c'), Action::NewTab),
            (plain('x'), Action::ClosePane),
            (plain('n'), Action::NextTab),
            (plain('p'), Action::PrevTab),
            (
                k(KeyCode::Char('"'), KeyModifiers::SHIFT),
                Action::SplitHorizontal,
            ),
            (plain('%'), Action::SplitVertical),
            (plain('o'), Action::FocusNext),
            (
                k(KeyCode::Char('O'), KeyModifiers::SHIFT),
                Action::FocusPrev,
            ),
            (plain('O'), Action::FocusPrev),
            (k(KeyCode::PageUp, KeyModifiers::NONE), Action::ScrollUp),
            (k(KeyCode::PageDown, KeyModifiers::NONE), Action::ScrollDown),
            (plain('s'), Action::Sessions),
            (plain(','), Action::RenameTab),
            (plain('/'), Action::Search),
            (plain('['), Action::CopyMode),
            (plain('?'), Action::Help),
            (plain('q'), Action::Quit),
        ] {
            assert_eq!(km.feed(&pre()), KeyOut::Armed);
            assert!(km.is_armed());
            assert_eq!(km.feed(&ev), KeyOut::Do(act), "{ev:?}");
            assert!(!km.is_armed());
        }
    }

    #[test]
    fn prefix_literal_cancel_and_repeat() {
        let mut km = map();
        // Ctrl+5 (0x1d) es el mismo prefijo en terminales clásicos.
        let c5 = k(KeyCode::Char('5'), KeyModifiers::CONTROL);
        assert_eq!(km.feed(&c5), KeyOut::Armed);
        let mut rep = pre();
        rep.kind = KeyEventKind::Repeat;
        assert_eq!(km.feed(&rep), KeyOut::Ignore);
        assert!(km.is_armed());
        let mut rel = plain('q');
        rel.kind = KeyEventKind::Release;
        assert_eq!(km.feed(&rel), KeyOut::Ignore);
        assert!(km.is_armed());
        assert_eq!(km.feed(&pre()), KeyOut::Literal(Key::Char(']'), ctrl()));
        assert!(!km.is_armed());
        km.feed(&pre());
        assert_eq!(km.feed(&plain('k')), KeyOut::Cancel);
        assert_eq!(
            km.feed(&plain('q')),
            KeyOut::Forward(Key::Char('q'), Modifiers::default())
        );
    }

    #[test]
    fn custom_prefix_and_invalid_fallback() {
        let mut cfg = AppConfig {
            prefix: "ctrl+b".into(),
            ..Default::default()
        };
        cfg.bindings.insert("quit".into(), "Q".into());
        cfg.bindings.insert("help".into(), "no-valida".into());
        let mut km = Keymap::new(&cfg);
        assert_eq!(km.warnings().len(), 1);
        assert_eq!(km.feed(&pre()), KeyOut::Forward(Key::Char(']'), ctrl()));
        assert_eq!(
            km.feed(&k(KeyCode::Char('b'), KeyModifiers::CONTROL)),
            KeyOut::Armed
        );
        assert_eq!(km.feed(&plain('Q')), KeyOut::Do(Action::Quit));
        assert_eq!(km.key_for(Action::Help), "");
        cfg.prefix = "???".into();
        let km = Keymap::new(&cfg);
        assert!(km.hint().starts_with(" ctrl+] "));
        assert!(km.warnings().iter().any(|w| w.contains("prefijo")));
    }

    #[test]
    fn help_lists_every_bound_action() {
        let h = map().help_lines().join("\n");
        assert!(h.contains("ctrl+] q") && h.contains("ctrl+] %") && h.contains("ctrl+] ?"));
    }
}
