#![no_main]
//! Envío de ficheros: los bytes son las respuestas de un receptor hostil.
use friki_fuzz::{Fake, rt};
use friki_zmodem::{FileProtocol, send};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let Some((&sel, rest)) = data.split_first() else {
        return;
    };
    let protocol = match sel % 3 {
        0 => FileProtocol::Xmodem,
        1 => FileProtocol::Ymodem,
        _ => FileProtocol::Zmodem,
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("f");
    std::fs::write(&file, vec![0x18; usize::from(sel) * 16]).unwrap();
    let mut io = Fake(Cursor::new(rest.to_vec()));
    let r = rt().block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            send(&mut io, protocol, &[file], &mut |_| {}),
        )
        .await
    });
    r.expect("el envío no debe colgarse").ok();
});
