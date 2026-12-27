//! Carpeta local compartida como unidad (RDPDR). El servidor NO es de confianza.
//!
//! El sistema de ficheros lo sirve `ironrdp-rdpdr-native`, que confina las rutas del servidor bajo
//! la carpeta (sin `..`, sin rutas absolutas y sin seguir enlaces). En Unix no tiene modo de solo
//! lectura, así que delante va un filtro de peticiones: [`Guard`].

use std::path::PathBuf;

use ironrdp::core::impl_as_any;
use ironrdp::pdu::PduResult;
use ironrdp::rdpdr::pdu::RdpdrPdu;
use ironrdp::rdpdr::pdu::efs::{
    ClientDriveLockControlResponse, ClientDriveSetInformationResponse,
    ClientDriveSetSecurityResponse, CreateDisposition, CreateOptions, DecodedDeviceControlRequest,
    DesiredAccess, DeviceControlRequest, DeviceControlResponse, DeviceCreateResponse,
    DeviceIoRequest, DeviceIoResponse, DeviceWriteResponse, Information, NtStatus,
    ServerDeviceAnnounceResponse, ServerDriveIoRequest,
};
use ironrdp::rdpdr::pdu::esc::{ScardCall, ScardIoCtlCode};
use ironrdp::rdpdr::{Rdpdr, RdpdrBackend};
use ironrdp::svc::SvcMessage;

use crate::i18n::{CATALOG, t};
use crate::session::Error;

const DEVICE_ID: u32 = 1;
const NAME: &str = "FrikiTerm";
/// Lo que se le deja pedir al servidor sobre una carpeta de solo lectura.
const READ_ACCESS: DesiredAccess = DesiredAccess::FILE_READ_DATA_OR_FILE_LIST_DIRECTORY
    .union(DesiredAccess::FILE_READ_EA)
    .union(DesiredAccess::FILE_EXECUTE)
    .union(DesiredAccess::FILE_READ_ATTRIBUTES)
    .union(DesiredAccess::READ_CONTROL)
    .union(DesiredAccess::SYNCHRONIZE)
    .union(DesiredAccess::GENERIC_READ)
    .union(DesiredAccess::GENERIC_EXECUTE);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    /// Carpeta local (ruta absoluta).
    pub path: PathBuf,
    /// Sin esto el servidor solo puede leer.
    pub writable: bool,
}

/// Canal `rdpdr` con una única unidad.
pub(crate) fn channel(drive: &Drive) -> Result<Rdpdr, Error> {
    let guard = Guard {
        inner: backend(drive)?,
        writable: drive.writable,
    };
    Ok(Rdpdr::new(Box::new(guard), NAME.to_owned())
        .with_drives(Some(vec![(DEVICE_ID, NAME.to_owned())])))
}

fn bad_folder(drive: &Drive) -> Error {
    Error::Unsupported(t!(CATALOG, "rdp.error.drive", path = drive.path.display()))
}

fn checked(drive: &Drive) -> Result<&str, Error> {
    match drive.path.to_str() {
        Some(p) if drive.path.is_absolute() && drive.path.is_dir() => Ok(p),
        _ => Err(bad_folder(drive)),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn backend(drive: &Drive) -> Result<Box<dyn RdpdrBackend>, Error> {
    let path = checked(drive)?;
    Ok(Box::new(
        ironrdp_rdpdr_native::backend::NixRdpdrBackend::new(path.to_owned()),
    ))
}

#[cfg(windows)]
fn backend(drive: &Drive) -> Result<Box<dyn RdpdrBackend>, Error> {
    use ironrdp_rdpdr_native::{RedirectedDrive, WindowsRdpdrBackendFactory};
    let path = checked(drive)?;
    let shared = RedirectedDrive::new(DEVICE_ID, NAME, path, !drive.writable)
        .map_err(|_| bad_folder(drive))?;
    Ok(Box::new(WindowsRdpdrBackendFactory::new(shared).build()))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn backend(drive: &Drive) -> Result<Box<dyn RdpdrBackend>, Error> {
    checked(drive)?;
    Err(bad_folder(drive))
}

/// Deja pasar a la implementación nativa solo lo que permite el modo de la carpeta.
#[derive(Debug)]
struct Guard {
    inner: Box<dyn RdpdrBackend>,
    writable: bool,
}

impl_as_any!(Guard);

/// Los IOCTL de una carpeta de solo lectura se dan por no admitidos: algunos modifican.
fn deny_control(header: DeviceIoRequest) -> PduResult<Vec<SvcMessage>> {
    Ok(vec![SvcMessage::from(RdpdrPdu::DeviceControlResponse(
        DeviceControlResponse {
            device_io_reply: DeviceIoResponse::new(header, NtStatus::NOT_SUPPORTED),
            output_buffer: None,
        },
    ))])
}

/// Solo lectura: lo que cambie algo se responde aquí y no llega a la implementación nativa. El
/// `match` es exhaustivo a propósito: una petición nueva de ironrdp no compila hasta clasificarla.
fn read_only(
    req: ServerDriveIoRequest,
) -> Result<ServerDriveIoRequest, PduResult<Vec<SvcMessage>>> {
    use ServerDriveIoRequest as R;
    const DENIED: NtStatus = NtStatus::MEDIA_WRITE_PROTECTED;
    let pdu = match req {
        R::ServerCreateDriveRequest(mut c) => {
            let opens = c.create_disposition == CreateDisposition::FILE_OPEN
                || c.create_disposition == CreateDisposition::FILE_OPEN_IF;
            let forbidden =
                CreateOptions::FILE_DELETE_ON_CLOSE | CreateOptions::FILE_OPEN_BY_FILE_ID;
            if opens && !c.create_options.intersects(forbidden) {
                // `OPEN_IF` crearía lo que falta: se abre solo lo que ya existe.
                c.create_disposition = CreateDisposition::FILE_OPEN;
                if c.desired_access.contains(DesiredAccess::MAXIMUM_ALLOWED) {
                    c.desired_access |= DesiredAccess::GENERIC_READ;
                }
                c.desired_access &= READ_ACCESS;
                return Ok(R::ServerCreateDriveRequest(c));
            }
            RdpdrPdu::DeviceCreateResponse(DeviceCreateResponse {
                device_io_reply: DeviceIoResponse::new(c.device_io_request, DENIED),
                file_id: 0,
                information: Information::empty(),
            })
        }
        R::DeviceWriteRequest(w) => RdpdrPdu::DeviceWriteResponse(DeviceWriteResponse {
            device_io_reply: DeviceIoResponse::new(w.device_io_request, DENIED),
            length: 0,
        }),
        R::ServerDriveSetInformationRequest(s) => {
            match ClientDriveSetInformationResponse::new(&s, DENIED) {
                Ok(r) => RdpdrPdu::ClientDriveSetInformationResponse(r),
                Err(e) => return Err(Err(ironrdp::pdu::encode_err!(e))),
            }
        }
        R::ServerDriveSetSecurityRequest(s) => {
            match ClientDriveSetSecurityResponse::new(&s, DENIED) {
                Ok(r) => RdpdrPdu::ClientDriveSetSecurityResponse(r),
                Err(e) => return Err(Err(ironrdp::pdu::encode_err!(e))),
            }
        }
        // Un bloqueo exclusivo estorbaría a los programas locales.
        R::ServerDriveLockControlRequest(l) => RdpdrPdu::ClientDriveLockControlResponse(
            ClientDriveLockControlResponse::new(l.device_io_request, DENIED),
        ),
        R::DeviceControlRequest(d) => return Err(deny_control(d.header)),
        other @ (R::DeviceCloseRequest(_)
        | R::DeviceReadRequest(_)
        | R::DeviceFlushBuffersRequest(_)
        | R::ServerDriveQueryInformationRequest(_)
        | R::ServerDriveQueryDirectoryRequest(_)
        | R::ServerDriveNotifyChangeDirectoryRequest(_)
        | R::ServerDriveQueryVolumeInformationRequest(_)
        | R::ServerDriveQuerySecurityRequest(_)) => return Ok(other),
    };
    Err(Ok(vec![SvcMessage::from(pdu)]))
}

impl RdpdrBackend for Guard {
    fn supports_drive_security(&self) -> bool {
        self.writable && self.inner.supports_drive_security()
    }

    fn reset(&mut self) -> PduResult<()> {
        self.inner.reset()
    }

    fn restore_drive(&mut self, device_id: u32) -> PduResult<()> {
        self.inner.restore_drive(device_id)
    }

    fn handle_server_device_announce_response(
        &mut self,
        pdu: ServerDeviceAnnounceResponse,
    ) -> PduResult<()> {
        self.inner.handle_server_device_announce_response(pdu)
    }

    fn handle_scard_call(
        &mut self,
        req: DeviceControlRequest<ScardIoCtlCode>,
        call: ScardCall,
    ) -> PduResult<Vec<SvcMessage>> {
        self.inner.handle_scard_call(req, call)
    }

    fn handle_drive_io_request(&mut self, req: ServerDriveIoRequest) -> PduResult<Vec<SvcMessage>> {
        if self.writable {
            return self.inner.handle_drive_io_request(req);
        }
        match read_only(req) {
            Ok(req) => self.inner.handle_drive_io_request(req),
            Err(denied) => denied,
        }
    }

    fn handle_drive_device_control(
        &mut self,
        req: DecodedDeviceControlRequest<ironrdp::rdpdr::pdu::efs::AnyIoCtlCode>,
    ) -> PduResult<Vec<SvcMessage>> {
        if self.writable {
            return self.inner.handle_drive_device_control(req);
        }
        deny_control(req.request.header)
    }

    fn poll_deferred_messages(&mut self) -> PduResult<Vec<SvcMessage>> {
        self.inner.poll_deferred_messages()
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
