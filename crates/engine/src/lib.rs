//! Reprodução: decodificação de faixas e anel de PCM.
//!
//! Este crate não conhece TIDAL (o app é a ponte via traits) nem GPUI: ele
//! transforma bytes de áudio em PCM [`audio_out`] e guarda o que ainda não
//! coube na saída.

pub mod decode;
pub mod ring;
