//! O que tocou ultimamente, para um shuffle não começar sempre nas
//! mesmas faixas e o autoplay não trazer de volta o que acabou de
//! tocar (queue.md §67-77).
//!
//! A memória é um arquivo pequeno de ids apenas: as últimas
//! [`PER_CONTEXT`] faixas por contexto (no máximo [`CONTEXTS`]
//! contextos) e as últimas [`ALL`] no total. Lê-se uma vez, quando
//! precisar pela primeira vez, e grava-se atomicamente alguns
//! segundos depois da última mudança, numa thread própria — nunca no
//! caminho do áudio (porta do `TidalFast/tidal_engine/recent.rs`).

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::dedupe::isrc_key;
use crate::queue::Track;

/// Faixas lembradas por contexto.
pub const PER_CONTEXT: usize = 200;
/// Faixas lembradas no total, para o autoplay.
pub const ALL: usize = 200;
/// Quantas faixas recentes o autoplay deixa fora da continuação.
pub const AUTOPLAY_WINDOW: usize = 100;
/// Contextos lembrados; o menos recente sai primeiro.
const CONTEXTS: usize = 40;
/// Quanto tempo uma mudança espera por outras antes de ser gravada.
const DEBOUNCE: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    /// Id da faixa no TIDAL.
    u: u64,
    /// ISRC da gravação (maiúsculo), quando havia.
    i: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    version: u32,
    all: VecDeque<Entry>,
    /// Contextos lembrados; o menos recente primeiro.
    contexts: Vec<(String, VecDeque<Entry>)>,
}

#[derive(Debug, Default)]
struct Inner {
    path: Option<PathBuf>,
    loaded: bool,
    stored: Stored,
    dirty: bool,
    scheduled: bool,
}

impl Inner {
    /// Lê o arquivo UMA vez; danificado (ou ausente) começa limpo
    /// (queue.md §71-73).
    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        if let Some(stored) = self
            .path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
        {
            self.stored = stored;
        }
    }

    /// Grava atomicamente, no melhor esforço: falhar não derruba a
    /// memória em RAM (e nunca corre no caminho do áudio).
    fn write(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        self.dirty = false;
        self.stored.version = 1;
        if let Ok(bytes) = serde_json::to_vec(&self.stored) {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = write_atomically(path, &bytes);
        }
    }
}

/// Faixas a manter longe de um shuffle ou de uma continuação: ids e
/// ISRCs, para a conferência ser duas buscas em hash.
#[derive(Clone, Debug, Default)]
pub struct Avoid {
    ids: HashSet<u64>,
    isrcs: HashSet<String>,
}

impl Avoid {
    /// Nada lembrado?
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// A faixa é uma das lembradas? Por id ou por ISRC.
    pub fn hit(&self, track: &Track) -> bool {
        self.ids.contains(&track.id)
            || track
                .isrc
                .as_deref()
                .is_some_and(|isrc| self.isrcs.contains(&isrc_key(isrc)))
    }

    fn add(&mut self, entry: &Entry) {
        self.ids.insert(entry.u);
        if let Some(isrc) = &entry.i {
            self.isrcs.insert(isrc.clone());
        }
    }
}

/// Um pega da memória, partilhado pelos clones (a fila e quem a
/// clonar olham a mesma).
#[derive(Clone, Debug, Default)]
pub struct Recent {
    inner: Arc<Mutex<Inner>>,
}

impl Recent {
    /// Memória guardada em `path`; nada se lê antes de precisar.
    pub fn at(path: PathBuf) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                path: Some(path),
                ..Inner::default()
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `track` começou a tocar em `context` (quando é do próprio
    /// ouvinte): entra na memória do contexto (as últimas
    /// [`PER_CONTEXT`], cada faixa uma vez) e no total (as últimas
    /// [`ALL`]) — e a gravação fica agendada, 3 s após a última
    /// mudança, numa thread própria (queue.md §71-72).
    pub fn note(&self, context: Option<&str>, track: &Track) {
        let entry = Entry {
            u: track.id,
            i: track.isrc.as_deref().map(isrc_key),
        };
        let mut inner = self.lock();
        inner.load();
        if let Some(context) = context {
            let contexts = &mut inner.stored.contexts;
            let at = contexts.iter().position(|(uri, _)| uri == context);
            let (uri, mut plays) = match at {
                Some(at) => contexts.remove(at),
                None => (context.to_string(), VecDeque::new()),
            };
            plays.retain(|old| old.u != entry.u);
            plays.push_back(entry.clone());
            while plays.len() > PER_CONTEXT {
                plays.pop_front();
            }
            contexts.push((uri, plays));
            while contexts.len() > CONTEXTS {
                contexts.remove(0);
            }
        }
        let all = &mut inner.stored.all;
        all.retain(|old| old.u != entry.u);
        all.push_back(entry);
        while all.len() > ALL {
            all.pop_front();
        }
        inner.dirty = true;
        // o debounce: grava 3 s depois da ÚLTIMA mudança, fora do
        // caminho do áudio — a thread só acorda quando há sujeito
        if inner.path.is_some() && !std::mem::replace(&mut inner.scheduled, true) {
            let this = self.clone();
            let spawned = thread::Builder::new()
                .name("tidalgpui-recent".into())
                .spawn(move || {
                    thread::sleep(DEBOUNCE);
                    let mut inner = this.lock();
                    inner.scheduled = false;
                    if inner.dirty {
                        inner.write();
                    }
                });
            if spawned.is_err() {
                inner.scheduled = false;
            }
        }
    }

    /// As últimas `count` tocadas em `context`.
    pub fn in_context(&self, context: &str, count: usize) -> Avoid {
        let mut inner = self.lock();
        inner.load();
        let mut avoid = Avoid::default();
        if let Some((_, plays)) = inner.stored.contexts.iter().find(|(uri, _)| uri == context) {
            plays
                .iter()
                .rev()
                .take(count)
                .for_each(|entry| avoid.add(entry));
        }
        avoid
    }

    /// As últimas `count` tocadas em qualquer contexto.
    pub fn overall(&self, count: usize) -> Avoid {
        let mut inner = self.lock();
        inner.load();
        let mut avoid = Avoid::default();
        inner
            .stored
            .all
            .iter()
            .rev()
            .take(count)
            .for_each(|entry| avoid.add(entry));
        avoid
    }

    /// Grava agora o que mudou (no fim da sessão, sem esperar o
    /// debounce).
    pub fn flush(&self) {
        let mut inner = self.lock();
        if inner.dirty {
            inner.write();
        }
    }
}

/// Grava `bytes` em `path` por um arquivo temporário, para um leitor
/// nunca ver pela metade (porta do `write_atomically` do TidalFast).
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("part");
    std::fs::write(&temporary, bytes)
        .and_then(|()| std::fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(n: u64) -> Track {
        Track {
            id: n,
            title: format!("faixa {n}"),
            artist: "artista".into(),
            duration_secs: 180,
            isrc: Some(format!("ISRC{n}")),
            artist_ids: Vec::new(),
        }
    }

    /// (queue.md §71-73) As tocadas sobrevivem a um reinício, ficam
    /// limitadas (200 por contexto / 200 no total), o arquivo guarda
    /// ids+ISRCs apenas — e um danificado começa memória nova.
    #[test]
    fn plays_survive_a_restart_and_are_capped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("recent_plays.json");
        let recent = Recent::at(path.clone());
        for n in 0..300 {
            recent.note(Some("tidal:artist:1"), &track(n));
        }
        recent.flush();
        let again = Recent::at(path.clone());
        let avoid = again.in_context("tidal:artist:1", 1000);
        assert!(avoid.hit(&track(299)) && avoid.hit(&track(100)));
        assert!(!avoid.hit(&track(99)), "só as últimas 200 ficam");
        assert!(!again.in_context("tidal:artist:2", 10).hit(&track(299)));
        assert!(again.overall(100).hit(&track(299)));
        assert!(!again.overall(100).hit(&track(150)));
        // o arquivo guarda ids apenas: pequeno, sem títulos.
        let bytes = std::fs::read(&path).expect("recent_plays.json");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("faixa"), "sem títulos: {text}");
        assert!(std::fs::metadata(&path).unwrap().len() < 30_000);
        // danificado → memória nova
        std::fs::write(&path, b"{ nope").unwrap();
        assert!(Recent::at(path).overall(10).is_empty());
    }
}
