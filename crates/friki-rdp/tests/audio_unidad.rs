//! Canales `rdpsnd` y `rdpdr` contra `ironrdp-server`. No suena nada: el servidor no envía audio.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use friki_core::config::RdpQuality;
use friki_rdp::trust::CertTrust;
use friki_rdp::{CertAsker, CertDecision, Drive, Input, Params};
use ironrdp::core::impl_as_any;
use ironrdp::pdu::PduResult;
use ironrdp::rdpdr::pdu::efs::*;
use ironrdp_server::*;
use zeroize::Zeroizing;

/// Lo que ve el servidor.
#[derive(Debug, Default)]
struct Seen {
    /// Formatos de audio comunes con el cliente.
    audio_formats: usize,
    devices: usize,
    /// Estado de cada apertura y escritura, por orden.
    statuses: Vec<NtStatus>,
    read: Vec<u8>,
    done: bool,
}

type Shared = Arc<Mutex<Seen>>;
type Sender = tokio::sync::mpsc::UnboundedSender<ServerEvent>;

struct Screen;

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Screen {
    async fn next_update(&mut self) -> ServerResult<Option<DisplayUpdate>> {
        std::future::pending().await
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Screen {
    async fn size(&mut self) -> DesktopSize {
        DesktopSize {
            width: 800,
            height: 600,
        }
    }
    async fn updates(
        &mut self,
        _: DisplayContext,
    ) -> ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        Ok(Box::new(Screen))
    }
}

#[derive(Debug)]
struct Sound(Shared, Vec<ironrdp::rdpsnd::pdu::AudioFormat>);

impl RdpsndServerHandler for Sound {
    fn get_formats(&self) -> &[ironrdp::rdpsnd::pdu::AudioFormat] {
        &self.1
    }
    fn choose_format<'a>(
        &mut self,
        common: &'a [ironrdp::rdpsnd::server::NegotiatedFormat],
    ) -> Option<&'a ironrdp::rdpsnd::server::NegotiatedFormat> {
        self.0.lock().unwrap().audio_formats = common.len();
        None
    }
    fn start(
        &mut self,
        _: &ironrdp::rdpsnd::server::NegotiatedFormat,
    ) -> Result<(), Box<dyn ironrdp::rdpsnd::server::RdpsndError>> {
        Ok(())
    }
    fn stop(&mut self) {}
}

struct SoundFactory(Shared);

impl ServerEventSender for SoundFactory {
    fn set_sender(&mut self, _: Sender) {}
}

impl SoundServerFactory for SoundFactory {
    fn build_backend(&self) -> Box<dyn RdpsndServerHandler> {
        let pcm = ironrdp::rdpsnd::pdu::AudioFormat {
            format: ironrdp::rdpsnd::pdu::WaveFormat::PCM,
            n_channels: 2,
            n_samples_per_sec: 44100,
            n_avg_bytes_per_sec: 176_400,
            n_block_align: 4,
            bits_per_sample: 16,
            data: None,
        };
        Box::new(Sound(self.0.clone(), vec![pcm]))
    }
}

/// Abre `..\secret`, abre y lee `a.txt`, e intenta escribir en él.
#[derive(Debug)]
struct Files {
    seen: Shared,
    events: Sender,
    file_id: u32,
}

impl_as_any!(Files);

impl Files {
    fn send(&self, m: RdpdrServerMessage) {
        self.events.send(ServerEvent::Rdpdr(m)).unwrap();
    }
    fn open(&self, path: &str) {
        self.send(RdpdrServerMessage::Create {
            device_id: 1,
            path: path.into(),
            desired_access: DesiredAccess::GENERIC_READ,
            create_disposition: CreateDisposition::FILE_OPEN,
            create_options: CreateOptions::empty(),
        });
    }
}

impl RdpdrServerBackend for Files {
    fn on_device_announce(&mut self, devices: &[DeviceAnnounceHeader]) -> Vec<(u32, bool)> {
        // Antes de la lista con la unidad puede llegar un anuncio vacío.
        if devices.is_empty() {
            return Vec::new();
        }
        self.seen.lock().unwrap().devices = devices.len();
        self.open("\\..\\secret");
        vec![(1, true)]
    }
    fn on_device_remove(&mut self, _: &[u32]) {}
    fn on_client_name(&mut self, _: &str) {}
    fn on_create_complete(&mut self, r: &DeviceCreateResponse) -> PduResult<()> {
        let status = r.device_io_reply.io_status;
        let first = {
            let mut seen = self.seen.lock().unwrap();
            seen.statuses.push(status);
            seen.statuses.len() == 1
        };
        if first {
            self.open("\\a.txt");
        } else {
            self.file_id = r.file_id;
            self.send(RdpdrServerMessage::Read {
                device_id: 1,
                file_id: r.file_id,
                length: 64,
                offset: 0,
            });
        }
        Ok(())
    }
    fn on_read_complete(&mut self, r: &DeviceReadResponse) -> PduResult<()> {
        self.seen.lock().unwrap().read = r.read_data.clone();
        self.send(RdpdrServerMessage::Write {
            device_id: 1,
            file_id: self.file_id,
            data: b"pisado".to_vec(),
            offset: 0,
        });
        Ok(())
    }
    fn on_write_complete(&mut self, r: &DeviceWriteResponse) -> PduResult<()> {
        let mut seen = self.seen.lock().unwrap();
        seen.statuses.push(r.device_io_reply.io_status);
        seen.done = true;
        Ok(())
    }
    fn on_close_complete(&mut self, _: &DeviceCloseResponse) -> PduResult<()> {
        Ok(())
    }
    fn on_flush_buffers_complete(&mut self, _: &DeviceFlushBuffersResponse) -> PduResult<()> {
        Ok(())
    }
    fn on_device_control_complete(&mut self, _: &DeviceControlResponse) -> PduResult<()> {
        Ok(())
    }
    fn on_query_information_complete(
        &mut self,
        _: &ClientDriveQueryInformationResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_set_information_complete(
        &mut self,
        _: &ClientDriveSetInformationResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_query_directory_complete(
        &mut self,
        _: &ClientDriveQueryDirectoryResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_notify_change_directory_complete(
        &mut self,
        _: &ClientDriveNotifyChangeDirectoryResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_query_volume_information_complete(
        &mut self,
        _: &ClientDriveQueryVolumeInformationResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_lock_control_complete(&mut self, _: &ClientDriveLockControlResponse) -> PduResult<()> {
        Ok(())
    }
    fn on_query_security_complete(
        &mut self,
        _: &ClientDriveQuerySecurityResponse,
    ) -> PduResult<()> {
        Ok(())
    }
    fn on_set_security_complete(&mut self, _: &ClientDriveSetSecurityResponse) -> PduResult<()> {
        Ok(())
    }
}

struct FilesFactory(Shared, Option<Sender>);

impl ServerEventSender for FilesFactory {
    fn set_sender(&mut self, sender: Sender) {
        self.1 = Some(sender);
    }
}

impl RdpdrServerFactory for FilesFactory {
    fn build_backend(&self) -> Box<dyn RdpdrServerBackend> {
        Box::new(Files {
            seen: self.0.clone(),
            events: self.1.clone().unwrap(),
            file_id: 0,
        })
    }
}

struct Accept;

impl CertAsker for Accept {
    async fn ask(&self, _: CertTrust, _: &str, _: u16) -> CertDecision {
        CertDecision::AcceptOnce
    }
}

/// Conecta con `audio` y `drive`, y devuelve lo que vio el servidor cuando `ready` se cumple.
async fn session(
    dir: &std::path::Path,
    audio: bool,
    drive: Option<Drive>,
    ready: fn(&Seen) -> bool,
) -> Shared {
    friki_rdp::init_crypto();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let seen = Shared::default();
    let server_seen = seen.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
        let acceptor = identity.make_acceptor().unwrap();
        let mut server = RdpServer::builder()
            .with_addr(addr)
            .with_hybrid(acceptor, identity.pub_key)
            .with_no_input()
            .with_display_handler(Screen)
            .with_sound_factory(Some(Box::new(SoundFactory(server_seen.clone()))))
            .with_rdpdr_factory(Some(Box::new(FilesFactory(server_seen, None))))
            .build();
        server.set_credentials(Some(Credentials {
            username: "friki".into(),
            password: "clave".into(),
            domain: None,
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                tokio::select! {
                    _ = server.run() => {}
                    _ = stopped => {}
                }
            });
    });
    tokio::time::sleep(Duration::from_millis(200)).await;

    let p = Params {
        host: "127.0.0.1".into(),
        port: addr.port(),
        user: "friki".into(),
        password: Zeroizing::new("clave".into()),
        width: 800,
        height: 600,
        quality: RdpQuality::Low,
        last_profile: None,
        known_hosts: dir.join("known_rdp_hosts"),
        connect_timeout: Duration::from_secs(5),
        clipboard: false,
        audio,
        drive,
    };
    let (input, mut in_rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        friki_rdp::run(p, Accept, &mut in_rx, |_| true)
            .await
            .map(|_| ())
    });
    for _ in 0..200 {
        if ready(&seen.lock().unwrap()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Da tiempo a que llegue algo que no debería.
    tokio::time::sleep(Duration::from_millis(300)).await;
    input.send(Input::Close).unwrap();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let _ = stop.send(());
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn por_defecto_no_se_anuncia_ninguno() {
    let dir = tempfile::tempdir().unwrap();
    let seen = session(dir.path(), false, None, |_| false).await;
    let seen = seen.lock().unwrap();
    assert_eq!((seen.audio_formats, seen.devices), (0, 0), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn el_audio_negocia_pcm() {
    let dir = tempfile::tempdir().unwrap();
    let seen = session(dir.path(), true, None, |s| s.audio_formats > 0).await;
    let seen = seen.lock().unwrap();
    assert!(seen.audio_formats > 0 && seen.devices == 0, "{seen:?}");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread")]
async fn la_unidad_se_lee_pero_no_se_escribe_ni_se_abandona() {
    let dir = tempfile::tempdir().unwrap();
    let share = dir.path().join("share");
    std::fs::create_dir(&share).unwrap();
    std::fs::write(share.join("a.txt"), "dentro").unwrap();
    std::fs::write(dir.path().join("secret"), "fuera").unwrap();
    let drive = Drive {
        path: share.clone(),
        writable: false,
    };
    let seen = session(dir.path(), false, Some(drive), |s| s.done).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.devices, 1, "{seen:?}");
    assert_eq!(seen.read, b"dentro", "{seen:?}");
    let [escape, open, write] = seen.statuses[..] else {
        panic!("{seen:?}");
    };
    assert_ne!(escape, NtStatus::SUCCESS);
    assert_eq!(open, NtStatus::SUCCESS);
    assert_eq!(write, NtStatus::MEDIA_WRITE_PROTECTED);
    assert_eq!(
        std::fs::read_to_string(share.join("a.txt")).unwrap(),
        "dentro"
    );
}
