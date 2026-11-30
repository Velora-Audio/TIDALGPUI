//! Reprodução: decodificação de faixas e anel de PCM.
//!
//! Este crate não conhece TIDAL (o app é a ponte via traits) nem GPUI: ele
//! transforma bytes de áudio em PCM [`audio_out`], guarda o que ainda não
//! coube na saída e, em `queue`, mantém o modelo da fila (contexto +
//! ordem + fila manual + shuffle/repeat), dirigido em `player` pela
//! thread de comandos com troca gapless de faixas e política de falha
//! (segurar vs pular). O manifesto de cada faixa resolve SOB DEMANDA
//! pela costura [`Resolver`] (ruling da F4) — a fila guarda só a faixa
//! leve [`Track`].

pub mod adaptive;
pub mod cache;
pub mod crossfade;
pub mod dash;
pub mod decode;
pub mod dedupe;
pub mod download;
pub mod eq;
pub mod h264;
pub mod latency;
pub mod limiter;
pub mod player;
pub mod queue;
pub mod recent;
pub mod ring;
pub mod source;
pub mod ts;
pub mod video;

pub use adaptive::{Meter, SuggestedQuality, Window};
pub use crossfade::{MAX_CROSSFADE_MS, MIN_CROSSFADE_MS, gains};
pub use eq::EqSettings;
pub use player::{Command, EngineHandle, Event, start_engine};
pub use queue::{Advance, BlockedSet, Origin, Queue, QueueView, RepeatMode, Start, Track};
pub use source::{Fetch, FetchError, ManifestSpec, RangeDone, Resolver};
