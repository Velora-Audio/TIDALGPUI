//! A ordem de tocar: um contexto (álbum, playlist, mix…) na ordem dele,
//! as faixas que o ouvinte enfileirou à mão na frente, e o que toca
//! agora. Puro e sem threads — testável sozinho (estrutura sem egui,
//! para os nossos tipos).
//!
//! A lei é a das 14 regras numeradas de `queue.md` (cada método cita a
//! sua): as enfileiradas tocam antes de o contexto seguir, um contexto
//! novo as mantém, o Clear remove só elas, e a faixa que começa sai da
//! fila — seja como começou. No shuffle (§67-77): cada GRAVAÇÃO uma vez
//! (id, senão ISRC, senão título+artista ± 2 s — `dedupe`), as tocadas
//! ultimamente por último e lembradas entre execuções (`recent`), a
//! volta do Repeat all sem abrir com as últimas 50, e o autoplay na
//! exaustão.
//!
//! Os bloqueios (regra 13) não moram aqui: o modelo é puro e as decisões
//! recebem o conjunto vigente (`&BlockedSet`) — nada é removido, uma
//! faixa é passada na vez dela, e o lifting de um bloqueio a devolve.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use rand::Rng;
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::dedupe::Dedupe;
use crate::recent::{self, Avoid, Recent};

/// Faixa leve da fila: o que a UI mostra e os bloqueios precisam. O
/// manifesto NÃO mora aqui — resolve sob demanda pela costura
/// [`Resolver`][crate::source::Resolver] ao iniciar a faixa (ruling da
/// F4). Serialize/Deserialize: entra no retrato da sessão que o app
/// persiste (regra 9).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

/// De onde vem a faixa tocando. Faz parte da sessão salva (regra 9):
/// uma faixa da fila manual na barra volta como fila manual.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Quantas das primeiras linhas de `next_up` são da rodada atual:
    /// com Repeat all, as linhas da volta vêm depois delas e não se
    /// reordenam (o motor as recusa) — o painel só arrasta estas.
    pub next_up_current: usize,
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

/// Uma rodada de Repeat all embaralhada não começa com as faixas em
/// que a anterior terminou: até tantas (queue.md §75-76).
const NO_REPEAT_WINDOW: usize = 50;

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
    /// O que a ordem embaralhada já segurou, por gravação (queue.md
    /// §67-71: id, senão ISRC, senão título+artista ± 2 s).
    seen: Dedupe,
    /// O contexto é a continuação do autoplay (uma estação, não o que
    /// foi carregado): páginas não se juntam, "Playing from" nomeia a
    /// rádio e as tocadas não sujam a memória por contexto.
    autoplay: bool,
    /// Tocadas ultimamente, mantidas no fim da ordem embaralhada
    /// (queue.md §74-75).
    avoid: Avoid,
    /// Onde, em `order`, as recentes começam.
    recent_from: usize,
    /// A próxima rodada de um Repeat all embaralhado, pronta quando a
    /// última faixa desta começa a tocar — o que pré-carrega é o que
    /// toca (peek/advance/view tiram daqui; queue.md §75-76).
    next_round: Option<Vec<usize>>,
    /// A memória das tocadas, persistida entre execuções (queue.md
    /// §71-73).
    recent: Recent,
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

/// (regra 9) Um índice da lista salva que a ordem ainda segura: tirar é
/// uma vez só (o mapa entrega a posição e a esvazia); o que a ordem não
/// tem (o contexto mudou) ou já foi tomado fica fora — como um uri
/// desconhecido.
fn take_saved(
    indices: &[usize],
    slot_of: &mut HashMap<usize, usize>,
    used: &mut [bool],
) -> Vec<usize> {
    let mut taken = Vec::new();
    for &index in indices {
        if slot_of.remove(&index).is_none() || used.get(index).copied().unwrap_or(true) {
            continue;
        }
        used[index] = true;
        taken.push(index);
    }
    taken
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
            autoplay: false,
            avoid: Avoid::default(),
            recent_from: 0,
            next_round: None,
            recent: Recent::default(),
            partial: None,
            cleared: VecDeque::new(),
        }
    }

    /// A fila lembra o que tocou em `path` (entre execuções): o
    /// `recent_plays.json` do dir de state, ids+ISRCs apenas (queue.md
    /// §71-73). Sem chamada (testes), a memória vive só em RAM.
    pub fn remember_in(&mut self, path: PathBuf) {
        self.recent = Recent::at(path);
    }

    /// Grava a memória das recentes AGORA (no fim da sessão), sem
    /// esperar o debounce de 3 s.
    pub fn flush_recent(&self) {
        self.recent.flush();
    }

    /// O contexto é uma estação do autoplay?
    pub fn is_autoplay(&self) -> bool {
        self.autoplay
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

    /// (regra 9) A ordem de tocar inteira — índices no contexto, as
    /// tocadas ANTES da que toca: é o retrato exato que a sessão salva
    /// e [`Queue::follow_order`] reconstitui.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// (regra 9) Onde em [`Queue::order`] a fila chegou — a que toca.
    pub fn pos(&self) -> Option<usize> {
        self.pos
    }

    /// A fila manual como está, duplicatas mantidas (o retrato da UI
    /// filtra as bloqueadas — regra 13; a sessão guarda as verdadeiras).
    pub fn queued(&self) -> Vec<Track> {
        self.queued.iter().cloned().collect()
    }

    /// (§21-44) O contexto é só a faixa que um load começou cedo? O
    /// resto vem por [`Queue::place`].
    pub fn is_partial(&self) -> bool {
        self.partial.is_some()
    }

    /// (regra 9) O nome do contexto antes do resto dele chegar: a sessão
    /// restaurada nomeia "Playing from" desde o começo, com a barra já
    /// na faixa salva.
    pub fn set_context_uri(&mut self, context_uri: Option<String>) {
        self.context_uri = context_uri;
    }

    /// O contexto é uma estação do autoplay? (Uma sessão de rádio volta
    /// como rádio — quem restaura infere do uri `tidal:station:`.)
    pub fn set_autoplay(&mut self, autoplay: bool) {
        self.autoplay = autoplay;
    }

    /// (regra 9) A faixa na barra da sessão restaurada — SEM contá-la
    /// como tocada de novo: ela retoma de onde estava, não RE-joga.
    pub fn resume_current(&mut self, track: Track, origin: Origin) {
        self.current = Some((track, origin));
    }

    /// (regra 9 + queue.md §67-77) Reconstitui a ordem embaralhada salva
    /// de uma sessão: `order` são os índices ainda por vir (na ordem
    /// salva) e `played` os já tocados — os tocados voltam ANTES da que
    /// toca, para não replayarem (a rodada de Repeat all continua
    /// segurando todos), os por vir seguem atrás dela na ordem salva e o
    /// que nenhuma lista nomeia entra no fim. Nada sem shuffle, sem
    /// salvação ou sem a que toca liderando a ordem (`follow_order` com
    /// índices no lugar das uris: uma
    /// duplicata é o seu índice — a ocorrência certa; um índice que o
    /// contexto novo não tem mais cai fora, como um uri desconhecido).
    pub fn follow_order(&mut self, order: &[usize], played: &[usize]) {
        let empty = order.is_empty() && played.is_empty();
        if !self.shuffle || empty || self.pos != Some(0) || self.order.is_empty() {
            return;
        }
        // Qual posição da ordem cada índice ocupa (a que toca lidera e
        // entra à mão); tirar daqui é o "uma vez" de cada índice.
        let mut slot_of: HashMap<usize, usize> = HashMap::new();
        for (slot, &index) in self.order.iter().enumerate().skip(1) {
            slot_of.insert(index, slot);
        }
        let mut used = vec![false; self.context.len()];
        used[self.order[0]] = true;
        // o que a salvação diz que ainda vem vence o `played`
        let ahead = take_saved(order, &mut slot_of, &mut used);
        let mut rebuilt = take_saved(played, &mut slot_of, &mut used);
        let pos = rebuilt.len();
        rebuilt.push(self.order[0]);
        rebuilt.extend(ahead);
        rebuilt.extend(self.order.iter().copied().filter(|index| !used[*index]));
        self.order = rebuilt;
        self.pos = Some(pos);
        self.recent_from = self.order.len();
        self.next_round = None;
        self.prepare_round();
    }

    /// Troca o contexto e faz `start` a faixa tocando. A fila manual
    /// FICA (regra 6: um álbum que começa deixa as enfileiradas tocarem
    /// antes de ele seguir). Sem faixa nomeada o começo é a primeira
    /// DESBLOQUEADA (regra 13); nomeada toca mesmo bloqueada. `start`
    /// marca `partial` quando o contexto é só a faixa começada cedo — o
    /// resto ainda vem por [`Queue::place`] (queue.md §21-44). O modo
    /// de shuffle/repeat selecionado fica como está (queue.md §92-94).
    /// O autoplay NÃO muda aqui: quem carrega decide (um load novo da
    /// barra não é continuação de estação; o contexto de uma sessão de
    /// rádio restaurada volta COM o autoplay — regra 9).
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
        self.next_round = None;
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
        self.prepare_round();
        Some(track)
    }

    /// As páginas seguintes do contexto juntam à ordem — SEM trazer de
    /// volta o que já passou nem mexer no que já tocou (queue.md
    /// §28-30). Sem shuffle, as novas seguem as antigas na ordem delas;
    /// COM shuffle, cada faixa nova toma um lugar aleatório entre as
    /// NÃO tocadas — um passo Fisher-Yates inside-out: o embaralhado do
    /// que falta fica uniforme quando a última página chega, e o
    /// trabalho é o tamanho da página (não da fila inteira). Uma
    /// gravação que a ordem já segurou fica de fora (§67-71), e as
    /// tocadas ultimamente seguem na região do fim (§74-75). `false`
    /// sem contexto (ou numa estação) ou com página vazia.
    pub fn extend_context(&mut self, tracks: Vec<Track>) -> bool {
        if tracks.is_empty() || self.autoplay || self.context.is_empty() {
            return false;
        }
        let first = self.context.len();
        self.context.extend(tracks);
        self.next_round = None;
        if self.shuffle {
            let keep = self.pos.map_or(0, |pos| pos + 1).min(self.order.len());
            self.recent_from = self.recent_from.clamp(keep, self.order.len());
            for index in first..self.context.len() {
                let track = &self.context[index];
                // (queue.md §67-71) a gravação já entrou na ordem: fora
                if !self.seen.admit(track) {
                    continue;
                }
                let end = self.order.len();
                self.order.push(index);
                if self.avoid.hit(track) {
                    // recente: lugar aleatório na região do fim
                    let place = self.rng.random_range(self.recent_from..=end);
                    self.order.swap(place, end);
                } else {
                    let boundary = self.recent_from;
                    // a primeira recente abre espaço no fim
                    self.order.swap(boundary, end);
                    let place = self.rng.random_range(keep..=boundary);
                    self.order.swap(place, boundary);
                    self.recent_from += 1;
                }
            }
        } else {
            self.order.extend(first..self.context.len());
            self.recent_from = self.order.len();
        }
        self.prepare_round();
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
        // uma estação não recebe o lugar da linha clicada (não foi um
        // load começado cedo que a nomeou)
        let Some(started) = started.filter(|started| !self.autoplay && started.id == id) else {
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
        self.next_round = None;
        self.order = self.play_order(Some(at));
        self.pos = Some(if self.shuffle { 0 } else { at });
        self.prepare_round();
        true
    }

    /// Quantas faixas do contexto ainda vêm depois da atual.
    pub fn ahead(&self) -> usize {
        self.order
            .len()
            .saturating_sub(self.pos.map_or(0, |pos| pos + 1))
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
            if self.shuffle {
                // Repeat all embaralhado: toca a rodada preparada (ou
                // uma nova) — a volta não abre com as últimas que
                // tocaram (queue.md §75-76)
                self.order = match self.next_round.take() {
                    Some(round) => round,
                    None => self.reshuffled(),
                };
                self.recent_from = self.order.len();
            }
            // Repeat all dá a volta, pulando as bloqueadas (regra 13)
            (0..self.order.len())
                .find(|at| !is_blocked(&self.context[self.order[*at]], blocked))
                .unwrap_or(0)
        } else {
            next
        };
        self.pos = Some(next);
        let track = self.context[self.order[next]].clone();
        self.begin(track.clone(), Origin::Context);
        self.prepare_round();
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
            Some((at, false)) => {
                Advance::Track(self.context[self.order[at]].clone(), Origin::Context)
            }
            // a volta embaralhada toca a rodada preparada, não a que
            // acaba — o peek aponta o que vai tocar
            Some((at, true)) => {
                let round = match &self.next_round {
                    Some(round) if self.shuffle => round,
                    _ => &self.order,
                };
                Advance::Track(self.context[round[at]].clone(), Origin::Context)
            }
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
        self.prepare_round();
        Some((track, Origin::Context))
    }

    /// Enfileira uma faixa à mão DEPOIS das que já estão na fila manual
    /// (regra 2: duplicatas mantidas — enfileirar a mesma duas vezes a
    /// toca duas vezes).
    pub fn add(&mut self, track: Track) {
        self.queued.push_back(track);
    }

    /// "Play next": entra na CABEÇA da fila manual, antes das que já
    /// estão (regra 2: duplicatas mantidas).
    pub fn insert_next(&mut self, track: Track) {
        self.queued.push_front(track);
    }

    /// Tira da ordem UMA ocorrência futura da faixa (regra 11: o X de
    /// uma linha de *Next up* — só esta passada do contexto a deixa
    /// fora; as outras cópias ficam). `occurrence` conta as linhas com
    /// esse id na ordem em que o painel as lista, de 0; as da volta do
    /// Repeat all contam depois das demais. `false` quando não há.
    pub fn skip_context(&mut self, id: u64, occurrence: usize) -> bool {
        self.remove_context_row(id, occurrence, None)
    }

    /// O X de uma linha de *Next up* vindo do painel: igual ao
    /// [`Queue::skip_context`], mas `occurrence` conta só as linhas
    /// VISÍVEIS — as bloqueadas já não aparecem no painel (regra 13).
    pub fn remove_next_up(&mut self, id: u64, occurrence: usize, blocked: &BlockedSet) -> bool {
        self.remove_context_row(id, occurrence, Some(blocked))
    }

    fn remove_context_row(
        &mut self,
        id: u64,
        occurrence: usize,
        blocked: Option<&BlockedSet>,
    ) -> bool {
        let after = self.pos.map_or(0, |pos| pos + 1);
        let visible = |track: &Track| blocked.is_none_or(|blocked| !is_blocked(track, blocked));
        let mut seen = 0;
        let mut found = None;
        for at in after..self.order.len() {
            let track = &self.context[self.order[at]];
            if visible(track) && track.id == id {
                if seen == occurrence {
                    found = Some(at);
                    break;
                }
                seen += 1;
            }
        }
        // as linhas da volta do Repeat all contam depois das demais —
        // com shuffle e rodada preparada, o que volta é a rodada NOVA:
        // as linhas velhas da volta não valem
        if found.is_none()
            && self.repeat == RepeatMode::Context
            && !(self.shuffle && self.next_round.is_some())
        {
            for at in 0..after.min(self.order.len()) {
                let track = &self.context[self.order[at]];
                if visible(track) && track.id == id {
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
        // a fronteira das recentes anda junto com a ordem
        if at < self.recent_from {
            self.recent_from -= 1;
        }
        // a remoção antes/at da posição anda `pos` junto, para o
        // próximo passo continuar alinhado
        if self.pos.is_some_and(|pos| at <= pos) {
            self.pos = self.pos.and_then(|pos| pos.checked_sub(1));
        }
        self.prepare_round();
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

    /// Tira da fila manual UMA ocorrência visível (regra 11: o X de uma
    /// linha de *Playing next*). `occurrence` conta só as linhas que o
    /// painel mostra — as bloqueadas não aparecem (regra 13). As outras
    /// cópias ficam.
    pub fn remove_queued(&mut self, id: u64, occurrence: usize, blocked: &BlockedSet) -> bool {
        let mut seen = 0;
        let mut found = None;
        for (at, track) in self.queued.iter().enumerate() {
            if is_blocked(track, blocked) {
                continue;
            }
            if track.id == id {
                if seen == occurrence {
                    found = Some(at);
                    break;
                }
                seen += 1;
            }
        }
        let Some(at) = found else {
            return false;
        };
        self.queued.remove(at);
        true
    }

    /// Move uma linha de *Playing next* (regra 10: só a fila manual se
    /// reordena por este caminho; *Next up* usa
    /// [`Queue::reorder_upcoming`]). `from` e `to` contam só as
    /// linhas visíveis (as bloqueadas ficam de fora, regra 13), na
    /// semântica do painel: `to` é o espaço ANTES da linha `to` depois
    /// de a arrastada sair; `to == from` e `to == from + 1` são o
    /// próprio lugar (não move). `false` fora desses limites.
    pub fn reorder_queued(&mut self, from: usize, to: usize, blocked: &BlockedSet) -> bool {
        let visible: Vec<usize> = self
            .queued
            .iter()
            .enumerate()
            .filter(|(_, track)| !is_blocked(track, blocked))
            .map(|(at, _)| at)
            .collect();
        if from >= visible.len() || to > visible.len() || to == from || to == from + 1 {
            return false;
        }
        let Some(track) = self.queued.remove(visible[from]) else {
            return false;
        };
        let remaining: Vec<usize> = self
            .queued
            .iter()
            .enumerate()
            .filter(|(_, track)| !is_blocked(track, blocked))
            .map(|(at, _)| at)
            .collect();
        let insert_at = if to >= remaining.len() {
            remaining.last().map_or(0, |at| at + 1)
        } else {
            remaining[to]
        };
        self.queued.insert(insert_at, track);
        true
    }

    /// Move uma linha de *Next up* (C5: as duas listas reordenam dentro
    /// da própria seção). `from` e `to` contam só as linhas visíveis do
    /// contexto (as bloqueadas ficam de fora, regra 13), na mesma
    /// semântica do painel que [`Queue::reorder_queued`]: `to` é o
    /// espaço ANTES da linha `to` depois de a arrastada sair; `to ==
    /// from` e `to == from + 1` são o próprio lugar (não move). Com
    /// shuffle, a ordem embaralhada é a que o painel mostra — é ela que
    /// se reordena. `false` fora desses limites.
    pub fn reorder_upcoming(&mut self, from: usize, to: usize, blocked: &BlockedSet) -> bool {
        let after = self.pos.map_or(0, |pos| pos + 1);
        let visible: Vec<usize> = (after..self.order.len())
            .filter(|at| !is_blocked(&self.context[self.order[*at]], blocked))
            .collect();
        if from >= visible.len() || to > visible.len() || to == from || to == from + 1 {
            return false;
        }
        let moved = self.order.remove(visible[from]);
        if visible[from] < self.recent_from {
            self.recent_from -= 1;
        }
        let end = self.order.len();
        let remaining: Vec<usize> = (after.min(end)..end)
            .filter(|at| !is_blocked(&self.context[self.order[*at]], blocked))
            .collect();
        let insert_at = if to >= remaining.len() {
            remaining.last().map_or(end, |at| at + 1)
        } else {
            remaining[to]
        };
        self.order.insert(insert_at, moved);
        if insert_at <= self.recent_from {
            self.recent_from = (self.recent_from + 1).min(self.order.len());
        }
        self.prepare_round();
        true
    }

    /// (regra 5) Pula PARA uma linha de *Next up*: as linhas acima dela
    /// são puladas e saem (como se o Next tivesse sido apertado até
    /// ela), a linha clicada toca agora e as de baixo ficam. A
    /// ocorrência conta só as linhas visíveis (regra 13). Uma linha da
    /// volta do Repeat all também vale: a rodada preparada passa a ser
    /// a que começa nela. `None` quando não há essa linha.
    pub fn skip_to_next_up(
        &mut self,
        id: u64,
        occurrence: usize,
        blocked: &BlockedSet,
    ) -> Option<Track> {
        let after = self.pos.map_or(0, |pos| pos + 1);
        let mut seen = 0;
        let mut found = None;
        for at in after..self.order.len() {
            let track = &self.context[self.order[at]];
            if is_blocked(track, blocked) {
                continue;
            }
            if track.id == id {
                if seen == occurrence {
                    found = Some(at);
                    break;
                }
                seen += 1;
            }
        }
        let (at, wrapped) = match found {
            Some(at) => (at, false),
            None if self.repeat == RepeatMode::Context => {
                // a volta que o painel lista: a rodada preparada quando o
                // shuffle já a fez, senão o próprio `order`
                let wrap = match &self.next_round {
                    Some(round) if self.shuffle => round.clone(),
                    _ => self.order.clone(),
                };
                let mut seen = 0;
                let mut found = None;
                for (at, index) in wrap.iter().enumerate().take(after.min(wrap.len())) {
                    let track = &self.context[*index];
                    if is_blocked(track, blocked) {
                        continue;
                    }
                    if track.id == id {
                        if seen == occurrence {
                            found = Some(at);
                            break;
                        }
                        seen += 1;
                    }
                }
                (found?, true)
            }
            None => return None,
        };
        if wrapped {
            let wrap = match self.next_round.take() {
                Some(round) if self.shuffle => round,
                _ => self.order.clone(),
            };
            // a rodada nova começa na linha clicada; as de cima (desta e
            // da volta) foram puladas, e a volta continua inteira
            self.order = wrap[at..]
                .iter()
                .chain(wrap[..at].iter())
                .copied()
                .collect();
            self.pos = Some(0);
            self.recent_from = self.order.len();
        } else {
            // as linhas entre a tocando e a clicada saem (regra 5)
            self.order.drain(after..at);
            let removed = at - after;
            if self.recent_from > at {
                self.recent_from -= removed;
            } else if self.recent_from > after {
                self.recent_from = after;
            }
            self.pos = Some(after);
        }
        let index = *self.order.get(self.pos?)?;
        let track = self.context.get(index)?.clone();
        self.begin(track.clone(), Origin::Context);
        self.prepare_round();
        Some(track)
    }

    /// (regra 5 + History) Volta a uma faixa que já tocou NESTE
    /// contexto: a posição recua até ela e o que vem depois segue como
    /// Next up. `back` conta as ocorrências da mesma faixa mais novas
    /// que a clicada (0 = a mais recente antes da atual) — uma
    /// duplicata no contexto volta à linha certa. `None` quando a faixa
    /// não está no que já tocou.
    pub fn replay_history(&mut self, id: u64, back: usize) -> Option<Track> {
        let pos = self.pos?;
        let mut seen = 0;
        let mut found = None;
        for at in (0..pos).rev() {
            if self.context[self.order[at]].id == id {
                if seen == back {
                    found = Some(at);
                    break;
                }
                seen += 1;
            }
        }
        let at = found?;
        self.pos = Some(at);
        let track = self.context[self.order[at]].clone();
        self.begin(track.clone(), Origin::Context);
        self.prepare_round();
        Some(track)
    }

    /// Liga o shuffle com uma ordem nova — a tocando fica e LIDERA a
    /// ordem (regra 8: a mudança aparece na hora) — ou desliga e volta
    /// à ordem do contexto. A ordem nova guarda cada GRAVAÇÃO uma vez
    /// (§67-71) e as recentes por último (§74-75).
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
        self.next_round = None;
        self.prepare_round();
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
        self.prepare_round();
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

    /// Continua além do fim do contexto com as faixas do autoplay
    /// (queue.md §76-77 + r. 13): a ESTAÇÃO vira o contexto ("Playing
    /// from" nomeia a rádio; `None` mantém o que exauriu), o próximo
    /// `advance` toca a primeira. As que tocaram nas últimas
    /// [`recent::AUTOPLAY_WINDOW`], as bloqueadas, as duplicadas e a
    /// atual ficam fora ([`Queue::autoplay_fresh`]). `false`, e nada
    /// muda, quando não sobra nada.
    pub fn continue_with(
        &mut self,
        tracks: Vec<Track>,
        station: Option<String>,
        blocked: &BlockedSet,
    ) -> bool {
        let tracks = self.autoplay_fresh(tracks, blocked);
        if tracks.is_empty() {
            return false;
        }
        if let Some(station) = station {
            self.context_uri = Some(station);
        }
        self.context = tracks;
        self.order = (0..self.context.len()).collect();
        self.recent_from = self.order.len();
        self.pos = None;
        self.autoplay = true;
        self.partial = None;
        self.next_round = None;
        true
    }

    /// `tracks` sem as tocadas ultimamente (as últimas
    /// [`recent::AUTOPLAY_WINDOW`] no total), sem as bloqueadas (r. 13),
    /// sem duplicatas (uma gravação por vez) e sem a atual.
    pub fn autoplay_fresh(&self, tracks: Vec<Track>, blocked: &BlockedSet) -> Vec<Track> {
        let lately = self.recent.overall(recent::AUTOPLAY_WINDOW);
        let mut seen = Dedupe::default();
        if let Some(track) = self.current() {
            seen.admit(track);
        }
        tracks
            .into_iter()
            .filter(|track| !is_blocked(track, blocked) && !lately.hit(track) && seen.admit(track))
            .collect()
    }

    /// A última faixa do contexto alcançada, a semente do autoplay.
    pub fn seed(&self) -> Option<&Track> {
        self.seed_back(0)
    }

    /// A faixa do contexto `back` posições antes da última alcançada:
    /// outra semente quando a rádio da primeira não responde.
    pub fn seed_back(&self, back: usize) -> Option<&Track> {
        let reached = self
            .pos
            .and_then(|pos| pos.checked_sub(back))
            .and_then(|pos| self.order.get(pos))
            .map(|index| &self.context[*index]);
        match back {
            0 => reached.or_else(|| self.current()),
            _ => reached,
        }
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
        let next_up_current = next_up.len();
        // Repeat all: as linhas da volta vêm depois, no espaço que sobra
        // — com shuffle, a rodada preparada (é ela que toca)
        if self.repeat == RepeatMode::Context {
            let room = limit.saturating_sub(next_up.len());
            let wrap: &[usize] = match &self.next_round {
                Some(round) if self.shuffle => round,
                _ => &self.order,
            };
            next_up.extend(
                wrap.iter()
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
            next_up_current,
        }
    }

    /// A ordem de tocar o contexto. Sem shuffle, a identidade — com as
    /// duplicatas: a linha clicada de uma duplicata começa NELA
    /// (queue.md §39-41). Com shuffle, cada GRAVAÇÃO uma vez (§67-71),
    /// `first` (quando dado) na frente, e as tocadas ultimamente por
    /// último, embaralhadas entre si: a janela é no máximo a metade,
    /// para um contexto curto sempre sobrar faixas que não são
    /// recentes (§74-75).
    fn play_order(&mut self, first: Option<usize>) -> Vec<usize> {
        self.seen = Dedupe::default();
        if !self.shuffle {
            self.avoid = Avoid::default();
            self.recent_from = self.context.len();
            return (0..self.context.len()).collect();
        }
        if let Some(first) = first {
            self.seen.admit(&self.context[first]);
        }
        let mut songs: Vec<usize> = (0..self.context.len())
            .filter(|index| Some(*index) != first)
            .filter(|index| self.seen.admit(&self.context[*index]))
            .collect();
        let window = recent::PER_CONTEXT.min(songs.len().div_ceil(2)).max(1);
        self.avoid = match self.context_uri.as_deref() {
            Some(context) => self.recent.in_context(context, window),
            None => Avoid::default(),
        };
        songs.shuffle(&mut self.rng);
        let (fresh, lately): (Vec<usize>, Vec<usize>) = songs
            .into_iter()
            .partition(|index| !self.avoid.hit(&self.context[*index]));
        let mut order =
            Vec::with_capacity(fresh.len() + lately.len() + usize::from(first.is_some()));
        order.extend(first);
        order.extend(fresh);
        self.recent_from = order.len();
        order.extend(lately);
        order
    }

    /// Prepara a próxima rodada de um Repeat all embaralhado assim que
    /// a última faixa desta é alcançada — o que pré-carrega é o que
    /// toca — e descarta a preparada quando ela não vale mais.
    fn prepare_round(&mut self) {
        let at_end = self.shuffle
            && self.repeat == RepeatMode::Context
            && self.order.len() > 1
            && self.pos == Some(self.order.len() - 1);
        if !at_end {
            self.next_round = None;
        } else if self.next_round.is_none() {
            self.next_round = Some(self.reshuffled());
        }
    }

    /// A ordem toda reembaralhada, com os primeiros lugares livres das
    /// últimas [`NO_REPEAT_WINDOW`] (no máximo metade) que tocaram
    /// (queue.md §75-76).
    fn reshuffled(&mut self) -> Vec<usize> {
        let count = self.order.len();
        let window = NO_REPEAT_WINDOW.min(count / 2);
        let lately: HashSet<usize> = self.order[count - window..].iter().copied().collect();
        let mut all = self.order.clone();
        all.shuffle(&mut self.rng);
        let mut head = Vec::with_capacity(count);
        let mut rest = Vec::with_capacity(count);
        for index in all {
            if head.len() < window && !lately.contains(&index) {
                head.push(index);
            } else {
                rest.push(index);
            }
        }
        head.extend(rest);
        head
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
        // Repeat all dá a volta — na rodada preparada quando o shuffle
        // já a fez (é ela que toca), no próprio `order` caso contrário
        // — a menos que o contexto seja só a faixa começada cedo
        // (§38-39); um contexto sem nada de desbloqueado não laço
        // (regra 13: autoplay)
        if self.repeat == RepeatMode::Context && self.partial.is_none() && !self.order.is_empty() {
            let round = match &self.next_round {
                Some(round) if self.shuffle => round,
                _ => &self.order,
            };
            if let Some(at) = round
                .iter()
                .position(|index| !is_blocked(&self.context[*index], blocked))
            {
                return Some((at, true));
            }
        }
        None
    }

    /// Marca a faixa tocando e a lembra como tocada (queue.md §71-72):
    /// no contexto dela — quando veio do contexto e não é estação — e
    /// no total (as de fila manual e as da estação só no total).
    fn begin(&mut self, track: Track, origin: Origin) {
        let context = match origin {
            Origin::Context if !self.autoplay => self.context_uri.as_deref(),
            _ => None,
        };
        self.recent.note(context, &track);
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
    /// (regra 2) "Play next" entra na CABEÇA de *Playing next*, antes das
    /// que já estavam; duplicatas valem.
    #[test]
    fn insert_next_goes_to_the_head_of_the_manual_queue() {
        let mut queue = Queue::seeded(1);
        queue.load(
            "tidal:album:n".into(),
            album(2),
            Start::Beginning,
            &unblocked(),
        );
        queue.add(track(9));
        queue.insert_next(track(10));
        queue.insert_next(track(9));
        assert_eq!(
            queue.view(10, &unblocked()).queued,
            vec![track(9), track(10), track(9)]
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(9), Origin::Queued),
            "a cabeça toca primeiro"
        );
    }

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

    // ==================== Task 2: shuffle, dedupe, recentes ====================

    /// Gravação `n` (ISRC `ISRC{n}`) sob o id `id` — o caso de uma
    /// mesma gravação listada sob outro id/álbum.
    fn recording(n: u64, id: u64) -> Track {
        Track {
            title: format!("Song {n}"),
            isrc: Some(format!("ISRC{n}")),
            ..track(id)
        }
    }

    /// Toca a fila até exaurir (a tocando + o que vier), sem bloqueios.
    fn play_all(queue: &mut Queue) -> Vec<Track> {
        let mut played = vec![queue.current().expect("tocando").clone()];
        while let Advance::Track(next, _) = queue.advance(false, &unblocked()) {
            played.push(next);
        }
        played
    }

    /// (queue.md §67-71) O embaralhado toca cada GRAVAÇÃO uma vez: id
    /// duplicado, ISRC repetido e `explicit`/`clean` sem ISRC (título ±
    /// 2 s) são uma só.
    #[test]
    fn shuffle_plays_each_once() {
        let tracks = vec![
            track(1),
            track(1), // mesmo id
            recording(2, 50),
            recording(2, 51), // mesmo ISRC, outro id
            Track {
                title: "Tune [Explicit]".into(),
                ..track(60)
            },
            Track {
                title: "tune (Clean)".into(),
                duration_secs: 181, // ± 2 s
                ..track(61)
            },
            track(3),
            track(4),
        ];
        let mut queue = Queue::seeded(3);
        queue.set_shuffle(true);
        queue.load(
            "tidal:album:s".into(),
            tracks,
            Start::Beginning,
            &unblocked(),
        );
        let played = play_all(&mut queue);
        assert_eq!(played.len(), 5, "gravações, não ids: {played:?}");
        let mut ids: Vec<u64> = played.iter().map(|track| track.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5, "nenhuma tocou duas vezes");
        assert_eq!(
            played.iter().filter(|track| track.isrc.is_some()).count(),
            1,
            "o ISRC repetido entrou uma vez"
        );
    }

    /// (queue.md §67-71) Páginas que chegam depois também dedupem por
    /// gravação: o ISRC que a ordem já segurou não entra de novo — e
    /// todas as gravações tocam.
    #[test]
    fn isrc_dedupe_across_merges() {
        for seed in 0..8 {
            let mut queue = Queue::seeded(seed);
            // gravações 1..=10; um segundo id (100+n) partilha cada ISRC
            let first: Vec<Track> = (1..=10)
                .map(|n| recording(n, n))
                .chain((1..=3).map(|n| recording(n, 100 + n)))
                .collect();
            queue.set_shuffle(true);
            queue.load(
                "tidal:artist:1".into(),
                first,
                Start::Beginning,
                &unblocked(),
            );
            let page = |range: std::ops::RangeInclusive<u64>| -> Vec<Track> {
                range
                    .flat_map(|n| [recording(n, n), recording(n, 200 + n)])
                    .collect()
            };
            queue.extend_context(page(8..=20));
            queue.extend_context(page(18..=30));
            let played = play_all(&mut queue);
            let mut ids: Vec<u64> = played.iter().map(|track| track.id).collect();
            ids.sort_unstable();
            ids.dedup();
            let mut isrcs: Vec<String> = played
                .iter()
                .map(|track| track.isrc.clone().expect("isrc"))
                .collect();
            isrcs.sort_unstable();
            isrcs.dedup();
            assert_eq!(ids.len(), played.len(), "ids, seed {seed}");
            assert_eq!(isrcs.len(), played.len(), "isrcs, seed {seed}");
            assert_eq!(played.len(), 30, "cada gravação toca, seed {seed}");
        }
    }

    /// (queue.md §69-70) Sem ISRC, `explicit` e `clean` são a mesma
    /// gravação (título normalizado, duração a menos de 2 s); `Live` é
    /// outra.
    #[test]
    fn explicit_clean_same_recording() {
        let version = |id: u64, title: &str, secs: u32| Track {
            title: title.into(),
            duration_secs: secs,
            ..track(id)
        };
        let tracks = vec![
            version(1, "Tune (Explicit)", 200),
            version(2, "Tune", 202),
            version(3, "Tune (Live)", 200),
            version(4, "Other", 200),
        ];
        let mut queue = Queue::seeded(3);
        queue.set_shuffle(true);
        queue.load(
            "tidal:album:v".into(),
            tracks,
            Start::Beginning,
            &unblocked(),
        );
        assert_eq!(play_all(&mut queue).len(), 3);
    }

    /// (queue.md §74-75) As tocadas ultimamente ficam no FIM da ordem
    /// embaralhada (janela = metade no máximo), um embaralhado novo não
    /// ABRE com elas — nem no mesmo contexto nem 50 vezes seguidas — e
    /// as páginas que chegam depois as mantêm no fim.
    #[test]
    fn new_shuffle_avoids_recent() {
        // (a) recentes no fim da ordem; começo fora delas
        for seed in 0..40 {
            let mut queue = Queue::seeded(seed);
            for n in 1..=10 {
                queue.recent.note(Some("tidal:album:2"), &track(n));
            }
            queue.set_shuffle(true);
            let first = queue
                .load(
                    "tidal:album:2".into(),
                    album(20),
                    Start::Beginning,
                    &unblocked(),
                )
                .expect("primeira");
            assert!(first.id > 10, "não abre com recente, seed {seed}");
            let order: Vec<u64> = queue
                .view(100, &unblocked())
                .next_up
                .iter()
                .map(|track| track.id)
                .collect();
            assert!(order[..9].iter().all(|id| *id > 10), "{order:?}");
            assert!(order[9..].iter().all(|id| *id <= 10), "{order:?}");
        }
        // (b) 50 embaralhados do mesmo contexto: nenhum abre repetida
        let mut queue = Queue::seeded(21);
        queue.set_shuffle(true);
        let mut firsts = Vec::new();
        for _ in 0..50 {
            let first = queue
                .load(
                    "tidal:artist:9".into(),
                    album(100),
                    Start::Beginning,
                    &unblocked(),
                )
                .expect("primeira");
            firsts.push(first.id);
        }
        let mut distinct = firsts.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), 50, "nenhuma abriu duas vezes: {firsts:?}");
        assert!(
            distinct.iter().any(|n| *n <= 25) && distinct.iter().any(|n| *n > 75),
            "espalhadas pelo contexto: {distinct:?}"
        );
        // (c) páginas que chegam depois mantêm as recentes no fim
        let mut queue = Queue::seeded(8);
        for n in [3, 14, 15] {
            queue.recent.note(Some("tidal:album:2"), &track(n));
        }
        queue.set_shuffle(true);
        queue.load(
            "tidal:album:2".into(),
            album(10),
            Start::Track(track(1)),
            &unblocked(),
        );
        queue.extend_context((11..=20).map(track).collect());
        let order: Vec<u64> = queue
            .view(100, &unblocked())
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(order.len(), 19);
        assert!(
            order[16..].iter().all(|id| [3, 14, 15].contains(id)),
            "{order:?}"
        );
    }

    /// (queue.md §75-76) A volta de um Repeat all embaralhado não ABRE
    /// com as últimas 50 (no máximo metade) da rodada anterior — e o
    /// que o peek aponta é o que toca (pré-carga == reprodução).
    #[test]
    fn repeat_all_fresh_window() {
        for seed in 0..12 {
            let mut queue = Queue::seeded(seed);
            queue.set_repeat(RepeatMode::Context);
            queue.set_shuffle(true);
            queue.load(
                "tidal:album:1".into(),
                album(120),
                Start::Beginning,
                &unblocked(),
            );
            let mut first_round = vec![queue.current().expect("tocando").id];
            while first_round.len() < 120 {
                let Advance::Track(next, _) = queue.advance(true, &unblocked()) else {
                    panic!("a rodada não exauriu, seed {seed}")
                };
                first_round.push(next.id);
            }
            let peeked = match queue.peek(&unblocked()) {
                Advance::Track(track, _) => track.id,
                _ => panic!("a volta tem faixa, seed {seed}"),
            };
            let wrapped = match queue.advance(true, &unblocked()) {
                Advance::Track(track, _) => track.id,
                _ => panic!("a volta tem faixa, seed {seed}"),
            };
            assert_eq!(wrapped, peeked, "peek == advance na volta, seed {seed}");
            let last_50 = &first_round[70..];
            let mut round = vec![wrapped];
            while round.len() < 50 {
                let Advance::Track(next, _) = queue.advance(true, &unblocked()) else {
                    panic!("a rodada 2 não exauriu, seed {seed}")
                };
                round.push(next.id);
            }
            assert!(
                round.iter().all(|id| !last_50.contains(id)),
                "a volta abre com faixas novas, seed {seed}"
            );
        }
    }

    /// (queue.md §75-76) Contexto pequeno (n ≤ 6): a volta nunca repete
    /// na hora (janela = metade no máximo).
    #[test]
    fn small_context_never_repeats_immediately() {
        for count in [2u64, 3, 6] {
            let mut queue = Queue::seeded(4);
            queue.set_repeat(RepeatMode::Context);
            queue.set_shuffle(true);
            queue.load(
                "tidal:album:small".into(),
                album(count),
                Start::Beginning,
                &unblocked(),
            );
            let mut previous = queue.current().expect("tocando").id;
            for _ in 0..60 {
                let Advance::Track(next, _) = queue.advance(true, &unblocked()) else {
                    panic!("não exauriu, count {count}")
                };
                assert_ne!(next.id, previous, "não repete na hora, count {count}");
                previous = next.id;
            }
        }
    }

    /// No fim de um Repeat all embaralhado, o painel lista a rodada que
    /// VAI tocar (a preparada), e é ela que toca (porta do teste
    /// `next_up_at_the_end_of_a_shuffled_round_shows_the_next_round`).
    #[test]
    fn shuffled_round_wrap_lists_and_plays_the_next_round() {
        let mut queue = Queue::seeded(9);
        queue.set_repeat(RepeatMode::Context);
        queue.set_shuffle(true);
        queue.load(
            "tidal:album:6".into(),
            album(6),
            Start::Beginning,
            &unblocked(),
        );
        for _ in 0..5 {
            assert!(matches!(
                queue.advance(true, &unblocked()),
                Advance::Track(..)
            ));
        }
        let shown: Vec<u64> = queue
            .view(3, &unblocked())
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(shown.len(), 3, "a rodada preparada aparece no Next up");
        let peeked = match queue.peek(&unblocked()) {
            Advance::Track(track, _) => track.id,
            _ => panic!("a volta tem faixa"),
        };
        assert_eq!(shown[0], peeked, "o painel lista o que vai tocar");
        let played: Vec<u64> = (0..3)
            .map(|_| match queue.advance(true, &unblocked()) {
                Advance::Track(track, _) => track.id,
                _ => panic!("a volta tem faixa"),
            })
            .collect();
        assert_eq!(shown, played, "o que listou é o que tocou");
    }

    /// Pearson chi-quadrado de `counts` contra a expectativa uniforme.
    fn chi_square(counts: &[u32]) -> f64 {
        let total: u32 = counts.iter().sum();
        let expected = f64::from(total) / counts.len() as f64;
        counts
            .iter()
            .map(|count| (f64::from(*count) - expected).powi(2) / expected)
            .sum()
    }

    /// O shuffle é uniforme: toda faixa igualmente provável na PRIMEIRA
    /// e na ÚLTIMA posição, e a página que chega depois mistura sem
    /// favorecer velhas nem novas (versão enxuta dos testes chi-quadrado:
    /// 20 posições → limiar 60; 19 → 50).
    #[test]
    fn shuffle_uniformity() {
        // primeira e última posição, 20 faixas, 3000 sementes
        let mut first = [0u32; 20];
        let mut last = [0u32; 20];
        for seed in 0..3000u64 {
            let mut queue = Queue::seeded(seed);
            queue.set_shuffle(true);
            let started = queue
                .load(
                    "tidal:album:u1".into(),
                    album(20),
                    Start::Beginning,
                    &unblocked(),
                )
                .expect("primeira");
            first[(started.id - 1) as usize] += 1;
            let view = queue.view(100, &unblocked());
            let ended = view.next_up.last().expect("última");
            last[(ended.id - 1) as usize] += 1;
        }
        assert!(chi_square(&first) < 60.0, "primeira: {first:?}");
        assert!(chi_square(&last) < 60.0, "última: {last:?}");
        // a página que chega: a próxima é igualmente provável entre as
        // outras 19, da primeira página ou não
        let mut next = [0u32; 19];
        for seed in 0..3800u64 {
            let mut queue = Queue::seeded(10_000 + seed);
            queue.set_shuffle(true);
            queue.load(
                "tidal:album:u2".into(),
                album(10),
                Start::Index(0),
                &unblocked(),
            );
            assert!(queue.extend_context((11..=20).map(track).collect()));
            let coming = queue.view(1, &unblocked()).next_up.remove(0);
            next[(coming.id - 2) as usize] += 1;
        }
        assert!(chi_square(&next) < 50.0, "página mistura: {next:?}");
    }

    /// (queue.md §67-73) A memória sobrevive a um reinício: a segunda
    /// instância, no MESMO dir de state, evita as recentes da primeira —
    /// e o arquivo guarda ids+ISRCs apenas (nada de títulos).
    #[test]
    fn recent_persists_across_instances() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("recent_plays.json");
        let mut before = Queue::seeded(1);
        before.remember_in(path.clone());
        before.load(
            "tidal:album:3".into(),
            album(40),
            Start::Beginning,
            &unblocked(),
        );
        let mut heard = vec![before.current().expect("tocando").id];
        for _ in 0..9 {
            let Advance::Track(next, _) = before.advance(false, &unblocked()) else {
                panic!("não exauriu")
            };
            heard.push(next.id);
        }
        before.flush_recent();
        // o "reinício": outra fila, a mesma memória
        for seed in 0..40u64 {
            let mut after = Queue::seeded(seed);
            after.remember_in(path.clone());
            after.set_shuffle(true);
            let first = after
                .load(
                    "tidal:album:3".into(),
                    album(40),
                    Start::Beginning,
                    &unblocked(),
                )
                .expect("primeira");
            assert!(!heard.contains(&first.id), "seed {seed}: {heard:?}");
        }
        // o arquivo guarda ids+ISRCs APENAS
        let bytes = std::fs::read(&path).expect("recent_plays.json");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("Song"), "sem títulos: {text}");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json válido");
        let all = value.get("all").expect("all").as_array().expect("lista");
        assert_eq!(all.len(), 10, "as dez tocadas: {all:?}");
        for entry in all {
            let keys: Vec<&str> = entry
                .as_object()
                .expect("entrada")
                .keys()
                .map(String::as_str)
                .collect();
            assert!(keys.contains(&"u"), "tem o id: {keys:?}");
            assert!(
                keys.iter().all(|key| matches!(*key, "u" | "i")),
                "só id+isrc: {keys:?}"
            );
        }
        assert!(value.get("contexts").is_some(), "por contexto também");
    }

    // ======================= Task 2: autoplay por estação ======================

    /// (queue.md §76-77 + r. 13) O autoplay traz só o fresco: as
    /// últimas 100 tocadas, as bloqueadas (por faixa E por artista), as
    /// duplicadas e a atual ficam fora.
    #[test]
    fn autoplay_filters_blocked_and_recent() {
        let blocked = blocking(&[7], &[77]);
        let mut queue = Queue::seeded(7);
        queue.load(
            "tidal:album:f".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        let played = play_all(&mut queue);
        assert_eq!(played.len(), 5, "1..=5 tocaram agora");
        let station = vec![
            track(3),     // tocada há pouco
            track(6),     // fresca
            by(7, &[1]),  // bloqueada por id
            track(6),     // duplicada
            by(9, &[77]), // bloqueada por artista
            track(4),     // tocada há pouco
            track(8),     // fresca
            track(5),     // tocada há pouco E a atual
        ];
        assert_eq!(
            ids(&queue.autoplay_fresh(station, &blocked)),
            vec![6, 8],
            "só as frescas sobrevivem"
        );
    }

    /// (queue.md §76-77) A resposta do autoplay troca o contexto pela
    /// ESTAÇÃO (autoplay ligado, ordem reta, recentes de fora), a fila
    /// manual continua na frente (r. 2) — e nada fresco não muda nada.
    #[test]
    fn continue_with_becomes_station_context() {
        let mut queue = Queue::seeded(5);
        queue.load(
            "tidal:album:c".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        play_all(&mut queue);
        // a semente é a última alcançada
        assert!(queue.seed().is_some_and(|track| track.id == 5));
        let station: Vec<Track> = (3..=9).map(track).collect();
        assert!(queue.continue_with(station, Some("tidal:station:42".into()), &unblocked()));
        assert_eq!(queue.context_uri(), Some("tidal:station:42"));
        assert!(queue.is_autoplay());
        assert_eq!(
            ids(&queue.view(100, &unblocked()).next_up),
            vec![6, 7, 8, 9],
            "3, 4 e 5 tocaram agora: ficam de fora"
        );
        assert_eq!(
            queue.advance(true, &unblocked()),
            Advance::Track(track(6), Origin::Context)
        );
        // a fila manual continua na frente (r. 2)
        queue.add(track(9));
        match queue.peek(&unblocked()) {
            Advance::Track(track, Origin::Queued) => assert_eq!(track.id, 9),
            _ => panic!("a enfileirada vem antes da estação"),
        }
        // sem estação: o contexto que exauriu fica (continuação simples)
        let mut plain = Queue::seeded(6);
        plain.load(
            "tidal:album:e".into(),
            album(2),
            Start::Beginning,
            &unblocked(),
        );
        play_all(&mut plain);
        assert!(plain.continue_with(vec![track(30), track(31)], None, &unblocked()));
        assert_eq!(plain.context_uri(), Some("tidal:album:e"));
        assert!(plain.is_autoplay());
        // nada fresco: nada muda, e o autoplay não liga
        let mut again = Queue::seeded(5);
        again.load(
            "tidal:album:d".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        play_all(&mut again);
        assert!(!again.continue_with(album(5), Some("tidal:station:1".into()), &unblocked()));
        assert!(!again.is_autoplay());
        assert_eq!(again.context_uri(), Some("tidal:album:d"), "nada mudou");
    }

    // ==================== Task 3: sessão da fila (regra 9) ====================

    /// (regra 9) A ordem embaralhada salva reconstitui: as TOCADAS voltam
    /// ANTES da que toca (não replayam), as por vir seguem na ordem salva,
    /// e exaurir nunca traz uma tocada de volta.
    #[test]
    fn played_not_replayed_after_restore() {
        // a sessão viva: embaralhado, três tocadas (a inicial + duas)
        let mut live = Queue::seeded(7);
        live.set_shuffle(true);
        live.load(
            "tidal:album:r9".into(),
            album(10),
            Start::Beginning,
            &unblocked(),
        );
        let mut played = vec![live.current().expect("tocando").id];
        for _ in 0..2 {
            let Advance::Track(next, _) = live.advance(false, &unblocked()) else {
                panic!("não exauriu");
            };
            played.push(next.id);
        }
        let saved_order = live.order.clone();
        let saved_pos = live.pos.expect("posição");
        let hint: Vec<usize> = saved_order[saved_pos + 1..].to_vec();
        let played_indices: Vec<usize> = saved_order[..saved_pos].to_vec();
        let hint_ids: Vec<u64> = hint.iter().map(|&index| live.context[index].id).collect();

        // o "reinício": o contexto carrega na linha salva, a ordem segue
        // em volta — a semente NÃO importa (a ordem salva vence)
        let mut restored = Queue::seeded(99);
        restored.set_shuffle(true);
        let current = restored
            .load(
                "tidal:album:r9".into(),
                album(10),
                Start::Index(saved_order[saved_pos]),
                &unblocked(),
            )
            .expect("a que tocava");
        assert_eq!(current.id, *played.last().expect("tocadas"));
        restored.follow_order(&hint, &played_indices);

        // as tocadas ficam ANTES da que toca, na ordem em que tocaram
        assert_eq!(restored.pos, Some(saved_pos));
        let before: Vec<u64> = restored.order[..saved_pos]
            .iter()
            .map(|&index| restored.context[index].id)
            .collect();
        assert_eq!(before, played[..played.len() - 1], "tocadas antes");
        // o que vem segue na ordem salva — e é o que o retrato mostra
        let view = restored.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), hint_ids, "a ordem exata segue");
        // exaurir nunca traz uma tocada de volta
        let mut heard = Vec::new();
        while let Advance::Track(next, _) = restored.advance(false, &unblocked()) {
            assert!(
                !played.contains(&next.id),
                "uma tocada replayou: {next:?} ({played:?})"
            );
            heard.push(next.id);
        }
        assert_eq!(heard, hint_ids, "só o que faltava, na ordem salva");
        // e Previous alcança a que tocava (History: nada foi removido) —
        // um passo por faixa ouvida desde ela
        let mut steps_back = 0;
        let mut reached = None;
        while let Some((track, _)) = restored.previous() {
            steps_back += 1;
            if track.id == *played.last().expect("tocadas") {
                reached = Some(steps_back);
                break;
            }
        }
        assert_eq!(
            reached,
            Some(hint.len()),
            "a que tocava fica atrás, alcançável por Previous"
        );
    }

    /// (regra 5) Clicar uma linha de *Next up* pula PARA ela: as de cima
    /// saem, as de baixo ficam, e a faixa tocando passa a ser a clicada.
    #[test]
    fn skip_to_next_up_drains_above_and_keeps_below() {
        let mut queue = Queue::seeded(21);
        queue.load(
            "tidal:album:1".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        let jumped = queue
            .skip_to_next_up(4, 0, &unblocked())
            .expect("a linha existe");
        assert_eq!(jumped.id, 4);
        let view = queue.view(100, &unblocked());
        assert_eq!(view.current.expect("tocando").id, 4);
        assert_eq!(ids(&view.next_up), [5], "só as de baixo ficam");
        assert_eq!(
            queue.previous().expect("volta").0.id,
            1,
            "as puladas antes da clicada saem do caminho"
        );
    }

    /// (regra 5) Depois de pular, o contexto continua logo após a linha
    /// clicada (não depois de onde estava).
    #[test]
    fn skip_to_next_up_continues_after_the_clicked_row() {
        let mut queue = Queue::seeded(22);
        queue.load(
            "tidal:album:2".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        queue.skip_to_next_up(3, 0, &unblocked()).expect("a linha");
        let Advance::Track(next, _) = queue.advance(false, &unblocked()) else {
            panic!("o contexto continua");
        };
        assert_eq!(next.id, 4);
    }

    /// (regra 5) A linha da volta do Repeat all também é clicável: a
    /// rodada nova começa nela e o resto da volta segue.
    #[test]
    fn skip_to_a_repeat_all_wrap_row_starts_the_next_round_there() {
        let mut queue = Queue::seeded(23);
        queue.set_repeat(RepeatMode::Context);
        queue.load(
            "tidal:album:3".into(),
            album(3),
            Start::Beginning,
            &unblocked(),
        );
        // chega na última: a volta é a ordem inteira
        for expected in [2, 3] {
            let Advance::Track(next, _) = queue.advance(false, &unblocked()) else {
                panic!("o contexto continua");
            };
            assert_eq!(next.id, expected);
        }
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), [1, 2, 3]);
        let jumped = queue
            .skip_to_next_up(2, 0, &unblocked())
            .expect("a linha da volta");
        assert_eq!(jumped.id, 2);
        let view = queue.view(100, &unblocked());
        assert_eq!(view.current.expect("tocando").id, 2);
        assert_eq!(
            ids(&view.next_up),
            [3, 1, 2],
            "a volta continua de onde foi clicada e dá a volta inteira"
        );
    }

    /// (regra 11) O X de *Playing next* tira UMA cópia: as outras ficam.
    #[test]
    fn remove_queued_leaves_one_occurrence() {
        let mut queue = Queue::seeded(24);
        queue.load(
            "tidal:album:3".into(),
            album(2),
            Start::Beginning,
            &unblocked(),
        );
        queue.add(track(9));
        queue.add(track(9));
        assert!(queue.remove_queued(9, 0, &unblocked()));
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.queued), [9], "a outra cópia fica");
        assert!(!queue.remove_queued(9, 1, &unblocked()));
        assert!(queue.remove_queued(9, 0, &unblocked()));
        assert!(queue.view(100, &unblocked()).queued.is_empty());
    }

    /// (regra 11) O X de *Next up* tira uma ocorrência do contexto e a
    /// outra cópia da mesma faixa fica.
    #[test]
    fn remove_next_up_leaves_one_occurrence() {
        let mut queue = Queue::seeded(25);
        queue.load(
            "tidal:album:dup".into(),
            vec![track(1), track(2), track(1), track(3)],
            Start::Beginning,
            &unblocked(),
        );
        assert!(queue.remove_next_up(1, 0, &unblocked()));
        let view = queue.view(100, &unblocked());
        assert_eq!(ids(&view.next_up), [2, 3]);
        assert_eq!(view.current.expect("tocando").id, 1);
    }

    /// (regra 10) A fila manual se reordena; *Next up* não entra na
    /// conta. `to` é o espaço antes da linha `to` depois da saída.
    #[test]
    fn reorder_queued_moves_only_manual_rows() {
        let mut queue = Queue::seeded(26);
        queue.load(
            "tidal:album:4".into(),
            album(2),
            Start::Beginning,
            &unblocked(),
        );
        for id in [7, 8, 9] {
            queue.add(track(id));
        }
        assert!(queue.reorder_queued(0, 2, &unblocked()));
        assert_eq!(ids(&queue.view(100, &unblocked()).queued), [8, 9, 7]);
        assert_eq!(
            ids(&queue.view(100, &unblocked()).next_up),
            [2],
            "a continuação do contexto não se mexe"
        );
        assert!(!queue.reorder_queued(0, 1, &unblocked()), "o próprio lugar");
        assert!(!queue.reorder_queued(0, 4, &unblocked()), "fora da seção");
    }

    /// (C5) *Next up* também reordena: mover a linha visível `from` para o
    /// espaço antes da linha `to` (depois da saída) muda a ordem tocada; a
    /// tocando e a fila manual seguem intactas.
    #[test]
    fn reorder_upcoming_moves_visible_next_up_rows() {
        let mut queue = Queue::seeded(60);
        queue.load(
            "tidal:album:9".into(),
            album(4),
            Start::Beginning,
            &unblocked(),
        );
        for id in [7, 8] {
            queue.add(track(id));
        }
        // tocando 1, Next up [2, 3, 4]: o item 3 (índice 1) vai para a
        // posição 1 (índice 0)
        assert!(queue.reorder_upcoming(1, 0, &unblocked()));
        assert_eq!(ids(&queue.view(100, &unblocked()).next_up), [3, 2, 4]);
        assert!(
            !queue.reorder_upcoming(0, 1, &unblocked()),
            "o próprio lugar"
        );
        assert!(
            !queue.reorder_upcoming(1, 1, &unblocked()),
            "o próprio lugar"
        );
        assert!(!queue.reorder_upcoming(0, 4, &unblocked()), "fora da seção");
        let view = queue.view(100, &unblocked());
        assert_eq!(view.current.expect("tocando").id, 1);
        assert_eq!(ids(&view.queued), [7, 8], "a fila manual não se mexe");
    }

    /// (C5) Com shuffle a reordenação respeita a ordem embaralhada: o que
    /// se move é a linha VISÍVEL do painel, não o índice do contexto.
    #[test]
    fn reorder_upcoming_follows_shuffled_order() {
        let mut queue = Queue::seeded(61);
        queue.load(
            "tidal:album:9".into(),
            album(6),
            Start::Beginning,
            &unblocked(),
        );
        queue.set_shuffle(true);
        let before = ids(&queue.view(100, &unblocked()).next_up);
        assert!(queue.reorder_upcoming(2, 0, &unblocked()));
        let after = ids(&queue.view(100, &unblocked()).next_up);
        let mut expected = before.clone();
        let moved = expected.remove(2);
        expected.insert(0, moved);
        assert_eq!(after, expected);
        assert!(
            !queue.reorder_upcoming(0, 1, &unblocked()),
            "o próprio lugar"
        );
    }

    /// (regra 5 + History) Voltar a uma faixa que já tocou recua a
    /// posição; o Next up volta a ser o que vem depois dela.
    #[test]
    fn replay_history_returns_to_the_context_position() {
        let mut queue = Queue::seeded(27);
        queue.load(
            "tidal:album:5".into(),
            album(5),
            Start::Beginning,
            &unblocked(),
        );
        queue.advance(false, &unblocked());
        queue.advance(false, &unblocked());
        assert_eq!(queue.view(100, &unblocked()).current.expect("3").id, 3);
        let track = queue.replay_history(1, 0).expect("a faixa já tocou");
        assert_eq!(track.id, 1);
        let view = queue.view(100, &unblocked());
        assert_eq!(view.current.expect("tocando").id, 1);
        assert_eq!(ids(&view.next_up), [2, 3, 4, 5]);
    }
}
