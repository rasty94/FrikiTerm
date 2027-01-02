//! Envío de ficheros por Xmodem/Ymodem en una terminal serie: mientras dura, el flujo se desvía
//! del emulador al protocolo.

use std::path::PathBuf;
use std::time::Duration;

use friki_core::transport::{StreamEvent, StreamReader, StreamWriter};
use tauri::ipc::Channel;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::dto::TermEvent;
use crate::state::TermCmd;

/// CAN repetido: el receptor deja de esperar bloques.
const CANCEL: [u8; 5] = [0x18; 5];

/// Envía y avisa por `events`. `Ok` = lo recibido tras el protocolo, que toca pintar; `Err` = la
/// sesión terminó a mitad.
pub async fn run(
    writer: &dyn StreamWriter,
    reader: &mut dyn StreamReader,
    rx: &mut mpsc::UnboundedReceiver<TermCmd>,
    events: &Channel<TermEvent>,
    size: &mut (u16, u16),
    ymodem: bool,
    files: Vec<PathBuf>,
) -> Result<Vec<u8>, TermEvent> {
    let (near, mut far) = tokio::io::duplex(64 * 1024);
    let (mut from_proto, mut to_proto) = tokio::io::split(near);
    let ev = events.clone();
    let task = tokio::spawn(async move {
        let mut last = (String::new(), u64::MAX);
        let mut progress = |p: friki_zmodem::Progress| {
            let percent = p.done * 100 / p.total.unwrap_or(p.done).max(1);
            if (&p.file, percent) != (&last.0, last.1) {
                last = (p.file.clone(), percent);
                let _ = ev.send(TermEvent::SendProgress {
                    file: p.file,
                    percent,
                });
            }
        };
        let mut rest = friki_zmodem::send_xy(&mut far, ymodem, &files, &mut progress).await?;
        // Lo que llegó tras la última confirmación es ya texto de la consola.
        let mut b = [0u8; 4096];
        while let Ok(Ok(n @ 1..)) = tokio::time::timeout(Duration::ZERO, far.read(&mut b)).await {
            rest.extend_from_slice(&b[..n]);
        }
        Ok::<_, std::io::Error>(rest)
    });
    let mut late = Vec::new();
    let mut block = [0u8; 4096];
    loop {
        tokio::select! {
            // 0 = el protocolo ha soltado su extremo: ya no queda nada suyo por escribir.
            n = from_proto.read(&mut block) => match n {
                Ok(n @ 1..) => {
                    if let Err(e) = writer.write(&block[..n]).await {
                        return Err(TermEvent::Lost { reason: Some(e.to_string()) });
                    }
                }
                _ => break,
            },
            ev = reader.next_event() => match ev {
                Some(StreamEvent::Data(d)) => {
                    if to_proto.write_all(&d).await.is_err() {
                        late.extend(d);
                    }
                }
                Some(StreamEvent::Exit(code)) => return Err(TermEvent::Exit { code: Some(code) }),
                Some(StreamEvent::Closed) | None => return Err(TermEvent::Closed),
                Some(StreamEvent::Lost(reason)) => {
                    return Err(TermEvent::Lost { reason: Some(reason) });
                }
            },
            cmd = rx.recv() => match cmd {
                Some(TermCmd::Resize(c, r)) => *size = (c, r),
                Some(TermCmd::CancelSend) => {
                    task.abort();
                    let _ = writer.write(&CANCEL).await;
                    let _ = events.send(TermEvent::SendDone { ok: false, error: None });
                    return Ok(late);
                }
                Some(TermCmd::Close) | None => {
                    let _ = writer.write(&CANCEL).await;
                    return Err(TermEvent::Closed);
                }
                // Teclear a mitad de un bloque lo estropearía.
                Some(_) => {}
            },
        }
    }
    let error = match task.await {
        Ok(Ok(mut rest)) => {
            rest.append(&mut late);
            let _ = events.send(TermEvent::SendDone {
                ok: true,
                error: None,
            });
            return Ok(rest);
        }
        Ok(Err(e)) => e,
        Err(e) => std::io::Error::other(e),
    };
    // Si ha cancelado el otro lado ya no está esperando bloques.
    if error.kind() != std::io::ErrorKind::ConnectionAborted {
        let _ = writer.write(&CANCEL).await;
    }
    let _ = events.send(TermEvent::SendDone {
        ok: false,
        error: Some(error.to_string()),
    });
    Ok(late)
}

#[cfg(test)]
mod tests {
    use super::*;
    use friki_zmodem::FileProtocol;
    use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

    struct Out(tokio::sync::Mutex<WriteHalf<DuplexStream>>);
    #[async_trait::async_trait]
    impl StreamWriter for Out {
        async fn write(&self, d: &[u8]) -> std::io::Result<()> {
            self.0.lock().await.write_all(d).await
        }
        async fn resize(&self, _: u16, _: u16) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct In(ReadHalf<DuplexStream>);
    #[async_trait::async_trait]
    impl StreamReader for In {
        async fn next_event(&mut self) -> Option<StreamEvent> {
            let mut b = [0u8; 4096];
            match self.0.read(&mut b).await {
                Ok(n @ 1..) => Some(StreamEvent::Data(b[..n].to_vec())),
                _ => None,
            }
        }
    }

    /// Extremo de la app y extremo del equipo.
    fn cable() -> (Out, In, DuplexStream) {
        let (app, device) = tokio::io::duplex(64 * 1024);
        let (r, w) = tokio::io::split(app);
        (Out(tokio::sync::Mutex::new(w)), In(r), device)
    }

    fn events() -> (Channel<TermEvent>, std::sync::mpsc::Receiver<String>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ch = Channel::new(move |b| {
            if let tauri::ipc::InvokeResponseBody::Json(j) = b {
                let _ = tx.send(j);
            }
            Ok(())
        });
        (ch, rx)
    }

    #[tokio::test]
    async fn envia_por_los_dos_protocolos_y_devuelve_el_texto_de_la_consola() {
        for (ymodem, proto) in [(true, FileProtocol::Ymodem), (false, FileProtocol::Xmodem)] {
            let d = tempfile::tempdir().unwrap();
            let src = d.path().join("firmware.bin");
            let data: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
            std::fs::write(&src, &data).unwrap();
            let (w, mut r, mut device) = cable();
            let (_tx, mut rx) = mpsc::unbounded_channel();
            let (ev, got) = events();
            let mut size = (80, 24);
            let dst = d.path().join("dst");
            let peer = tokio::spawn(async move {
                let f = friki_zmodem::receive(&mut device, proto, &dst, &mut |_| {})
                    .await
                    .unwrap();
                device
                    .write_all(b"Total Size = 50000\r\n=> ")
                    .await
                    .unwrap();
                (f, device)
            });
            let run = run(&w, &mut r, &mut rx, &ev, &mut size, ymodem, vec![src]);
            let mut text = tokio::time::timeout(Duration::from_secs(20), run)
                .await
                .expect("no termina")
                .unwrap();
            let (files, device) = peer.await.unwrap();
            drop(device);
            // El texto puede llegar con la última confirmación o ya de vuelta en el terminal.
            while let Some(StreamEvent::Data(d)) = r.next_event().await {
                text.extend(d);
            }
            assert!(text.ends_with(b"Total Size = 50000\r\n=> "), "{text:?}");
            assert_eq!(std::fs::read(&files[0]).unwrap(), data);
            let got: Vec<String> = got.try_iter().collect();
            assert!(
                got.iter().any(|e| e.contains(r#""percent":100"#)),
                "{got:?}"
            );
            assert!(got.len() <= 102, "un aviso por punto: {}", got.len());
            assert!(got.last().unwrap().contains(r#""ok":true"#), "{got:?}");
        }
    }

    #[tokio::test]
    async fn cancelar_avisa_al_equipo_y_deja_la_sesion_viva() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("f");
        std::fs::write(&src, "x").unwrap();
        let (w, mut r, mut device) = cable();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (ev, got) = events();
        let mut size = (80, 24);
        // Lo tecleado no llega al equipo.
        tx.send(TermCmd::Write(b"ls".to_vec())).ok().unwrap();
        tx.send(TermCmd::CancelSend).ok().unwrap();
        let res = run(&w, &mut r, &mut rx, &ev, &mut size, true, vec![src]).await;
        assert!(res.is_ok());
        let mut b = [0u8; 16];
        let n = device.read(&mut b).await.unwrap();
        assert_eq!(b[..n], CANCEL);
        assert!(got.recv().unwrap().contains(r#""ok":false,"error":null"#));
    }

    #[tokio::test]
    async fn un_fallo_se_cuenta_y_no_cierra_la_sesion() {
        let (w, mut r, mut device) = cable();
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let (ev, got) = events();
        let mut size = (80, 24);
        device.write_all(b"C").await.unwrap();
        let files = vec!["/no/existe".into()];
        let res = run(&w, &mut r, &mut rx, &ev, &mut size, true, files).await;
        assert!(res.is_ok());
        let e = got.recv().unwrap();
        assert!(e.contains(r#""ok":false"#) && !e.contains("null"), "{e}");
    }
}
