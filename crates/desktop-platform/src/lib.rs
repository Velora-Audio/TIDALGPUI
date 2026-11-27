//! Integração com o sistema operacional (reutilizável, sem TIDAL).

pub mod fs;
pub mod instance;
pub mod opener;
pub mod paths;
#[cfg(target_os = "linux")]
pub mod scheme;
pub mod secrets;
