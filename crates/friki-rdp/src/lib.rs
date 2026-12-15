//! Cliente RDP (Escritorio remoto de Windows) sobre IronRDP, sin interfaz gráfica.
//!
//! - `session`: conexión (NLA obligatoria), bucle de sesión, entrada y envío de rectángulos.
//! - `trust`: huella del certificado TLS del servidor (primera vez se pregunta, si cambia se avisa).
//! - `quality`: perfiles de rendimiento y modo automático (lógica pura).
//! - `rects`: agrupado y codificado binario de lo que cambia.
//! - `keymap`: `KeyboardEvent.code` -> scancode.

pub mod keymap;
pub mod quality;
pub mod rects;
pub mod session;
pub mod trust;

pub use session::{
    CertAsker, CertDecision, End, Error, Event, Input, Params, Stats, init_crypto, run,
};
