//! Reprodução: decodificação de faixas e anel de PCM.
//!
//! Este crate não conhece TIDAL (o app é a ponte via traits) nem GPUI: ele
//! transforma bytes de áudio em PCM [`audio_out`], guarda o que ainda não
//! coube na saída e, em `player`, mantém a thread de comandos com fila,
//! troca gapless de faixas e política de falha (segurar vs pular).

pub mod dash;
pub mod decode;
pub mod player;
pub mod queue;
pub mod ring;
pub mod source;

pub use player::{Command, EngineHandle, Event, start_engine};
pub use source::{Fetch, FetchError, ManifestSpec, PlayRequest};
