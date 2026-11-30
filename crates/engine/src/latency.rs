//! Spans de latência do caminho crítico clique → primeiro som (r7 §1).
//!
//! Atrás da variável `TIDALGPUI_LAT=1` (ou do forçado dos testes), cada
//! etapa imprime UMA linha no stderr: `lat op=<etapa> track=<id> t_ms=<n>`.
//! O `t_ms` conta desde o `click` (o clique na faixa). A linha nunca carrega
//! URL nem token: só o nome fixo da etapa, o id numérico e o tempo.
//!
//! A bancada é o `TestServer` do `tidal` com atraso configurável por rota
//! (`ScriptedResponse::with_delay`): o relatório `docs/recon/t41-...`
//! mostra os números antes das otimizações.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A variável que liga os spans fora dos testes.
pub const ENV_VAR: &str = "TIDALGPUI_LAT";

/// Um span gravado: a faixa, a etapa e o tempo desde o `click`.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    /// O id numérico da faixa (nunca URL nem token).
    pub track: u64,
    /// O nome fixo da etapa (r7 §1).
    pub op: &'static str,
    /// O tempo desde o `click`.
    pub at: Duration,
}

/// O relógio zero + o gravador (atrás de lock: spans saem de várias
/// threads — a do motor, as de carga e o runtime tokio).
struct Recorder {
    start: Option<Instant>,
    spans: Vec<Span>,
}

impl Recorder {
    fn fresh() -> Self {
        Self {
            start: None,
            spans: Vec::new(),
        }
    }
}

fn recorder() -> &'static Mutex<Recorder> {
    static RECORDER: OnceLock<Mutex<Recorder>> = OnceLock::new();
    RECORDER.get_or_init(|| Mutex::new(Recorder::fresh()))
}

/// O forçado dos testes (`set_forced(true)` em vez de variável de
/// ambiente — o ambiente é global do processo e os testes rodam em
/// paralelo; cada teste filtra os spans pelo id único da faixa dele).
static FORCED: AtomicBool = AtomicBool::new(false);

/// Liga/desliga a gravação nos testes (o ambiente continua valendo).
pub fn set_forced(forced: bool) {
    FORCED.store(forced, Ordering::SeqCst);
}

/// Os spans estão ligados (variável ou forçado)?
pub fn enabled() -> bool {
    FORCED.load(Ordering::SeqCst) || std::env::var(ENV_VAR).is_ok_and(|value| value == "1")
}

/// Apaga o relógio e os spans (o começo de cada reprodução de teste).
pub fn clear() {
    let mut recorder = recorder().lock().expect("gravador de latência");
    *recorder = Recorder::fresh();
}

/// Os spans gravados até aqui, na ordem de emissão.
pub fn recorded() -> Vec<Span> {
    recorder()
        .lock()
        .expect("gravador de latência")
        .spans
        .clone()
}

/// Só os spans da faixa `track`, na ordem de emissão.
pub fn recorded_for(track: u64) -> Vec<Span> {
    recorded()
        .into_iter()
        .filter(|span| span.track == track)
        .collect()
}

/// O clique: zera o relógio e abre a reprodução da faixa `track`.
pub fn click(track: u64) {
    emit(track, "click", true);
}

/// Um span da etapa `op` na reprodução da faixa `track`. Sem efeito com
/// os spans desligados; fora disso, imprime a linha e grava.
pub fn span(track: u64, op: &'static str) {
    emit(track, op, false);
}

fn emit(track: u64, op: &'static str, reset: bool) {
    if !enabled() {
        return;
    }
    let at = {
        let mut recorder = recorder().lock().expect("gravador de latência");
        if reset || recorder.start.is_none() {
            recorder.start = Some(Instant::now());
        }
        let at = recorder.start.expect("relógio zerado").elapsed();
        recorder.spans.push(Span { track, op, at });
        at
    };
    eprintln!(
        "lat op={op} track={track} t_ms={:.1}",
        at.as_secs_f64() * 1000.0
    );
}
