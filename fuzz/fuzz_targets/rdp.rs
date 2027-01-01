#![no_main]
//! Código propio de RDP que recibe datos del servidor o de disco.
use friki_rdp::pointer::{Tracker, coalesce as coalesce_pointers};
use friki_rdp::rects::{Merge, Rect, coalesce, encode_batch};
use ironrdp::graphics::pointer::DecodedPointer;
use libfuzzer_sys::fuzz_target;

const SIDE: u16 = 256;

fuzz_target!(|data: &[u8]| {
    let rects: Vec<Rect> = data
        .chunks_exact(4)
        .filter_map(|c| {
            Rect {
                x: c[0].into(),
                y: c[1].into(),
                w: c[2].into(),
                h: c[3].into(),
            }
            .clip(SIDE, SIDE)
        })
        .collect();
    let image = vec![0u8; usize::from(SIDE) * usize::from(SIDE) * 4];
    for merge in [Merge::Light, Merge::Medium, Merge::Aggressive] {
        let out = coalesce(rects.clone(), merge);
        assert!(out.iter().all(|r| r.clip(SIDE, SIDE) == Some(*r)));
        let _ = encode_batch(&image, usize::from(SIDE) * 4, &out);
    }

    let mut tracker = Tracker::default();
    let pointers = data
        .chunks_exact(8)
        .map(|c| {
            let v = |i: usize| u16::from_le_bytes([c[i], c[i + 1]]);
            tracker.image(std::sync::Arc::new(DecodedPointer {
                width: v(0) % 400,
                height: v(2) % 400,
                hotspot_x: v(4),
                hotspot_y: v(6),
                bitmap_data: data[..data
                    .len()
                    .min(usize::from(v(0) % 400) * usize::from(v(2) % 400) * 4)]
                    .to_vec(),
            }))
        })
        .collect();
    let _ = coalesce_pointers(pointers);

    let s = String::from_utf8_lossy(data);
    let _ = friki_rdp::keymap::scancode(&s);
    let _ = friki_rdp::clip::outgoing_ok(&s);
    let dir = tempfile::tempdir().unwrap();
    let known = dir.path().join("known_rdp_hosts");
    std::fs::write(&known, data).unwrap();
    let _ = friki_rdp::trust::check(&known, "host", 3389, data);
});
