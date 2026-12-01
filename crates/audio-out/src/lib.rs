//! Saída de áudio por plataforma (reutilizável, sem TIDAL).
//!
//! O motor possuí um `Box<dyn Output>` e empurra blocos [`PcmBuffer`]
//! (intercalado, little-endian); as implementações reais ficam atrás das
//! traits [`Output`] e [`OutputFactory`].

mod fallback;
mod output;

pub use fallback::{FallbackFactory, OutputReport, SharedReport, refusal_reason};

pub use output::{
    FallbackReason, Output, OutputError, OutputFactory, OutputOptions, PcmBuffer, PcmFormat,
    StreamParams,
};

/// Saída exclusiva ALSA (`hw:` com reserva de dispositivo) no Linux.
#[cfg(target_os = "linux")]
pub mod exclusive;
/// Backend ALSA no Linux (modo compartilhado, dispositivo `default`).
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{AlsaFactory, AlsaOutput, AudioDevice, DeviceChoice, devices};

/// Backend CoreAudio compartilhado no macOS.
#[cfg(target_os = "macos")]
mod coreaudio;
#[cfg(target_os = "macos")]
pub use coreaudio::{CoreAudioFactory, CoreAudioOutput};
/// Backend WASAPI compartilhado no Windows.
#[cfg(target_os = "windows")]
mod wasapi;
#[cfg(target_os = "windows")]
pub use wasapi::{WasapiFactory, WasapiOutput};

/// Fake de saída para testes; disponível com a feature `test-support`
/// (ou nos testes do próprio crate).
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
