//! A ordem de tocar: um contexto (álbum, playlist, mix…) na ordem dele,
//! as faixas que o ouvinte enfileirou à mão na frente, e o que toca
//! agora. Puro e sem threads — testável sozinho (porta da estrutura do
//! `TidalFast/tidal_engine/queue.rs`, egui-free, para os nossos tipos).
//!
//! A lei é a das 14 regras numeradas de `queue.md` (cada método cita a
//! sua): as enfileiradas tocam antes de o contexto seguir, um contexto
//! novo as mantém, o Clear remove só elas, e a faixa que começa sai da
//! fila — seja como começou.
//!
//! Os bloqueios (regra 13) não moram aqui: o modelo é puro e as decisões
//! recebem o conjunto vigente (`&BlockedSet`) — nada é removido, uma
//! faixa é passada na vez dela, e o lifting de um bloqueio a devolve.

use std::collections::{HashSet, VecDeque};

use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;

/// Faixa leve da fila: o que a UI mostra e os bloqueios precisam. O
/// manifesto NÃO mora aqui — resolve sob demanda pela costura
/// [`Resolver`][crate::source::Resolver] ao iniciar a faixa (ruling da
/// F4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// Id da faixa no TIDAL.
    pub id: u64,
    /// Título (a linha do painel mostra).
    pub title: String,
    /// Nomes dos artistas, como a UI mostra.
    pub artist: String,
    /// Duração declarada em segundos — base do agendamento da pré-carga.
    pub duration_secs: u32,
    /// ISRC da gravação (a dedupe por gravação da Task 2 usa).
    pub isrc: Option<String>,
    /// Ids dos artistas da faixa (principal e convidados) — é assim que
    /// os bloqueios de artista acertam (regra 13).
    pub artist_ids: Vec<u64>,
}

/// De onde vem a faixa tocando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A ordem do contexto (playlist, álbum, rádio…).
    Context,
    /// A fila manual (*Playing next*).
    Queued,
}

/// Onde um load começa no contexto.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// A primeira faixa da ordem — ou a primeira DESBLOQUEADA (regra 13).
    Beginning,
    /// A faixa nomeada (clica numa linha): toca mesmo bloqueada (regra
    /// 13) e casa por id.
    Track(Track),
    /// A ocorrência clicada de uma faixa listada duas vezes: começa NELA,
    /// não na primeira entrada (queue.md §39-41).
    Index(usize),
}

/// O que vem depois da faixa tocando.
#[derive(Clone, Debug, PartialEq)]
pub enum Advance {
    /// A próxima faixa, e de onde ela vem.
    Track(Track, Origin),
    /// O contexto acabou: pedir autoplay (a Task 2 semeia a rádio).
    NeedAutoplay,
}

/// Modo de repetição, como o TIDAL: nada, o contexto inteiro, a faixa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepeatMode {
    /// Sem repetição: o fim do contexto pede autoplay.
    #[default]
    Off,
    /// O contexto dá a volta (sem as bloqueadas — regra 13).
    Context,
    /// A faixa toca de novo — SÓ no fim natural (queue.md regra 3).
    Track,
}

/// Um retrato da fila para a UI (*Playing next* + *Next up*).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueueView {
    /// O contexto de onde a faixa toca ("Playing from").
    pub context_uri: String,
    /// A faixa tocando.
    pub current: Option<Track>,
    /// As faixas enfileiradas à mão, na ordem de tocar (*Playing next*).
    pub queued: Vec<Track>,
    /// A continuação do contexto, na ordem de tocar (*Next up*).
    pub next_up: Vec<Track>,
}

/// As listas de bloqueio do TIDAL (regra 13): uma faixa ou artista
/// bloqueado nunca toca DA FILA — as linhas das páginas ficam.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedSet {
    /// Ids das faixas bloqueadas ("Don't play this").
    pub tracks: HashSet<u64>,
    /// Ids dos artistas bloqueados (principal ou convidado).
    pub artists: HashSet<u64>,
}

impl BlockedSet {
    /// A faixa é bloqueada? O id dela na lista de faixas, ou qualquer
    /// artista dela (`artists_of` — principal ou convidado) na de
    /// artistas (regra 13).
    pub fn hit(&self, track: &Track, artists_of: &[u64]) -> bool {
        self.tracks.contains(&track.id)
            || artists_of
                .iter()
                .any(|artist| self.artists.contains(artist))
    }
}

/// O que o embaralhado já segurou. STUB da Task 1: conjunto simples por
/// id de faixa. A Task 2 troca pela dedupe por gravação — ISRC, senão
/// título normalizado + primeiro artista ± 2 s, `explicit`/`clean` como
/// uma só (queue.md §67-71) — no módulo `dedupe`.
#[derive(Clone, Debug, Default)]
struct Dedupe {
    seen: HashSet<u64>,
}

impl Dedupe {
    /// Admite a faixa; `false` quando o id já foi segurado.
    fn admit(&mut self, track: &Track) -> bool {
        self.seen.insert(track.id)
    }
}

/// Quantas faixas os Clears lembram para o re-add sem busca nova.
const CLEARED_KEPT: usize = 500;

/// A fila de reprodução: contexto + ordem + fila manual + o que toca.
///
/// A ordem de tocar é `order` (índices no `context`); `pos` é onde o
/// contexto chegou — a tocando quando veio do contexto, a última tocada
/// quando toca uma enfileirada. A fila manual (`queued`) sempre toca
/// antes de o contexto seguir (regra 1).
#[derive(Clone, Debug)]
pub struct Queue {
    /// De onde o contexto veio ("Playing from" nomeia).
    context_uri: Option<String>,
    /// O contexto na ordem dele.
    context: Vec<Track>,
    /// Índices no `context`, na ordem de tocar.
    order: Vec<usize>,
    /// Onde em `order` o contexto chegou (`None` antes da primeira).
    pos: Option<usize>,
    /// A fila manual (*Playing next*) — duplicatas mantidas (regra 2).
    queued: VecDeque<Track>,
    /// A faixa tocando e de onde ela veio.
    current: Option<(Track, Origin)>,
    shuffle: bool,
    repeat: RepeatMode,
    rng: StdRng,
    /// O que a ordem embaralhada já segurou (stub por id — Task 2).
    seen: Dedupe,
    /// O contexto é só a faixa que um load começou antes do resto
    /// chegar (queue.md §21-44): `Some` guarda o índice dela no
    /// contexto — Repeat all não dá a volta nela sozinha, e
    /// [`Queue::place`] a põe no lugar quando o resto chega.
    partial: Option<usize>,
    /// As faixas que os Clears tiraram, com os detalhes: re-adicionar
    /// depois de um Clear restaura sem busca nova (regra 7 + 8).
    cleared: VecDeque<Track>,
}

impl Default for Queue {
    fn default() -> Self {
        Self::with_rng(StdRng::from_os_rng())
    }
}

/// (regra 13) A faixa é bloqueada neste conjunto?
fn is_blocked(track: &Track, blocked: &BlockedSet) -> bool {
    blocked.hit(track, &track.artist_ids)
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Uma fila que embaralha de semente fixa (testes).
    pub fn seeded(seed: u64) -> Self {
        Self::with_rng(StdRng::seed_from_u64(seed))
    }

    fn with_rng(rng: StdRng) -> Self {
        Self {
            context_uri: None,
            context: Vec::new(),
            order: Vec::new(),
            pos: None,
            queued: VecDeque::new(),
            current: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            rng,
            seen: Dedupe::default(),
            partial: None,
            cleared: VecDeque::new(),
        }
    }

    /// O contexto de onde a faixa toca ("Playing from").
    pub fn context_uri(&self) -> Option<&str> {
        self.context_uri.as_deref()
    }

    /// A faixa tocando.
    pub fn current(&self) -> Option<&Track> {
        self.current.as_ref().map(|(track, _)| track)
    }

    /// De onde a faixa tocando veio.
    pub fn origin(&self) -> Option<Origin> {
        self.current.as_ref().map(|(_, origin)| *origin)
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    /// Troca o contexto e faz `start` a faixa tocando. A fila manual
    /// FICA (regra 6: um álbum que começa deixa as enfileiradas tocarem
    /// antes de ele seguir). Sem faixa nomeada o começo é a primeira
    /// DESBLOQUEADA (regra 13); nomeada toca mesmo bloqueada. `start`
    /// marca `partial` quando o contexto é só a faixa começada cedo — o
    /// resto ainda vem por [`Queue::place`] (queue.md §21-44). O modo
    /// de shuffle/repeat selecionado fica como está (queue.md §92-94).
    ///
    /// `None` quando o contexto está vazio (a fila manual continua).
    pub fn load(
        &mut self,
        context_uri: String,
        context: Vec<Track>,
        start: Start,
        blocked: &BlockedSet,
    ) -> Option<Track> {
        self.context_uri = Some(context_uri);
        self.context = context;
        self.partial = None;
        if self.context.is_empty() {
            self.order.clear();
            self.pos = None;
            self.current = None;
            return None;
        }
        let named = !matches!(start, Start::Beginning);
        let first = match start {
            Start::Beginning => None,
            // a nomeada casa por id; fora do contexto, a primeira
            Start::Track(track) => Some(
                self.context
                    .iter()
                    .position(|candidate| candidate.id == track.id)
                    .unwrap_or(0),
            ),
            Start::Index(index) => Some(index.min(self.context.len() - 1)),
        };
        self.order = self.play_order(first);
        let mut pos = if self.shuffle { 0 } else { first.unwrap_or(0) };
        // (regra 13) sem faixa nomeada, começa na primeira desbloqueada
        if !named
            && let Some(at) = (pos..self.order.len())
                .find(|at| !is_blocked(&self.context[self.order[*at]], blocked))
        {
            pos = at;
        }
        self.pos = Some(pos);
        // (queue.md §21-44) o contexto é só a faixa que o load começou
        // antes do resto chegar: `place` a põe no lugar quando ele vier —
        // Repeat all não dá a volta nela sozinha (§38-39).
        if named && self.context.len() == 1 {
            self.partial = Some(self.order[pos]);
        }
        let track = self.context[self.order[pos]].clone();
        self.begin(track.clone(), Origin::Context);
        Some(track)
    }

    /// As páginas seguintes do contexto juntam DEPOIS das que já há, na
    /// ordem delas — a ordem tocada não muda e nada do que já passou
    /// volta (queue.md §28-30; o intercalar de páginas no shuffle é a
    /// Task 2). `false` quando não havia contexto ou nada veio.
    pub fn extend_context(&mut self, tracks: Vec<Track>) -> bool {
        if tracks.is_empty() || self.context.is_empty() {
            return false;
        }
        let first = self.context.len();
        self.context.extend(tracks);
        self.order.extend(first..self.context.len());
        true
    }

    /// A faixa que um load começou cedo assume o lugar clicado quando o
    /// contexto de verdade chega (queue.md §21-44): em `at`, a linha
    /// clicada — a ocorrência certa quando a faixa está listada duas
    /// vezes; sem `at`, a primeira ocorrência, como um load por faixa;
    /// um contexto sem ela a põe na frente. Desligado (`false`), nada
    /// muda, quando a tocando não é essa faixa.
    pub fn place(&mut self, tracks: Vec<Track>, id: u64, at: Option<usize>) -> bool {
        self.partial = None;
        let started = self
            .pos
            .and_then(|pos| self.order.get(pos))
            .map(|index| self.context[*index].clone());
        let Some(started) = started.filter(|started| started.id == id) else {
            return false;
        };
        let mut tracks = tracks;
        // a linha clicada é a ocorrência certa; sem ela, a primeira
        let named = at.filter(|at| tracks.get(*at).is_some_and(|track| track.id == id));
        let at = match named.or_else(|| tracks.iter().position(|track| track.id == id)) {
            Some(at) => at,
            None => {
                tracks.insert(0, started);
                0
            }
        };
        self.context = tracks;
        self.order = self.play_order(Some(at));
        self.pos = Some(if self.shuffle { 0 } else { at });
        true
    }

    /// Anda para o que toca depois da atual (regra 3: a linha da faixa
    /// que começa sai da fila, seja como começou). `ended` é um fim
    /// NATURAL, onde Repeat track replaya a MESMA faixa — Next manual
    /// sempre segue. Depois: a fila manual (regra 3, uma bloqueada sai
    /// também — regra 13); senão a próxima posição da ordem, pulando as
    /// bloqueadas; Repeat all dá a volta (sem `partial` — §38-39);
    /// exaure, `NeedAutoplay` (regra 13: um contexto sem nada de
    /// desbloqueado pede autoplay, não laço).
    pub fn advance(&mut self, ended: bool, blocked: &BlockedSet) -> Advance {
        // fim natural com Repeat track: a MESMA de novo (a origem dela)
        if ended
            && self.repeat == RepeatMode::Track
            && let Some((track, origin)) = &self.current
        {
            return Advance::Track(track.clone(), *origin);
        }
        // (regra 3) a fila manual primeiro, seja como a atual saiu; uma
        // bloqueada sai junto (regra 13) e a seguinte toca
        while let Some(track) = self.queued.pop_front() {
            if is_blocked(&track, blocked) {
                continue;
            }
            self.begin(track.clone(), Origin::Queued);
            return Advance::Track(track, Origin::Queued);
        }
        let Some((next, wraps)) = self.next_position(blocked) else {
            return Advance::NeedAutoplay;
        };
        let next = if wraps {
            // Repeat all dá a volta na própria ordem, pulando bloqueadas
            // (regra 13; a volta reembaralhada é a Task 2)
            (0..self.order.len())
                .find(|at| !is_blocked(&self.context[self.order[*at]], blocked))
                .unwrap_or(0)
        } else {
            next
        };
        self.pos = Some(next);
        let track = self.context[self.order[next]].clone();
        self.begin(track.clone(), Origin::Context);
        Advance::Track(track, Origin::Context)
    }

    /// O que `advance(true)` daria, sem andar (o alvo da pré-carga).
    pub fn peek(&self, blocked: &BlockedSet) -> Advance {
        if self.repeat == RepeatMode::Track
            && let Some((track, origin)) = &self.current
        {
            return Advance::Track(track.clone(), *origin);
        }
        if let Some(track) = self.queued.iter().find(|track| !is_blocked(track, blocked)) {
            return Advance::Track(track.clone(), Origin::Queued);
        }
        match self.next_position(blocked) {
            Some((at, _)) => Advance::Track(self.context[self.order[at]].clone(), Origin::Context),
            None => Advance::NeedAutoplay,
        }
    }

    /// Volta uma faixa. De uma enfileirada, para a do contexto antes
    /// dela; senão `pos − 1`; Repeat all dá a volta — a menos que o
    /// contexto seja só a faixa começada cedo (`partial`, §38-39).
    /// `None`: nada antes — quem chamou recomeça a faixa tocando.
    pub fn previous(&mut self) -> Option<(Track, Origin)> {
        let origin = self.origin()?;
        let pos = match (origin, self.pos) {
            // uma enfileirada volta para a do contexto antes dela
            (Origin::Queued, Some(pos)) => pos,
            (Origin::Queued, None) => return None,
            (Origin::Context, Some(pos)) if pos > 0 => pos - 1,
            (Origin::Context, Some(_))
                if self.repeat == RepeatMode::Context && self.partial.is_none() =>
            {
                self.order.len().checked_sub(1)?
            }
            (Origin::Context, _) => return None,
        };
        self.pos = Some(pos);
        let track = self.context[self.order[pos]].clone();
        self.begin(track.clone(), Origin::Context);
        Some((track, Origin::Context))
    }

    /// Enfileira uma faixa à mão DEPOIS das que já estão na fila manual
    /// (regra 2: duplicatas mantidas — enfileirar a mesma duas vezes a
    /// toca duas vezes).
    pub fn add(&mut self, track: Track) {
        self.queued.push_back(track);
    }

    /// Tira da ordem UMA ocorrência futura da faixa (regra 11: o X de
    /// uma linha de *Next up* — só esta passada do contexto a deixa
    /// fora; as outras cópias ficam). `occurrence` conta as linhas com
    /// esse id na ordem em que o painel as lista, de 0; as da volta do
    /// Repeat all contam depois das demais. `false` quando não há.
    pub fn skip_context(&mut self, id: u64, occurrence: usize) -> bool {
        let after = self.pos.map_or(0, |pos| pos + 1);
        let mut seen = 0;
        let mut found = None;
        for at in after..self.order.len() {
            if self.context[self.order[at]].id == id {
                if seen == occurrence {
                    found = Some(at);
                    break;
                }
                seen += 1;
            }
        }
        // as linhas da volta do Repeat all contam depois das demais
        if found.is_none() && self.repeat == RepeatMode::Context {
            for at in 0..after.min(self.order.len()) {
                if self.context[self.order[at]].id == id {
                    if seen == occurrence {
                        found = Some(at);
                        break;
                    }
                    seen += 1;
                }
            }
        }
        let Some(at) = found else {
            return false;
        };
        self.order.remove(at);
        // a remoção antes/at da posição anda `pos` junto, para o
        // próximo passo continuar alinhado
        if self.pos.is_some_and(|pos| at <= pos) {
            self.pos = self.pos.and_then(|pos| pos.checked_sub(1));
        }
        true
    }

    /// Esvazia SÓ a fila manual (regra 7: o contexto segue embaixo),
    /// guardando as faixas para um re-add sem busca nova (regra 8).
    pub fn clear_queued(&mut self) {
        for track in std::mem::take(&mut self.queued) {
            self.cleared.retain(|kept| kept.id != track.id);
            self.cleared.push_back(track);
        }
        while self.cleared.len() > CLEARED_KEPT {
            self.cleared.pop_front();
        }
    }

    /// Liga o shuffle com uma ordem nova — a tocando fica e LIDERA a
    /// ordem (regra 8: a mudança aparece na hora) — ou desliga e volta
    /// à ordem do contexto. (O Fisher-Yates das páginas e a memória de
    /// recentes são a Task 2; aqui um reembaralhar simples, cada id uma
    /// vez.)
    pub fn set_shuffle(&mut self, shuffle: bool) {
        if self.shuffle == shuffle {
            return;
        }
        self.shuffle = shuffle;
        // a tocando fica e LIDERA a ordem nova (regra 8)
        let anchor = self.pos.and_then(|pos| self.order.get(pos).copied());
        self.order = self.play_order(anchor);
        self.pos = match (shuffle, anchor) {
            (_, None) => None,
            (true, Some(_)) => Some(0),
            (false, Some(anchor)) => Some(anchor),
        };
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    /// Tira da ordem a próxima ocorrência futura de `id` — a pré-carga
    /// descobriu que ela não toca (recusa definitiva): a linha sai como
    /// se tivesse começado (regra 3), primeiro da fila manual, senão do
    /// contexto.
    pub(crate) fn skip_upcoming(&mut self, id: u64) -> bool {
        if let Some(at) = self.queued.iter().position(|track| track.id == id) {
            self.queued.remove(at);
            return true;
        }
        self.skip_context(id, 0)
    }

    /// (regra 8) Os detalhes que a fila já tem da faixa: uma cópia na
    /// fila manual, uma tirada por um Clear (o painel reordena limpando
    /// e re-adicionando — re-adicionar restaura sem busca nova), a
    /// tocando, ou a do contexto.
    pub fn known(&self, id: u64) -> Option<Track> {
        self.queued
            .iter()
            .chain(self.cleared.iter().rev())
            .chain(self.current.as_ref().map(|(track, _)| track))
            .chain(&self.context)
            .find(|track| track.id == id)
            .cloned()
    }

    /// O retrato da fila para a UI: fila manual e *Next up* na ordem de
    /// tocar, SEM as bloqueadas (regra 13: o painel as omite — as
    /// páginas é que as mantêm); Repeat all acrescenta as linhas da
    /// volta no fim de *Next up*.
    pub fn view(&self, limit: usize, blocked: &BlockedSet) -> QueueView {
        let after = self.pos.map_or(0, |pos| pos + 1);
        // (regra 1) o painel mostra a ordem de tocar; (regra 13) sem as
        // bloqueadas — as páginas é que as mantêm
        let mut next_up: Vec<Track> = self
            .order
            .iter()
            .skip(after)
            .map(|index| &self.context[*index])
            .filter(|track| !is_blocked(track, blocked))
            .take(limit)
            .cloned()
            .collect();
        // Repeat all: as linhas da volta vêm depois, no espaço que sobra
        if self.repeat == RepeatMode::Context {
            let room = limit.saturating_sub(next_up.len());
            next_up.extend(
                self.order
                    .iter()
                    .take(after)
                    .map(|index| &self.context[*index])
                    .filter(|track| !is_blocked(track, blocked))
                    .take(room.min(after))
                    .cloned(),
            );
        }
        QueueView {
            context_uri: self.context_uri.clone().unwrap_or_default(),
            current: self.current.as_ref().map(|(track, _)| track.clone()),
            queued: self
                .queued
                .iter()
                .filter(|track| !is_blocked(track, blocked))
                .cloned()
                .collect(),
            next_up,
        }
    }

    /// A ordem de tocar o contexto: a identidade sem shuffle; com
    /// shuffle, `first` (quando dado) na frente e o resto reembaralhado
    /// — cada id uma vez (stub da Task 1; por gravação é a Task 2).
    fn play_order(&mut self, first: Option<usize>) -> Vec<usize> {
        self.seen = Dedupe::default();
        if !self.shuffle {
            // a ordem do contexto, duplicatas incluídas (a linha clicada
            // de uma duplicata começa NELA — queue.md §39-41)
            return (0..self.context.len()).collect();
        }
        if let Some(first) = first {
            self.seen.admit(&self.context[first]);
        }
        // cada id uma vez (stub da Task 1; por gravação é a Task 2)
        let mut songs: Vec<usize> = (0..self.context.len())
            .filter(|index| Some(*index) != first)
            .filter(|index| self.seen.admit(&self.context[*index]))
            .collect();
        songs.shuffle(&mut self.rng);
        let mut order = Vec::with_capacity(songs.len() + usize::from(first.is_some()));
        order.extend(first);
        order.extend(songs);
        order
    }

    /// A próxima posição da ordem depois da atual, pulando bloqueadas
    /// (regra 13); Repeat all dá a volta no próprio `order` (a volta
    /// reembaralhada é a Task 2), a menos que `partial` (§38-39).
    /// `Some((posição, volta?))`.
    fn next_position(&self, blocked: &BlockedSet) -> Option<(usize, bool)> {
        let start = self.pos.map_or(0, |pos| pos + 1);
        // (regra 13) a próxima posição, pulando as bloqueadas
        if let Some(at) = (start..self.order.len())
            .find(|at| !is_blocked(&self.context[self.order[*at]], blocked))
        {
            return Some((at, false));
        }
        // Repeat all dá a volta no próprio `order` — a menos que o
        // contexto seja só a faixa começada cedo (§38-39); um contexto
        // sem nada de desbloqueado não laço (regra 13: autoplay)
        if self.repeat == RepeatMode::Context
            && self.partial.is_none()
            && !self.order.is_empty()
            && let Some(at) = self
                .order
                .iter()
                .position(|index| !is_blocked(&self.context[*index], blocked))
        {
            return Some((at, true));
        }
        None
    }

    /// Marca a faixa tocando (o modelo lembra; a memória de recentes é
    /// a Task 2).
    fn begin(&mut self, track: Track, origin: Origin) {
        self.current = Some((track, origin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Faixa de teste: id é a identidade (duplicatas distinguem por
    /// `Start::Index`/`place` com `at`).
    fn track(id: u64) -> Track {
        Track {
            id,
            title: format!("Song {id}"),
            artist: "Artista".into(),
            duration_secs: 180,
            isrc: None,
            artist_ids: Vec::new(),
        }
    }

    /// Álbum de `count` faixas.
    fn album(count: u64) -> Vec<Track> {
        (1..=count).map(track).collect()
    }

    /// Faixa `id` dos artistas `artists` (para os bloqueios de artista).
    fn by(id: u64, artists: &[u64]) -> Track {
        Track {
            artist_ids: artists.to_vec(),
            ..track(id)
        }
    }

    /// Bloqueios: faixas e artistas por id.
    fn blocking(tracks: &[u64], artists: &[u64]) -> BlockedSet {
        BlockedSet {
            tracks: tracks.iter().copied().collect(),
            artists: artists.iter().copied().collect(),
        }
    }

    /// Os ids, na ordem dada.
    fn ids(tracks: &[Track]) -> Vec<u64> {
        tracks.iter().map(|track| track.id).collect()
    }

    /// Sem bloqueio nenhum.
    fn unblocked() -> BlockedSet {
        BlockedSet::default()
    }

    #[test]
    fn page_merges_in_order() {
        let mut queue = Queue::seeded(7);
        let first = queue.load(
            "tidal:playlist:1".into(),
            album(2),
            Start::Beginning,
            &unblocked(),
        );
        assert_eq!(first, Some(track(1)));
        assert!(queue.extend_context(vec![track(3), track(4)]));
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), vec![2, 3, 4], "as novas entram depois");
        // a ordem toca na sequência e o contexto exaure
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(2), Origin::Context)
        );
        assert_eq!(
            queue.advance(false, &unblocked()),
            Advance::Track(track(3), Origin::Context)
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(4), Origin::Context)
        );
        assert_eq!(queue.advance(true, &unblocked()), Advance::NeedAutoplay);
        // sem contexto não há com que juntar; página vazia não junta
        let mut fresh = Queue::seeded(7);
        assert!(!fresh.extend_context(album(3)), "sem contexto não junta");
        let mut queue = Queue::seeded(7);
        queue.load(
            "tidal:playlist:2".into(),
            album(1),
            Start::Beginning,
            &unblocked(),
        );
        assert!(!queue.extend_context(Vec::new()), "página vazia não junta");
    }

    /// (queue.md §21-44) A faixa que um load começou sozinha assume o
    /// lugar clicado quando o contexto chega: sem `at`, a primeira
    /// ocorrência; com `at`, a ocorrência clicada (duplicata começa
    /// NELA); um contexto sem ela a põe na frente. Nada muda quando a
    /// tocando não é essa faixa.
    #[test]
    fn place_puts_the_early_started_row_in_its_clicked_place() {
        let mut queue = Queue::seeded(7);
        queue.load(
            "tidal:playlist:e2".into(),
            vec![track(5)],
            Start::Track(track(5)),
            &unblocked(),
        );
        assert_eq!(queue.current(), Some(&track(5)));
        assert!(!queue.place(album(8), 6, None), "a tocando não é a 6");
        assert!(queue.place(album(8), 5, None));
        let view = queue.view(100, &unblocked());
        assert_eq!(view.current, Some(track(5)));
        assert_eq!(ids(&view.next_up), vec![6, 7, 8], "segue do lugar dela");
        assert_eq!(queue.previous(), Some((track(4), Origin::Context)));
        // duplicata: o lugar clicado (`at`) é a ocorrência que vale
        let mut queue = Queue::seeded(7);
        queue.load(
            "tidal:playlist:e3".into(),
            vec![track(5)],
            Start::Track(track(5)),
            &unblocked(),
        );
        let twice = vec![track(1), track(5), track(2), track(5), track(7)];
        assert!(queue.place(twice, 5, Some(3)), "a linha clicada é a 4ª");
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), vec![7], "segue da clicada");
        assert_eq!(
            queue.previous(),
            Some((track(2), Origin::Context)),
            "a de cima é da linha clicada"
        );
        // um contexto que não a tem a põe na frente
        let mut queue = Queue::seeded(7);
        queue.load(
            "tidal:playlist:e4".into(),
            vec![track(9)],
            Start::Track(track(9)),
            &unblocked(),
        );
        assert!(queue.place(album(2), 9, None));
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), vec![1, 2]);
    }

    /// (queue.md §38-39) O contexto é só a faixa que o load começou
    /// (`partial`): Repeat all não dá a volta nela sozinha — e dá
    /// assim que `place` põe o resto no lugar.
    #[test]
    fn repeat_all_does_not_wrap_a_partial_context() {
        let mut queue = Queue::seeded(4);
        queue.set_repeat(RepeatMode::Context);
        queue.load(
            "tidal:playlist:x".into(),
            vec![track(5)],
            Start::Track(track(5)),
            &unblocked(),
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::NeedAutoplay,
            "não dá a volta na faixa sozinha"
        );
        assert!(queue.place(album(8), 5, None));
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(6), Origin::Context),
            "o resto chegou: segue"
        );
    }

    /// (regra 11) O X de uma linha de *Next up* tira UMA ocorrência
    /// futura — a ocorrência nomeia qual, quando há duplicata; a volta
    /// do Repeat all conta depois das demais; a tocando não sai.
    #[test]
    fn skip_context_takes_one_upcoming_occurrence() {
        let mut queue = Queue::seeded(1);
        queue.load(
            "tidal:playlist:s".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        assert!(queue.skip_context(3, 0), "uma ocorrência futura sai");
        assert!(!queue.skip_context(3, 0), "já saiu");
        assert!(!queue.skip_context(1, 0), "a tocando não é futura");
        assert!(!queue.skip_context(99, 0), "fora do contexto");
        assert_eq!(ids(&queue.view(10, &unblocked()).next_up), vec![2, 4, 5]);
        // duplicata: a ocorrência nomeia qual
        let mut queue = Queue::seeded(1);
        queue.load(
            "tidal:playlist:t".into(),
            vec![track(1), track(2), track(3), track(2), track(4)],
            Start::Beginning,
            &unblocked(),
        );
        assert!(queue.skip_context(2, 1), "a segunda ocorrência");
        assert_eq!(ids(&queue.view(10, &unblocked()).next_up), vec![2, 3, 4]);
        assert!(!queue.skip_context(2, 1), "só sobrou uma");
        // Repeat all: as linhas da volta contam depois das demais
        let mut queue = Queue::seeded(1);
        queue.load(
            "tidal:playlist:u".into(),
            album(4),
            Start::Beginning,
            &unblocked(),
        );
        queue.set_repeat(RepeatMode::Context);
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(2), Origin::Context)
        );
        assert!(queue.skip_context(2, 0), "a linha da volta sai");
        assert_eq!(ids(&queue.view(10, &unblocked()).next_up), vec![3, 4, 1]);
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(3), Origin::Context),
            "a seguinte não andou de lugar"
        );
    }

    /// (regra 13) Bloqueadas são PASSADAS na vez delas e o painel as
    /// omite — da fila manual também (regra 3) — mas nada é removido: um
    /// bloqueio por artista acerta convidado, e sem o bloqueio a faixa
    /// volta a tocar.
    #[test]
    fn blocked_are_passed_over_and_omitted_but_not_removed() {
        let blocked = blocking(&[2], &[7]);
        let mut queue = Queue::seeded(3);
        queue.load(
            "tidal:album:b".into(),
            vec![by(1, &[1]), by(2, &[2]), by(3, &[1]), by(4, &[5, 7])],
            Start::Beginning,
            &blocked,
        );
        let view = queue.view(10, &blocked);
        assert_eq!(
            ids(&view.next_up),
            vec![3],
            "a bloqueada e a do artista bloqueado saem do painel"
        );
        // a enfileirada bloqueada sai junto (regra 3); a seguinte toca
        queue.add(by(9, &[7]));
        queue.add(track(10));
        assert_eq!(
            queue.advance(true, &blocked),
            Advance::Track(track(10), Origin::Queued),
            "a enfileirada bloqueada é passada, a seguinte toca"
        );
        assert_eq!(
            queue.advance(true, &blocked),
            Advance::Track(by(3, &[1]), Origin::Context),
            "a bloqueada do contexto é pulada na vez dela"
        );
        // nada saiu do contexto: voltar alcança a 2
        assert_eq!(
            queue.previous(),
            Some((by(2, &[2]), Origin::Context)),
            "o bloqueio não remove — Previous alcança"
        );
        // e sem o bloqueio a 3 seria o alvo da pré-carga... o peek pula
        let mut queue = Queue::seeded(3);
        queue.load("tidal:album:c".into(), album(3), Start::Beginning, &blocked);
        assert_eq!(
            queue.peek(&blocked),
            Advance::Track(track(3), Origin::Context),
            "o peek pula a bloqueada"
        );
    }

    /// (regra 13) A faixa NOMEADA num começo toca mesmo bloqueada.
    #[test]
    fn named_start_plays_even_when_blocked() {
        let blocked = blocking(&[1], &[]);
        let mut queue = Queue::seeded(3);
        let first = queue.load(
            "tidal:album:n".into(),
            vec![track(1), track(2)],
            Start::Track(track(1)),
            &blocked,
        );
        assert_eq!(first, Some(track(1)), "nomeada toca mesmo bloqueada");
        assert_eq!(
            queue.advance(false, &blocked),
            Advance::Track(track(2), Origin::Context),
            "a seguinte é a desbloqueada"
        );
    }

    /// (regra 13) Repeat all dá a volta sem as bloqueadas; um contexto
    /// só de bloqueadas pede autoplay, não laço.
    #[test]
    fn repeat_all_skips_blocked_and_needs_autoplay_when_all_blocked() {
        let blocked = blocking(&[], &[2]);
        let mut queue = Queue::seeded(3);
        queue.set_repeat(RepeatMode::Context);
        queue.load(
            "tidal:album:r".into(),
            vec![by(1, &[1]), by(2, &[2]), by(3, &[1])],
            Start::Beginning,
            &blocked,
        );
        assert_eq!(
            queue.advance(true, &blocked),
            Advance::Track(by(3, &[1]), Origin::Context)
        );
        assert_eq!(
            queue.advance(true, &blocked),
            Advance::Track(by(1, &[1]), Origin::Context),
            "a volta pula a bloqueada"
        );
        let all_blocked = blocking(&[], &[1, 2]);
        assert_eq!(
            queue.advance(true, &all_blocked),
            Advance::NeedAutoplay,
            "tudo bloqueado pede autoplay, não laço"
        );
    }

    /// (regra 8) O shuffle muda a ordem NA HORA: a tocando fica e
    /// lidera; cada id uma vez (stub por id); desligar volta à ordem do
    /// contexto, tocando de onde está.
    #[test]
    fn shuffle_leads_with_the_playing_song_and_unshuffles_back() {
        let mut queue = Queue::seeded(3);
        queue.load(
            "tidal:album:1".into(),
            album(20),
            Start::Beginning,
            &unblocked(),
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(2), Origin::Context)
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(3), Origin::Context)
        );
        queue.set_shuffle(true);
        assert_eq!(queue.current(), Some(&track(3)), "a tocando lidera");
        let view = queue.view(100, &unblocked());
        assert_eq!(view.next_up.len(), 19, "o resto segue atrás");
        assert!(!ids(&view.next_up).contains(&3));
        let mut once = ids(&view.next_up);
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), 19, "cada id uma vez no embaralhado");
        queue.set_shuffle(false);
        let view = queue.view(100, &unblocked());
        assert_eq!(
            ids(&view.next_up),
            (4..=20).collect::<Vec<_>>(),
            "desligar volta ao álbum"
        );
    }

    /// O embaralhado segura cada ID uma vez (stub da Task 1: por id; a
    /// dedupe por gravação — ISRC/título ± 2 s — é a Task 2).
    #[test]
    fn shuffle_holds_each_track_id_once() {
        let mut queue = Queue::seeded(5);
        queue.set_shuffle(true);
        queue.load(
            "tidal:playlist:d".into(),
            vec![track(1), track(2), track(1), track(3)],
            Start::Beginning,
            &unblocked(),
        );
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up).len(), 2, "o id repetido entra uma vez");
        let mut played = vec![queue.current().expect("tocando").id];
        while let Advance::Track(track, _) = queue.advance(true, &unblocked()) {
            played.push(track.id);
        }
        played.sort_unstable();
        played.dedup();
        assert_eq!(played, vec![1, 2, 3], "cada id toca e o contexto exaure");
    }

    /// (regra 7 + 8) O Clear guarda as faixas que tirou: re-adicionar
    /// restaura os detalhes sem busca nova.
    #[test]
    fn clear_stashes_the_songs_for_readding() {
        let mut queue = Queue::seeded(1);
        queue.load(
            "tidal:album:c".into(),
            album(1),
            Start::Beginning,
            &unblocked(),
        );
        queue.add(track(9));
        queue.add(track(10));
        queue.clear_queued();
        assert!(queue.view(10, &unblocked()).queued.is_empty());
        assert_eq!(
            queue.known(9),
            Some(track(9)),
            "o Clear guardou para o re-add"
        );
        assert_eq!(queue.known(10), Some(track(10)));
        queue.add(track(9));
        assert_eq!(
            queue.view(10, &unblocked()).queued,
            vec![track(9)],
            "re-adicionar pega os detalhes de volta"
        );
    }

    /// De uma faixa enfileirada, Previous volta para a do contexto
    /// antes dela; no contexto, um passo para trás.
    #[test]
    fn previous_from_a_queued_song_goes_back_to_the_context() {
        let mut queue = Queue::seeded(2);
        queue.load(
            "tidal:album:p".into(),
            album(3),
            Start::Beginning,
            &unblocked(),
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(2), Origin::Context)
        );
        queue.add(track(9));
        assert_eq!(
            queue.advance(false, &unblocked()),
            Advance::Track(track(9), Origin::Queued)
        );
        assert_eq!(
            queue.previous(),
            Some((track(2), Origin::Context)),
            "da fila manual, a do contexto antes dela"
        );
        assert_eq!(
            queue.previous(),
            Some((track(1), Origin::Context)),
            "no contexto, um passo para trás"
        );
        assert_eq!(queue.previous(), None, "nada antes: quem chamou recomeça");
    }
}
