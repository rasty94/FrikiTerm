//! Cliente RDP (Escritorio remoto de Windows) sobre IronRDP, sin interfaz gráfica.
//!
//! - `session`: conexión (NLA obligatoria), bucle de sesión, entrada y envío de rectángulos. Sobre
//!   TCP (`run`) o sobre cualquier flujo ya abierto, p. ej. un canal de un bastión SSH (`run_over`).
//! - `trust`: huella del certificado TLS del servidor (primera vez se pregunta, si cambia se avisa).
//! - `quality`: perfiles de rendimiento y modo automático (lógica pura).
//! - `display`: tamaño válido al redimensionar (Display Control).
//! - `clip`: portapapeles de texto (CLIPRDR).
//! - `drive`: carpeta local compartida como unidad (RDPDR), de solo lectura por defecto.
//! - `rects`: agrupado y codificado binario de lo que cambia.
//! - `keymap`: `KeyboardEvent.code` -> scancode.
//! - `pointer`: cursor del servidor (imagen con identificador, por defecto, oculto).

pub mod clip;
pub mod display;
pub mod drive;
mod i18n;
pub mod keymap;
pub mod pointer;
pub mod quality;
pub mod rects;
pub mod session;
pub mod trust;

pub use drive::Drive;
pub use session::{
    CertAsker, CertDecision, End, Error, Event, Input, Params, Stats, Transport, init_crypto, run,
    run_over,
};
