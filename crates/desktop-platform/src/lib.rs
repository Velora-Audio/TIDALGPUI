//! Integração com o sistema operacional (reutilizável, sem TIDAL).

#[cfg(target_os = "linux")]
pub mod autostart;
pub mod diskspace;
pub mod fs;
pub mod instance;
pub mod opener;
pub mod paths;
pub mod power;
#[cfg(target_os = "linux")]
pub mod scheme;
pub mod secrets;
