//! Limitador com look-ahead para a saída final.
//!
//! Porta do `labs/TidalFast/src/limiter.rs` (mesmo autor): o modo
//! `catch_overs` — passthrough bit-exato abaixo do fundo de escala, só o
//! over da soma (o crossfade) segurado, com o mesmo ganho nos dois canais,
//! look-ahead de 8 ms e release de 100 ms. As constantes da referência:

/// Limiar do limitador, abaixo do fundo de escala para os picos
/// inter-amostra.
pub const THRESHOLD_DB: f64 = -1.0;
/// Largura do knee suave abaixo do limiar.
pub const KNEE_DB: f64 = 2.0;
/// Ataque e release em milissegundos.
pub const ATTACK_MS: f64 = 1.5;
/// Release do limitador.
pub const RELEASE_MS: f64 = 100.0;
/// Look-ahead: tempo para o ataque assentar antes do pico chegar.
pub const LOOKAHEAD_MS: f64 = 8.0;
