//! (regra 13) Os bloqueios de artista e faixa da conta, e (regra 14) o
//! filtro de conteúdo explícito/IA.
//!
//! O TIDAL guarda as listas em `users/{id}/blocks/{artists,tracks}`; o app
//! as lê UMA vez por sessão (com retry de 30 s numa falha) e as mantém
//! atualizadas pelas escritas feitas aqui. A escrita é OTIMISTA: o desejo
//! aparece na hora (`wanted`) e vence a lista até o TIDAL responder. Uma
//! escrita por alvo viaja de cada vez; um desejo mais novo do mesmo alvo
//! espera a resposta da que está em voo (`written` devolve o próximo). Uma
//! recusa restaura o estado anterior — o rótulo do menu volta.
//!
//! O que a fila deve deixar de fora é um [`BlockedSet`] (listas + desejos +
//! confirmações) sincronizado no motor a cada mudança. Nada é removido da
//! fila: levantar um bloqueio devolve as faixas. Vídeos NUNCA são
//! bloqueados (o TIDAL não os lista; a fila desta fase só toca faixas).
//!
//! A porta é a do TidalFast (`src/artist_blocks.rs` e
//! `src/content_filter.rs`), adaptada aos ids numéricos do `model`. As
//! listas se veem e se editam em Settings > Blocked
//! ([`crate::shell::BlockedView`]).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tidalgpui_engine::BlockedSet;
use tidalgpui_model as model;
use tidalgpui_model::{ArtistId, TrackId};

use crate::messages;
use crate::settings::Settings;

/// Quanto tempo depois de uma leitura falha a lista não é pedida de novo.
pub const BLOCK_RETRY: Duration = Duration::from_secs(30);

/// O que se bloqueia: um artista ou uma faixa ("Don't play this").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockTarget {
    Artist(ArtistId),
    Track(TrackId),
}

/// O estado dos bloqueios de UMA conta: a lista lida, os desejos
/// otimistas e as escritas em voo.
///
/// \[`Default`\] é a conta sem nada lido nem desejado (a fila não bloqueia
/// ninguém).
#[derive(Debug, Default)]
pub struct Blocks {
    /// As listas do TIDAL, quando chegaram.
    lists: Option<model::BlockLists>,
    /// Uma leitura das listas está em voo.
    loading: bool,
    /// Quando a leitura falhou: antes disso, não se pede de novo.
    retry_at: Option<Instant>,
    /// O que o ouvinte pediu e o TIDAL ainda não confirmou (o rótulo
    /// otimista).
    wanted: HashMap<BlockTarget, bool>,
    /// As escritas em voo: no máximo UMA por alvo.
    in_flight: HashSet<BlockTarget>,
    /// Escritas confirmadas antes de a lista ser lida (a lista manda
    /// quando chegar).
    confirmed: HashMap<BlockTarget, bool>,
    /// Quantas escritas já foram pedidas, e quantas havia quando a leitura
    /// em voo saiu: com diferença, a resposta pode ser anterior a uma delas.
    writes: u64,
    writes_at_read: u64,
}

impl Blocks {
    /// Se a lista deve ser pedida agora — e marca o pedido. Uma vez lida,
    /// não é pedida de novo nesta sessão; uma falha espera
    /// [`BLOCK_RETRY`]; e um desejo/escrita em voo adia a leitura (uma
    /// resposta que pode ser anterior à escrita não pode desfazê-la).
    pub fn start_loading(&mut self, now: Instant) -> bool {
        if self.lists.is_some()
            || self.loading
            || !self.wanted.is_empty()
            || !self.in_flight.is_empty()
            || self.retry_at.is_some_and(|at| now < at)
        {
            return false;
        }
        self.begin_read();
        true
    }

    /// Pede a lista de novo, já lida ou à espera do retry (a página dos
    /// bloqueados, ao abrir ou no *Retry*) — e marca o pedido. O que se
    /// sabe continua valendo enquanto a resposta não chega.
    pub fn start_refresh(&mut self) -> bool {
        if self.loading || !self.wanted.is_empty() || !self.in_flight.is_empty() {
            return false;
        }
        self.begin_read();
        true
    }

    fn begin_read(&mut self) {
        self.loading = true;
        self.writes_at_read = self.writes;
    }

    /// A resposta da leitura: `Some` guarda a lista (se nenhuma escrita
    /// dela pode ser mais nova); `None` arma o retry de 30 s.
    pub fn loaded(&mut self, lists: Option<model::BlockLists>, now: Instant) {
        self.loading = false;
        let Some(lists) = lists else {
            self.retry_at = Some(now + BLOCK_RETRY);
            return;
        };
        if self.writes == self.writes_at_read && self.wanted.is_empty() && self.in_flight.is_empty()
        {
            self.lists = Some(lists);
            self.confirmed.clear();
        }
        // Resposta que pode anteceder uma escrita nossa: descartada; a
        // próxima leitura (30 s) a refaz.
        self.retry_at = Some(now + BLOCK_RETRY);
    }

    /// A lista já foi lida nesta sessão.
    pub fn list_loaded(&self) -> bool {
        self.lists.is_some()
    }

    /// Uma leitura está em voo.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Quando a leitura falhou e pode ser pedida de novo.
    pub fn retry_at(&self) -> Option<Instant> {
        self.retry_at
    }

    /// O estado conhecido de um alvo: o desejo otimista vence a lista; sem
    /// lista, vale a última escrita confirmada.
    fn known(&self, target: BlockTarget) -> bool {
        if let Some(blocked) = self.wanted.get(&target) {
            return *blocked;
        }
        if let Some(lists) = &self.lists {
            return match target {
                BlockTarget::Artist(id) => lists.artists.contains(&id),
                BlockTarget::Track(id) => lists.tracks.contains(&id),
            };
        }
        self.confirmed.get(&target).copied().unwrap_or(false)
    }

    /// O alvo está bloqueado aos olhos da UI (otimista).
    pub fn is_blocked(&self, target: BlockTarget) -> bool {
        self.known(target)
    }

    /// A faixa está bloqueada: o id dela ou qualquer artista dela
    /// (principal ou convidado) na lista.
    pub fn blocks_track(&self, track: &model::Track) -> bool {
        self.is_blocked(BlockTarget::Track(track.id))
            || track
                .artists
                .iter()
                .any(|artist| self.is_blocked(BlockTarget::Artist(artist.id)))
    }

    /// O ouvinte pediu um estado: o desejo aparece na hora. Devolve `true`
    /// quando a escrita deve sair agora; `false` quando uma já está em voo
    /// (a mais nova espera a resposta).
    pub fn want(&mut self, target: BlockTarget, blocked: bool) -> bool {
        self.writes += 1;
        self.wanted.insert(target, blocked);
        self.in_flight.insert(target)
    }

    /// Uma escrita respondeu. `ok` falso restaura o estado anterior (o
    /// desejo cai). Quando o ouvinte mudou de ideia durante a escrita,
    /// devolve o próximo desejo a enviar.
    pub fn written(&mut self, target: BlockTarget, sent: bool, ok: bool) -> Option<bool> {
        self.in_flight.remove(&target);
        if !ok {
            self.wanted.remove(&target);
            return None;
        }
        if let Some(lists) = &mut self.lists {
            match target {
                BlockTarget::Artist(id) => {
                    if sent {
                        lists.artists.push(id);
                        lists.artists.sort_by_key(|artist| artist.0);
                        lists.artists.dedup();
                    } else {
                        lists.artists.retain(|artist| *artist != id);
                    }
                }
                BlockTarget::Track(id) => {
                    if sent {
                        lists.tracks.push(id);
                        lists.tracks.sort_by_key(|track| track.0);
                        lists.tracks.dedup();
                    } else {
                        lists.tracks.retain(|track| *track != id);
                    }
                }
            }
        } else {
            self.confirmed.insert(target, sent);
        }
        match self.wanted.get(&target).copied() {
            Some(wanted) if wanted != sent => {
                self.in_flight.insert(target);
                Some(wanted)
            }
            _ => {
                self.wanted.remove(&target);
                None
            }
        }
    }

    /// O que o motor deve deixar de fora: as listas (ou as confirmações,
    /// sem lista) com os desejos otimistas por cima.
    pub fn for_queue(&self) -> BlockedSet {
        let mut tracks: HashSet<u64> = self
            .lists
            .as_ref()
            .map(|lists| lists.tracks.iter().map(|track| track.0).collect())
            .unwrap_or_default();
        let mut artists: HashSet<u64> = self
            .lists
            .as_ref()
            .map(|lists| lists.artists.iter().map(|artist| artist.0).collect())
            .unwrap_or_default();
        for (target, blocked) in &self.confirmed {
            if *blocked {
                insert_target(&mut tracks, &mut artists, *target);
            }
        }
        for (target, blocked) in &self.wanted {
            if *blocked {
                insert_target(&mut tracks, &mut artists, *target);
            } else {
                remove_target(&mut tracks, &mut artists, *target);
            }
        }
        BlockedSet { tracks, artists }
    }

    /// O que a UI mostra como bloqueado (otimista): a ordem das listas do
    /// TIDAL, com o que foi pedido aqui no fim. Um desbloqueio em voo já
    /// não aparece; recusado, volta ao lugar.
    pub fn listed(&self) -> model::BlockLists {
        let mut skipped = self.for_queue();
        let mut listed = model::BlockLists {
            artists: Vec::new(),
            tracks: Vec::new(),
        };
        if let Some(lists) = &self.lists {
            listed.artists.extend(
                lists
                    .artists
                    .iter()
                    .filter(|id| skipped.artists.remove(&id.0)),
            );
            listed.tracks.extend(
                lists
                    .tracks
                    .iter()
                    .filter(|id| skipped.tracks.remove(&id.0)),
            );
        }
        let mut artists: Vec<u64> = skipped.artists.into_iter().collect();
        let mut tracks: Vec<u64> = skipped.tracks.into_iter().collect();
        artists.sort_unstable();
        tracks.sort_unstable();
        listed.artists.extend(artists.into_iter().map(ArtistId));
        listed.tracks.extend(tracks.into_iter().map(TrackId));
        listed
    }

    /// Outra conta (ou logout): nada aqui é dela.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn insert_target(tracks: &mut HashSet<u64>, artists: &mut HashSet<u64>, target: BlockTarget) {
    match target {
        BlockTarget::Artist(id) => {
            artists.insert(id.0);
        }
        BlockTarget::Track(id) => {
            tracks.insert(id.0);
        }
    }
}

fn remove_target(tracks: &mut HashSet<u64>, artists: &mut HashSet<u64>, target: BlockTarget) {
    match target {
        BlockTarget::Artist(id) => {
            artists.remove(&id.0);
        }
        BlockTarget::Track(id) => {
            tracks.remove(&id.0);
        }
    }
}

/// (regra 14) "Allow explicit content" e "Allow AI content": o que a conta
/// escolheu NÃO tocar. É um predicado só disto — a disponibilidade e os
/// bloqueios são combinados por quem chama.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentFilter {
    /// Conteúdo explícito (E) permitido.
    pub explicit: bool,
    /// Conteúdo rotulado como feito com IA permitido.
    pub ai: bool,
}

impl Default for ContentFilter {
    /// Tudo permitido, como o TIDAL começa.
    fn default() -> Self {
        Self {
            explicit: true,
            ai: true,
        }
    }
}

impl ContentFilter {
    /// Os filtros das configurações.
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            explicit: settings.allow_explicit,
            ai: settings.allow_ai,
        }
    }

    /// Nada é barrado.
    pub fn allows_all(self) -> bool {
        self == Self::default()
    }

    /// A conta deixa esta faixa tocar?
    pub fn allows(self, track: &model::Track) -> bool {
        self.refusal(track).is_none()
    }

    /// A razão legível da recusa (a linha de aviso do player), quando há.
    pub fn refusal(self, track: &model::Track) -> Option<&'static str> {
        self.refusal_of(track.explicit, track.ai)
    }

    /// [`Self::refusal`] pelos rótulos (a cópia guardada não é uma faixa do
    /// catálogo).
    pub fn refusal_of(self, explicit: bool, ai: bool) -> Option<&'static str> {
        if !self.explicit && explicit {
            Some(messages::EXPLICIT_OFF.text())
        } else if !self.ai && ai {
            Some(messages::AI_OFF.text())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, artists: &[u64]) -> model::Track {
        model::Track {
            id: TrackId(id),
            title: format!("Track {id}"),
            version: None,
            duration_secs: 200,
            track_number: 1,
            volume_number: 1,
            explicit: false,
            ai: false,
            artists: artists
                .iter()
                .map(|id| model::ArtistRef {
                    id: ArtistId(*id),
                    name: format!("Artist {id}"),
                    picture: None,
                })
                .collect(),
            album: None,
            quality: None,
            streamable: true,
            isrc: None,
            date_added: None,
            added_by: None,
        }
    }

    fn lists(artists: &[u64], tracks: &[u64]) -> model::BlockLists {
        model::BlockLists {
            artists: artists.iter().copied().map(ArtistId).collect(),
            tracks: tracks.iter().copied().map(TrackId).collect(),
        }
    }

    /// A lista é lida UMA vez por sessão; uma falha espera 30 s e então é
    /// pedida de novo.
    #[test]
    fn lists_are_read_once_and_a_failure_retries_after_30s() {
        let mut blocks = Blocks::default();
        let now = Instant::now();
        assert!(blocks.start_loading(now));
        assert!(!blocks.start_loading(now), "já em voo");
        blocks.loaded(None, now);
        assert!(!blocks.list_loaded());
        assert!(!blocks.start_loading(now), "espera o retry");
        assert!(!blocks.start_loading(now + BLOCK_RETRY - Duration::from_secs(1)));
        assert!(blocks.start_loading(now + BLOCK_RETRY), "30 s depois, pede");
        blocks.loaded(Some(lists(&[7], &[3])), now + BLOCK_RETRY);
        assert!(blocks.list_loaded());
        assert!(
            !blocks.start_loading(now + BLOCK_RETRY * 2),
            "lida, não pede mais"
        );
        assert_eq!(blocks.for_queue().tracks, [3].into_iter().collect());
        assert_eq!(blocks.for_queue().artists, [7].into_iter().collect());
    }

    /// A releitura mantém o que se sabe enquanto viaja, e a resposta que
    /// cruzou com uma escrita é descartada (pode ser anterior a ela).
    #[test]
    fn a_refresh_that_crossed_a_write_is_discarded() {
        let mut blocks = Blocks::default();
        let now = Instant::now();
        blocks.loaded(Some(lists(&[], &[5])), now);
        assert!(blocks.start_refresh());
        assert!(!blocks.start_refresh(), "uma de cada vez");
        assert!(blocks.is_blocked(BlockTarget::Track(TrackId(5))));
        blocks.want(BlockTarget::Track(TrackId(9)), true);
        blocks.written(BlockTarget::Track(TrackId(9)), true, true);
        blocks.loaded(Some(lists(&[], &[5])), now);
        assert!(blocks.is_blocked(BlockTarget::Track(TrackId(9))));
        assert!(blocks.start_refresh());
        blocks.loaded(Some(lists(&[], &[7])), now);
        assert!(!blocks.is_blocked(BlockTarget::Track(TrackId(9))));
        assert!(blocks.is_blocked(BlockTarget::Track(TrackId(7))));
    }

    /// O desejo aparece na hora; a recusa restaura o estado e o rótulo.
    #[test]
    fn a_failed_write_restores_the_previous_state() {
        let mut blocks = Blocks::default();
        blocks.loaded(Some(lists(&[], &[5])), Instant::now());
        assert!(!blocks.is_blocked(BlockTarget::Track(TrackId(9))));
        assert!(
            blocks.want(BlockTarget::Track(TrackId(9)), true),
            "envia já"
        );
        assert!(
            blocks.is_blocked(BlockTarget::Track(TrackId(9))),
            "otimista"
        );
        assert!(blocks.for_queue().tracks.contains(&9), "a fila vê na hora");
        assert_eq!(
            blocks.written(BlockTarget::Track(TrackId(9)), true, false),
            None,
            "recusa: nada a reenviar"
        );
        assert!(
            !blocks.is_blocked(BlockTarget::Track(TrackId(9))),
            "o rótulo volta"
        );
        assert!(!blocks.for_queue().tracks.contains(&9));
        assert!(blocks.for_queue().tracks.contains(&5), "a lista fica");
    }

    /// Uma escrita por artista: um desejo mais novo espera a resposta da
    /// que está em voo e é devolvido para enviar.
    #[test]
    fn one_write_per_artist_and_a_newer_wish_queues_behind() {
        let mut blocks = Blocks::default();
        let artist = BlockTarget::Artist(ArtistId(7));
        assert!(blocks.want(artist, true));
        assert!(!blocks.want(artist, false), "a primeira ainda viaja");
        assert!(
            !blocks.is_blocked(artist),
            "o desejo mais novo (desbloquear) mostra já"
        );
        assert_eq!(blocks.written(artist, true, true), Some(false));
        assert!(!blocks.is_blocked(artist), "o segundo desejo vale");
        assert_eq!(blocks.written(artist, false, true), None);
        assert!(!blocks.for_queue().artists.contains(&7));
    }

    /// A faixa é bloqueada pelo id dela ou por QUALQUER artista
    /// (principal ou convidado).
    #[test]
    fn a_track_is_blocked_by_its_id_or_any_artist() {
        let mut blocks = Blocks::default();
        blocks.loaded(Some(lists(&[11], &[5])), Instant::now());
        assert!(blocks.blocks_track(&track(5, &[1])));
        assert!(blocks.blocks_track(&track(6, &[2, 11])));
        assert!(!blocks.blocks_track(&track(6, &[2, 3])));
    }

    /// Os filtros de conteúdo são um predicado só deles: explícito e IA
    /// separados, e tudo permitido por padrão.
    #[test]
    fn content_filter_allows_by_default_and_refuses_each_kind() {
        let mut song = track(1, &[]);
        let all = ContentFilter::default();
        assert!(all.allows(&song));
        song.explicit = true;
        assert!(all.allows(&song));
        let no_explicit = ContentFilter {
            explicit: false,
            ai: true,
        };
        assert!(!no_explicit.allows(&song));
        assert_eq!(
            no_explicit.refusal(&song),
            Some("explicit content is turned off")
        );
        song.explicit = false;
        song.ai = true;
        assert!(no_explicit.allows(&song), "IA continua permitida");
        let no_ai = ContentFilter {
            explicit: true,
            ai: false,
        };
        assert!(!no_ai.allows(&song));
        assert_eq!(no_ai.refusal(&song), Some("AI content is turned off"));
        song.explicit = true;
        let none = ContentFilter {
            explicit: false,
            ai: false,
        };
        assert!(!none.allows(&song));
    }
}
