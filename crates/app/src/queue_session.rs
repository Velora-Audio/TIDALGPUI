//! A sessão de fila persistida (queue.md regra 9): o que fecha o app fica
//! em disco, por conta, e volta pausado no começo seguinte.
//!
//! O arquivo é o envelope do cache de conta (`{version, account_id, data}`)
//! em `state/queue/<hex(id da conta)>.json`: uma conta nunca lê a sessão
//! da outra — o envelope confere o dono na leitura, como o cache de conta
//! confere o dele. O que viaja é o retrato do motor ([`EngineSnapshot`])
//! mais o volume e o estado do now playing; a fila em si (o contexto, a
//! ordem de tocar, a manual com duplicatas, a posição ouvida) mora dentro
//! do retrato.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tidalgpui_engine::player::EngineSnapshot;

use crate::account_cache::{self, Cache};

#[cfg(test)]
mod tests;

/// Versão do envelope de `queue.json`.
pub(crate) const VERSION: u32 = 1;

/// O que a sessão de fila guarda: o retrato do motor (a fila com o
/// contexto, os modos e a posição ouvida) + o volume + se o now playing
/// estava aberto.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    /// O retrato do motor no instante da gravação.
    pub snapshot: EngineSnapshot,
    /// O volume de software da última sessão (a barra volta nele).
    pub volume: f32,
    /// Se o painel de now playing estava aberto.
    pub now_playing_open: bool,
    /// (regra 4, Task 10) O History do painel da fila, mais antigo
    /// primeiro — a regra 9 o guarda com a sessão. Ausente num arquivo da
    /// Task 9 (antes do painel): o History volta vazio.
    #[serde(default)]
    pub history: Vec<tidalgpui_engine::Track>,
}

/// O arquivo da conta: `state/queue/<hex(id da conta)>.json`.
pub(crate) fn file(state_dir: &Path, account_id: &str) -> PathBuf {
    state_dir
        .join("queue")
        .join(account_cache::hex_account_id(account_id))
        .with_extension("json")
}

/// Lê a sessão da conta: o envelope confere o dono (uma conta nunca lê a
/// sessão da outra) e ilegível/ausente é o mesmo que nada salvo.
pub(crate) fn read(state_dir: &Path, account_id: &str) -> Option<Saved> {
    let bytes = std::fs::read(file(state_dir, account_id)).ok()?;
    let cache: Cache<Saved> = serde_json::from_slice(&bytes).ok()?;
    (cache.version == VERSION && cache.account_id == account_id).then_some(cache.data)
}

/// Grava a sessão atomicamente (arquivo temporário + rename).
pub(crate) fn write(state_dir: &Path, account_id: &str, saved: Saved) -> io::Result<()> {
    let path = file(state_dir, account_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    desktop_platform::fs::write_atomic(
        &path,
        &serde_json::to_vec(&Cache::new(account_id, saved)).map_err(io::Error::other)?,
    )
}

/// Apaga o arquivo da conta (a saída da conta); ausente é o trabalho feito.
pub(crate) fn purge(state_dir: &Path, account_id: &str) {
    match std::fs::remove_file(file(state_dir, account_id)) {
        Ok(()) => {}
        // Já não existia: a saída fez o seu trabalho.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => log::warn!("a sessão de fila não apagou ao sair: {error}"),
    }
}
