//! Uma gravação por vez. Uma faixa listada de novo sob outro id ou
//! álbum é a MESMA gravação: por id, por ISRC, ou (versões sem ISRC)
//! por título normalizado + primeiro artista com duração a menos de
//! dois segundos — `explicit` e `clean` contam como uma (queue.md
//! §67-71). Cada conferência é busca em hash de chaves feitas uma vez
//! por faixa (porta do `TidalFast/tidal_engine/dedupe.rs`).

use std::collections::{HashMap, HashSet};

use crate::queue::Track;

/// Durações assim próximas são a mesma gravação. A janela do TidalFast
/// é em milissegundos; a nossa faixa guarda segundos, então vale por
/// segundos inteiros (± 2 s).
pub const SAME_LENGTH_MS: u32 = 2_000;

/// Chave de ISRC: maiúsculas — as comparações (aqui e na memória de
/// recentes) são exatas e o catálogo pode entregar em qualquer caixa.
pub(crate) fn isrc_key(isrc: &str) -> String {
    isrc.trim().to_ascii_uppercase()
}

/// O que o embaralhado já segurou, por gravação.
#[derive(Clone, Debug, Default)]
pub struct Dedupe {
    ids: HashSet<u64>,
    isrcs: HashSet<String>,
    /// Versões sem ISRC: (título, artista) normalizados → durações.
    versions: HashMap<(String, String), Vec<u32>>,
}

impl Dedupe {
    /// `true`, e lembrado, quando nenhuma cópia de `track` veio antes:
    /// por id, por ISRC, ou (sem ISRC) por título+artista normalizados
    /// com duração a menos de [`SAME_LENGTH_MS`] (queue.md §67-71).
    pub fn admit(&mut self, track: &Track) -> bool {
        if self.ids.contains(&track.id) {
            return false;
        }
        let isrc = track.isrc.as_deref().map(isrc_key);
        if isrc
            .as_deref()
            .is_some_and(|isrc| self.isrcs.contains(isrc))
        {
            return false;
        }
        // a chave de versão vale com ou sem ISRC: uma versão sem ISRC
        // casa com a que tem (mesma gravação, outro lançamento)
        let key = (track.duration_secs > 0)
            .then(|| version_key(track))
            .flatten();
        if let Some(key) = &key
            && track.isrc.is_none()
            && self.versions.get(key).is_some_and(|lengths| {
                lengths
                    .iter()
                    .any(|length| length.abs_diff(track.duration_secs) * 1000 <= SAME_LENGTH_MS)
            })
        {
            return false;
        }
        self.ids.insert(track.id);
        if let Some(isrc) = &isrc {
            self.isrcs.insert(isrc.clone());
        }
        if let Some(key) = key {
            self.versions
                .entry(key)
                .or_default()
                .push(track.duration_secs);
        }
        true
    }
}

/// Chave de versão: título e artista normalizados.
fn version_key(track: &Track) -> Option<(String, String)> {
    let title = normalised(&track.title);
    let artist = normalised(&track.artist);
    (!title.is_empty() && !artist.is_empty()).then_some((title, artist))
}

/// Só palavras minúsculas, sem a etiqueta `explicit`/`clean`/`edited`
/// entre parênteses ou colchetes (e variantes "… version").
fn normalised(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let mut inner = String::new();
            let mut closed = false;
            for d in chars.by_ref() {
                if d == close {
                    closed = true;
                    break;
                }
                inner.push(d);
            }
            let tag = inner.trim().to_lowercase();
            let is_tag = matches!(
                tag.as_str(),
                "explicit"
                    | "clean"
                    | "edited"
                    | "explicit version"
                    | "clean version"
                    | "edited version"
            );
            if !(closed && is_tag) {
                kept.push(' ');
                kept.push_str(&inner);
                kept.push(' ');
            }
        } else {
            kept.push(c);
        }
    }
    let mut out = String::with_capacity(kept.len());
    for word in kept
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u64, title: &str, artist: &str, secs: u32, isrc: Option<&str>) -> Track {
        Track {
            id,
            title: title.into(),
            artist: artist.into(),
            duration_secs: secs,
            isrc: isrc.map(str::to_string),
            artist_ids: Vec::new(),
        }
    }

    /// (queue.md §67-71) A mesma gravação entra uma vez: por id, por
    /// ISRC, e sem ISRC por título+artista com duração a menos de 2 s —
    /// `explicit`/`clean` são uma só gravação.
    #[test]
    fn the_same_recording_comes_once() {
        let mut seen = Dedupe::default();
        assert!(seen.admit(&song(1, "Song", "Band", 200, Some("X1"))));
        assert!(!seen.admit(&song(1, "Other", "Other", 1, None)), "id");
        assert!(!seen.admit(&song(2, "Song (Live)", "Band", 90, Some("X1"))));
        assert!(seen.admit(&song(3, "Tune [Explicit]", "Band", 180, None)));
        assert!(!seen.admit(&song(4, "tune (Clean)", "BAND", 182, None)));
        assert!(
            seen.admit(&song(5, "Tune", "Band", 190, None)),
            "duração longe é outra versão"
        );
        assert!(seen.admit(&song(6, "Tune (Live)", "Band", 180, None)));
        // um ISRC em caixa diferente é o mesmo ISRC
        assert!(!seen.admit(&song(7, "Whatever", "Band", 100, Some("x1"))));
    }
}
