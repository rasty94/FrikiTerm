#![no_main]
use friki_core::import::{Source, import};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&sel, rest)) = data.split_first() else {
        return;
    };
    let (source, name) = match sel % 5 {
        0 => (Source::Putty, "s.reg"),
        1 => (Source::SecureCrt, "s.ini"),
        2 => (Source::Rdp, "s.rdp"),
        3 => (Source::MRemoteNg, "confCons.xml"),
        _ => (Source::Remmina, "s.remmina"),
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    std::fs::write(&file, rest).unwrap();
    // Todos admiten un fichero; con el bit alto se les da la carpeta.
    let _ = import(source, if sel & 0x80 == 0 { &file } else { dir.path() });
});
