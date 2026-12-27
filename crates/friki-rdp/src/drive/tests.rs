//! El «servidor» de estas pruebas es hostil: pide salir de la carpeta y cambiar una de solo
//! lectura. Las peticiones pasan por el filtro y por la implementación nativa de verdad.

use std::fs;
use std::os::unix::fs::symlink;

use ironrdp::rdpdr::pdu::efs::{
    Boolean, DeviceReadRequest, FileDispositionInformation, FileInformationClass,
    FileRenameInformation, MajorFunction, MinorFunction, ServerDriveSetInformationRequest,
};

use super::*;

const OK: u32 = 0;
const PROTECTED: u32 = 0xC000_00A2;

struct Share {
    dir: tempfile::TempDir,
    guard: Guard,
}

impl Share {
    /// `dir/share` es lo compartido; `dir/secret` queda fuera.
    fn new(writable: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        fs::create_dir_all(share.join("sub")).unwrap();
        fs::write(share.join("a.txt"), "dentro").unwrap();
        fs::write(dir.path().join("secret"), "fuera").unwrap();
        symlink(dir.path().join("secret"), share.join("link")).unwrap();
        symlink("..", share.join("up")).unwrap();
        let inner = backend(&Drive {
            path: share,
            writable,
        })
        .unwrap();
        Self {
            dir,
            guard: Guard { inner, writable },
        }
    }

    fn send(&mut self, req: ServerDriveIoRequest) -> Vec<u8> {
        let out = self.guard.handle_drive_io_request(req).unwrap();
        out[0].encode_unframed_pdu().unwrap()
    }

    /// `(estado, file_id)`.
    fn create(
        &mut self,
        path: &str,
        access: DesiredAccess,
        disposition: CreateDisposition,
        options: CreateOptions,
    ) -> (u32, u32) {
        let r = self.send(ServerDriveIoRequest::ServerCreateDriveRequest(
            ironrdp::rdpdr::pdu::efs::DeviceCreateRequest {
                device_io_request: header(0, MajorFunction::Create),
                desired_access: access,
                allocation_size: 0,
                file_attributes: ironrdp::rdpdr::pdu::efs::FileAttributes::empty(),
                shared_access: ironrdp::rdpdr::pdu::efs::SharedAccess::empty(),
                create_disposition: disposition,
                create_options: options,
                path: path.into(),
            },
        ));
        (status(&r), u32_at(&r, 16))
    }

    fn open(&mut self, path: &str) -> (u32, u32) {
        self.create(
            path,
            DesiredAccess::GENERIC_READ,
            CreateDisposition::FILE_OPEN,
            CreateOptions::empty(),
        )
    }

    fn read(&mut self, file_id: u32) -> Vec<u8> {
        let r = self.send(ServerDriveIoRequest::DeviceReadRequest(DeviceReadRequest {
            device_io_request: header(file_id, MajorFunction::Read),
            length: 64,
            offset: 0,
        }));
        assert_eq!(status(&r), OK);
        r[20..].to_vec()
    }

    fn write(&mut self, file_id: u32) -> u32 {
        let r = self.send(ServerDriveIoRequest::DeviceWriteRequest(
            ironrdp::rdpdr::pdu::efs::DeviceWriteRequest {
                device_io_request: header(file_id, MajorFunction::Write),
                offset: 0,
                write_data: b"pisado".to_vec(),
            },
        ));
        status(&r)
    }

    fn set(&mut self, file_id: u32, set_buffer: FileInformationClass) -> u32 {
        let r = self.send(ServerDriveIoRequest::ServerDriveSetInformationRequest(
            ServerDriveSetInformationRequest {
                device_io_request: header(file_id, MajorFunction::SetInformation),
                set_buffer,
            },
        ));
        status(&r)
    }

    fn rename(&mut self, file_id: u32, to: &str) -> u32 {
        self.set(
            file_id,
            FileInformationClass::Rename(FileRenameInformation {
                replace_if_exists: Boolean::True,
                file_name: to.into(),
            }),
        )
    }

    fn file(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap_or_default()
    }

    fn entries(&self, path: &str) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(self.dir.path().join(path))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
}

fn header(file_id: u32, major_function: MajorFunction) -> DeviceIoRequest {
    DeviceIoRequest {
        device_id: DEVICE_ID,
        file_id,
        completion_id: 1,
        major_function,
        minor_function: MinorFunction::from(0),
    }
}

fn u32_at(r: &[u8], at: usize) -> u32 {
    r.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn status(r: &[u8]) -> u32 {
    u32_at(r, 12)
}

/// Rutas con las que un servidor intentaría salir de la carpeta.
const ESCAPES: [&str; 9] = [
    "\\..\\secret",
    "..\\secret",
    "\\sub\\..\\..\\secret",
    "\\..",
    "/etc/passwd",
    "\\\\etc\\passwd",
    "\\sub/../../secret",
    "\\link",
    "\\up\\secret",
];

#[test]
fn ninguna_ruta_sale_de_la_carpeta() {
    for writable in [false, true] {
        let mut s = Share::new(writable);
        for path in ESCAPES {
            assert_ne!(s.open(path).0, OK, "abrir {path} (escritura: {writable})");
            for disposition in [
                CreateDisposition::FILE_OVERWRITE_IF,
                CreateDisposition::FILE_OPEN_IF,
            ] {
                let (st, id) = s.create(
                    path,
                    DesiredAccess::GENERIC_ALL,
                    disposition,
                    CreateOptions::empty(),
                );
                // Si algo se abrió, no puede ser lo de fuera: escribir no lo toca.
                if st == OK {
                    s.write(id);
                }
            }
            assert_eq!(s.file("secret"), "fuera", "{path}");
        }
        assert_eq!(s.entries(""), ["secret", "share"]);
        // El fichero de dentro sí se lee.
        let (st, id) = s.open("\\a.txt");
        assert_eq!(st, OK);
        assert_eq!(s.read(id), b"dentro");
    }
}

#[test]
fn renombrar_no_saca_ni_mete_ficheros() {
    let mut s = Share::new(true);
    for to in ["\\..\\robado", "\\up\\robado", "/tmp/robado", "\\link"] {
        let (st, id) = s.create(
            "\\a.txt",
            DesiredAccess::GENERIC_ALL,
            CreateDisposition::FILE_OPEN,
            CreateOptions::empty(),
        );
        assert_eq!(st, OK);
        s.rename(id, to);
        assert_eq!(s.file("secret"), "fuera", "{to}");
        assert_eq!(s.entries(""), ["secret", "share"], "{to}");
        fs::write(s.dir.path().join("share/a.txt"), "dentro").unwrap();
    }
    // Control: dentro de la carpeta sí se puede.
    let (_, id) = s.create(
        "\\a.txt",
        DesiredAccess::GENERIC_ALL,
        CreateDisposition::FILE_OPEN,
        CreateOptions::empty(),
    );
    assert_eq!(s.rename(id, "\\b.txt"), OK);
    assert_eq!(s.file("share/b.txt"), "dentro");
}

#[test]
fn solo_lectura_no_cambia_nada() {
    let mut s = Share::new(false);
    let before = s.entries("share");
    // Ni con todos los permisos pedidos al abrir.
    let (st, id) = s.create(
        "\\a.txt",
        DesiredAccess::GENERIC_ALL | DesiredAccess::MAXIMUM_ALLOWED,
        CreateDisposition::FILE_OPEN_IF,
        CreateOptions::empty(),
    );
    assert_eq!(st, OK);
    assert_eq!(s.write(id), PROTECTED);
    assert_eq!(s.rename(id, "\\b.txt"), PROTECTED);
    let delete =
        FileInformationClass::Disposition(FileDispositionInformation { delete_pending: 1 });
    assert_eq!(s.set(id, delete), PROTECTED);

    for disposition in [
        CreateDisposition::FILE_CREATE,
        CreateDisposition::FILE_SUPERSEDE,
        CreateDisposition::FILE_OVERWRITE,
        CreateDisposition::FILE_OVERWRITE_IF,
    ] {
        for path in ["\\a.txt", "\\nuevo"] {
            let st = s.create(
                path,
                DesiredAccess::GENERIC_ALL,
                disposition,
                CreateOptions::empty(),
            );
            assert_eq!(st.0, PROTECTED, "{path}");
        }
    }
    let st = s.create(
        "\\a.txt",
        DesiredAccess::DELETE,
        CreateDisposition::FILE_OPEN,
        CreateOptions::FILE_DELETE_ON_CLOSE,
    );
    assert_eq!(st.0, PROTECTED);
    for options in [CreateOptions::empty(), CreateOptions::FILE_DIRECTORY_FILE] {
        let st = s.create(
            "\\nuevo",
            DesiredAccess::GENERIC_ALL,
            CreateDisposition::FILE_OPEN_IF,
            options,
        );
        assert_ne!(st.0, OK);
    }
    assert_eq!(s.entries("share"), before);
    assert_eq!(s.file("share/a.txt"), "dentro");
}

#[test]
fn con_escritura_se_escribe_dentro() {
    let mut s = Share::new(true);
    let (st, id) = s.create(
        "\\nuevo",
        DesiredAccess::GENERIC_ALL,
        CreateDisposition::FILE_CREATE,
        CreateOptions::empty(),
    );
    assert_eq!(st, OK);
    assert_eq!(s.write(id), OK);
    assert_eq!(s.file("share/nuevo"), "pisado");
}

#[test]
fn la_carpeta_debe_existir_y_ser_absoluta() {
    for path in ["relativa", "/no/existe/friki", "/etc/hosts"] {
        let drive = Drive {
            path: path.into(),
            writable: false,
        };
        assert!(channel(&drive).is_err(), "{path}");
    }
}
