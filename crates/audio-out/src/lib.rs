//! Saída de áudio por plataforma (reutilizável, sem TIDAL).
//!
//! O motor possuí um `Box<dyn Output>` e empurra blocos [`PcmBuffer`]
//! (intercalado, little-endian); as implementações reais ficam atrás das
//! traits [`Output`] e [`OutputFactory`].

mod output;

pub use output::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

/// Fake de saída para testes; disponível com a feature `test-support`
/// (ou nos testes do próprio crate).
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
