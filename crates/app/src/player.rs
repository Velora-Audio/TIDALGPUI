//! A ponte GPUI ↔ motor de reprodução: a entidade [`Player`].
//!
//! O player é o dono do motor: cria-o sobre a saída padrão da plataforma,
//! resolve os manifestos das faixas no runtime tokio da F1 e traduz os
//! eventos do motor para o estado que a UI observa. A rede nunca corre na
//! thread da UI: a resolução larga o trabalho no runtime tokio e a resposta
//! volta pela tarefa que a espera, aplicada via `WeakEntity::update`.
//!
//! A interface é otimista (padrão do GPUI-KIT): o play marca `Loading` na
//! hora e cada resolução carrega a geração do pedido — uma resposta de
//! geração velha é descartada, nunca desfazendo um play mais novo.
//! Segredos: as URLs de stream carregam token na query e nunca saem em
//! log nem em `Debug` (o `TidalApi` garante nos próprios erros e logs).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::{Context, Entity, Subscription, Task};
use tidalgpui_engine::Track as EngineTrack;
use tidalgpui_engine::decode::Container;
use tidalgpui_engine::{
    Command, EngineHandle, Event, Fetch, FetchError, ManifestSpec, Resolver, Start,
    SuggestedQuality, start_engine,
};
use tidalgpui_model as model;
use tidalgpui_model::{AudioQuality, TrackId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;

#[cfg(target_os = "linux")]
use audio_out::AlsaFactory;
use audio_out::OutputFactory;
#[cfg(not(target_os = "linux"))]
use audio_out::{Output, OutputError};

use crate::play_report::{PlayReporter, Playback, Report, ReportTrack};
use crate::session::Session;
use crate::settings::Settings;

/// Intervalo do tique que atualiza a posição ouvida da faixa em curso.
const POSITION_TICK: Duration = Duration::from_millis(250);

/// Aviso de uma tarefa do runtime que morreu (pânico): genérico, sem
/// ecoar a mensagem do pânico.
const CRASH_NOTICE: &str = "algo deu errado ao falar com o TIDAL; tente de novo";

/// A escada de qualidade do app para o adaptativo: a pedida nas
/// configurações é o TETO; `next` é o degrau que a PRÓXIMA resolução de
/// `playback_info` usa. O engine (TIDAL-free) só manda a direção
/// [`SuggestedQuality`]; o mapeamento mora aqui, na ordem do
/// `AudioQuality` (`Low < High < Lossless < HiResLossless`).
#[derive(Debug, Clone, Copy)]
struct AdaptiveQuality {
    /// A qualidade escolhida pelo ouvinte: nunca acima dela.
    requested: AudioQuality,
    /// A qualidade da próxima faixa (nunca abaixo de `Low`).
    next: AudioQuality,
}

impl AdaptiveQuality {
    fn new(requested: AudioQuality) -> Self {
        Self {
            requested,
            next: requested,
        }
    }

    /// O que a próxima resolução de manifesto pede ao TIDAL.
    fn next(&self) -> AudioQuality {
        self.next
    }

    /// Aplica a direção de UMA faixa: um degrau, preso em `[Low,
    /// requested]`. `Keep` não move. Devolve `true` quando o degrau
    /// efetivo mudou (o motor descarta a pré-carga antiga).
    fn apply(&mut self, direction: SuggestedQuality) -> bool {
        let before = self.next;
        match direction {
            SuggestedQuality::Keep => {}
            SuggestedQuality::Down => self.next = step_down(self.next),
            SuggestedQuality::Up => self.next = step_up(self.next).min(self.requested),
        }
        self.next != before
    }
}

/// Um degrau abaixo, com piso em `Low` (a escada documentada acima).
fn step_down(quality: AudioQuality) -> AudioQuality {
    match quality {
        AudioQuality::Low | AudioQuality::High => AudioQuality::Low,
        AudioQuality::Lossless => AudioQuality::High,
        AudioQuality::HiResLossless => AudioQuality::Lossless,
    }
}

/// Um degrau acima, com teto em `HiResLossless` (o `min(requested)` é de
/// quem chama).
fn step_up(quality: AudioQuality) -> AudioQuality {
    match quality {
        AudioQuality::Low => AudioQuality::High,
        AudioQuality::High => AudioQuality::Lossless,
        AudioQuality::Lossless | AudioQuality::HiResLossless => AudioQuality::HiResLossless,
    }
}

/// O que o player está fazendo — o estado que a UI observa.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerState {
    /// Nada tocando.
    Idle,
    /// O manifesto da faixa `id` está a caminho.
    Loading { id: TrackId },
    /// Tocando (ou pausada), com a posição ouvida e a qualidade REAL que
    /// o TIDAL entregou — não a pedida.
    Playing {
        id: TrackId,
        paused: bool,
        position_secs: f64,
        duration_secs: u32,
        actual_quality: AudioQuality,
    },
    /// A última ação falhou com este aviso legível (sem segredos).
    Notice(String),
}

/// Metadados de uma faixa da fila corrente: o que o estado `Playing`
/// precisa quando o motor anuncia a faixa e o que a barra do player
/// mostra (título e artista, vindos do `PlayRequest`).
struct TrackMeta {
    title: String,
    artist: String,
    duration_secs: u32,
    actual_quality: AudioQuality,
}

/// O que uma fila resolvida leva para o motor: as faixas LEVES que
/// resolveram (na ordem pedida), os metadados de cada uma e o que não
/// pôde ser tocada, com o aviso legível de cada recusa (id + razão, sem
/// URL).
///
/// F4: os manifestos não vêm mais aqui — o motor resolve cada faixa na
/// hora pela costura `Resolver`. A resolução antecipada que sobra
/// (catálogo + `playbackinfo`) mantém o `actual_quality` visível e a
/// política de pular-e-continuar; a ligação completa (só catálogo, um
/// `playbackinfo` por faixa) é tarefa posterior da fase.
struct Resolved {
    tracks: Vec<EngineTrack>,
    meta: HashMap<u64, TrackMeta>,
    skipped: Vec<(TrackId, String)>,
}

/// O player do app: dono do motor e da fila corrente.
///
/// Sem `Debug` de propósito: o slot guarda a API com os tokens.
pub struct Player {
    session: Entity<Session>,
    /// O slot da API corrente da sessão; o fetch lê na thread do motor,
    /// que nunca toca GPUI.
    api: Arc<Mutex<Option<Arc<TidalApi>>>>,
    /// O motor de reprodução.
    handle: EngineHandle,
    /// Metadados da fila corrente, por id de faixa.
    meta: HashMap<u64, TrackMeta>,
    /// O estado que a UI observa.
    state: PlayerState,
    /// O volume de software atual (0.0–1.0), para a barra do player mostrar.
    volume: f32,
    /// A qualidade pedida ao TIDAL (das configurações).
    quality: AudioQuality,
    /// A geração do último `play_ids`: uma resolução de geração velha é
    /// descartada — o play mais novo vence.
    generation: u64,
    /// Faixas pedidas antes de a sessão ficar de pé (`--play` na largada).
    pending: Option<Vec<TrackId>>,
    /// O play report (fila em disco + flush a cada 30 s e no quit);
    /// `None` sem dir de state (testes sem persistência).
    reporter: Option<PlayReporter>,
    /// Sequência do retrato de reprodução alimentado ao reporter: cada
    /// faixa nova que começa é outra sessão de listen.
    report_seq: u64,
    /// Sequência de seeks: o reporter deteta stop+start ao redor de cada um.
    report_seek: u64,
    /// O contexto de onde a faixa atual toca (vem do `QueueChanged`/`Load`).
    report_context: String,
    /// A bomba de eventos do motor e o relógio da posição.
    _tasks: Vec<Task<()>>,
    /// Observa a sessão: api nova e o logout que para a reprodução.
    _observe: Subscription,
    /// O flush do play report no quit da aplicação.
    _on_quit: Subscription,
}

impl Player {
    /// Cria o player sobre a saída padrão da plataforma (ALSA `default`
    /// no Linux) e a API da sessão. O `state_dir` é o dir de state do
    /// app: lá mora `recent_plays.json`, a memória de recentes do
    /// shuffle (queue.md §71-73).
    pub fn new(
        session: Entity<Session>,
        settings: &Settings,
        state_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "linux")]
        let factory: Box<dyn OutputFactory> = Box::new(AlsaFactory::default());
        #[cfg(not(target_os = "linux"))]
        let factory: Box<dyn OutputFactory> = Box::new(NoAudio);
        let api = Arc::new(Mutex::new(None));
        let fetch: Arc<dyn Fetch> = Arc::new(TidalFetcher {
            slot: Arc::clone(&api),
        });
        Self::start(
            factory,
            fetch,
            api,
            session,
            settings.tidal_quality,
            settings.report_plays,
            settings.crossfade_secs,
            state_dir,
            cx,
        )
    }

    /// Monta o player com a saída e o fetch injetados — o seam dos
    /// testes, que precisam de saída falsa e de stream sem rede. Fora
    /// dos testes, use [`Self::new`].
    #[cfg(test)]
    pub(crate) fn with_parts(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        session: Entity<Session>,
        quality: AudioQuality,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::start(
            factory,
            fetch,
            Arc::new(Mutex::new(None)),
            session,
            quality,
            true,
            0,
            None,
            cx,
        )
    }

    /// Liga o play report num dir de state (só testes: fora deles o
    /// reporter nasce no [`Self::new`] com o `state_dir` do app).
    #[cfg(test)]
    pub(crate) fn with_reporter(&mut self, state_dir: PathBuf, report_plays: bool) {
        self.reporter = Some(PlayReporter::spawn(state_dir, report_plays, self.api()));
    }

    /// Toca as faixas `ids`, resolvendo o manifesto de cada uma no
    /// runtime tokio. A geração guarda o play otimista: uma resolução
    /// atrasada de um play mais velho nunca sobrescreve o mais novo.
    pub fn play_ids(&mut self, ids: &[TrackId], cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.generation += 1;
        let era = self.generation;
        self.state = PlayerState::Loading { id: ids[0] };
        let Some(api) = self.api() else {
            // Sessão ainda fora do ar: toca quando SignedIn chegar.
            self.pending = Some(ids.to_vec());
            return;
        };
        self.resolve_and_play(api, era, ids.to_vec(), cx);
    }

    /// Monta o motor, a bomba de eventos, o relógio da posição e o play
    /// report (fila em disco no `state_dir`, flush a cada 30 s e no quit).
    ///
    /// O `crossfade_secs` vem das configurações (`Settings::crossfade_secs`,
    /// 0 = desligado — o default do TidalFast): o motor o recebe UMA vez,
    /// no começo, com `Command::SetCrossfade` (ele mesmo segura o valor no
    /// teto de 12 s). Sem UI de ajuste nesta fase: o valor vem do arquivo.
    #[allow(clippy::too_many_arguments)]
    fn start(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        api: Arc<Mutex<Option<Arc<TidalApi>>>>,
        session: Entity<Session>,
        quality: AudioQuality,
        report_plays: bool,
        crossfade_secs: u32,
        state_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        // A API da sessão, se já houver; o observe mantém o slot a par.
        *api.lock().expect("slot da api") = session.read(cx).api();
        // A costura da F4: o motor resolve o manifesto de cada faixa NA
        // HORA de tocá-la, sobre o `playback_info` da sessão.
        // (adaptativo) a qualidade da PRÓXIMA resolução vem deste estado:
        // o motor manda a direção pela costura `Resolver::apply_quality`
        // no FIM de cada faixa, ANTES de resolver a seguinte.
        let adaptive = Arc::new(Mutex::new(AdaptiveQuality::new(quality)));
        let resolver: Arc<dyn Resolver> = Arc::new(TidalResolver {
            slot: Arc::clone(&api),
            adaptive: Arc::clone(&adaptive),
        });
        let (events_tx, events) = async_channel::unbounded();
        // O dir de state alimenta também o play report (fila em disco); o
        // motor pega a memória de recentes dele.
        let reporter_dir = state_dir.clone();
        let handle = start_engine(
            factory,
            fetch,
            resolver,
            Box::new(move |event| {
                // O canal é sem limites: o motor nunca bloqueia.
                let _ = events_tx.send_blocking(event);
            }),
            state_dir,
        );
        // O crossfade das configurações vai para o motor AGORA (antes de
        // qualquer faixa: o motor nasce com ele desligado).
        if crossfade_secs > 0 {
            handle.send(Command::SetCrossfade(crossfade_secs));
        }
        // A bomba de eventos: cada evento do motor vira estado da entidade,
        // aplicado na thread da UI pelo `WeakEntity::update` + `notify`.
        let drain = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |player, cx| player.apply(event, cx))
                    .is_err()
                {
                    return; // a entidade sumiu
                }
            }
        });
        // O relógio da posição: um tique de 250 ms enquanto houver faixa
        // tocando; fora de `Playing` o tique não muda nada.
        let position = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POSITION_TICK).await;
                if this
                    .update(cx, |player, cx| player.tick_position(cx))
                    .is_err()
                {
                    return; // a entidade sumiu
                }
            }
        });
        // A sessão manda a API corrente e avisa o logout (que para a
        // reprodução, decisão registrada no ledger da fase).
        let observe = cx.observe(&session, |player, _session, cx| {
            player.session_changed(cx);
        });
        // O play report: fila em disco no dir de state (sem dir — testes —
        // fica só em RAM, sem arquivo); o flush do quit manda o que espera.
        let reporter =
            reporter_dir.map(|dir| PlayReporter::spawn(dir, report_plays, session.read(cx).api()));
        let on_quit = cx.on_app_quit(|player, _cx| {
            let reporter = player.reporter.clone();
            async move {
                if let Some(reporter) = &reporter {
                    reporter.shutdown().await;
                }
            }
        });
        Self {
            session,
            api,
            handle,
            meta: HashMap::new(),
            state: PlayerState::Idle,
            volume: 1.0,
            quality,
            generation: 0,
            pending: None,
            reporter,
            report_seq: 0,
            report_seek: 0,
            report_context: String::new(),
            _tasks: vec![drain, position],
            _observe: observe,
            _on_quit: on_quit,
        }
    }

    /// A API corrente da sessão, lida do slot.
    fn api(&self) -> Option<Arc<TidalApi>> {
        self.api.lock().expect("slot da api").clone()
    }

    /// A resolução do play corre no runtime tokio e volta pela tarefa
    /// que a espera; [`Self::apply_resolved`] confere a geração.
    fn resolve_and_play(
        &mut self,
        api: Arc<TidalApi>,
        era: u64,
        ids: Vec<TrackId>,
        cx: &mut Context<Self>,
    ) {
        let quality = self.quality;
        let task = cx.spawn(async move |this, cx| {
            let resolved: Result<Resolved, String> =
                crate::runtime::spawn(async move { resolve(&api, quality, &ids).await })
                    .await
                    .map_err(|_| CRASH_NOTICE.to_string());
            // A entidade pode ter sumido; a resolução morre com ela.
            let _ = this.update(cx, |player, cx| player.apply_resolved(era, resolved, cx));
        });
        self._tasks.push(task);
    }

    /// A resolução chegou: SE a geração ainda é a atual, guarda os
    /// metadados e manda o motor tocar. Uma geração velha é descartada —
    /// o play mais novo já tomou o estado.
    ///
    /// Política da fase (pular e continuar): o id que falhou não aborta a
    /// fila — o que resolveu toca e a recusa vira aviso. Se TUDO falhou,
    /// o motor não recebe `Play` nenhum (nunca fila vazia) e o estado
    /// fica no aviso com a razão da primeira recusa.
    fn apply_resolved(
        &mut self,
        era: u64,
        resolved: Result<Resolved, String>,
        cx: &mut Context<Self>,
    ) {
        if self.generation != era {
            return;
        }
        match resolved {
            Ok(Resolved {
                tracks,
                meta,
                skipped,
            }) => {
                if tracks.is_empty() {
                    // Tudo falhou: nada entra no motor — e, se a fila
                    // velha ainda toca, o play novo a manda parar: o
                    // pedido do usuário vence o que estava em curso.
                    if matches!(self.state, PlayerState::Playing { .. }) {
                        self.handle.send(Command::Stop);
                    }
                    self.state = PlayerState::Notice(skip_notice(&skipped));
                } else {
                    self.meta = meta;
                    // Com recusas na resolução, o aviso delas é o estado
                    // até a faixa que tocou anunciar o `Started`.
                    self.state = if skipped.is_empty() {
                        PlayerState::Loading {
                            id: TrackId(tracks[0].id),
                        }
                    } else {
                        PlayerState::Notice(skip_notice(&skipped))
                    };
                    // O contexto nomeia a lista pedida ("list:<ids>"):
                    // a costura completa do contexto (playlist/álbum de
                    // verdade) é tarefa posterior da fase.
                    let context_uri = format!(
                        "list:{}",
                        tracks
                            .iter()
                            .map(|track| track.id.to_string())
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                    self.report_context = context_uri.clone();
                    self.handle.send(Command::Load {
                        context_uri,
                        tracks,
                        start: Start::Beginning,
                    });
                    // A faixa nova é outra sessão de listen (carregando,
                    // ainda sem som: sem PLAYBACK_START até o `Started`).
                    self.report_seq += 1;
                    self.report_state(Playback::Loading, 0);
                }
            }
            Err(notice) => self.state = PlayerState::Notice(notice),
        }
        cx.notify();
    }

    /// Um evento do motor virou estado da entidade.
    ///
    /// Eventos de uma fila que já não existe (o id saiu dos metadados)
    /// são ignorados — nunca desfazem o estado atual.
    fn apply(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Started { id, .. } => {
                let Some(meta) = self.meta.get(&id) else {
                    return;
                };
                self.state = PlayerState::Playing {
                    id: TrackId(id),
                    paused: false,
                    position_secs: 0.0,
                    duration_secs: meta.duration_secs,
                    actual_quality: meta.actual_quality,
                };
                // O som começou: outra sessão de listen com PLAYBACK_START.
                self.report_seq += 1;
                self.report_state(Playback::Playing, 0);
            }
            Event::Paused => {
                let mut position_secs = 0.0;
                if let PlayerState::Playing {
                    paused,
                    position_secs: at,
                    ..
                } = &mut self.state
                {
                    *paused = true;
                    position_secs = *at;
                }
                self.report_state(Playback::Paused, (position_secs * 1000.0) as u32);
            }
            Event::Resumed => {
                let mut position_secs = 0.0;
                if let PlayerState::Playing {
                    paused,
                    position_secs: at,
                    ..
                } = &mut self.state
                {
                    *paused = false;
                    position_secs = *at;
                }
                self.report_state(Playback::Playing, (position_secs * 1000.0) as u32);
            }
            // A faixa foi recusada (4xx/DRM): o aviso fica visível até a
            // próxima faixa começar (ou o usuário pedir outra).
            Event::Skipped { reason, .. } => {
                self.state = PlayerState::Notice(reason);
                self.report_state(Playback::Stopped, 0);
            }
            // Fim da fila: nada tocando — mas um aviso pendente (a razão
            // da última recusa) permanece visível.
            Event::QueueEnded => {
                if !matches!(self.state, PlayerState::Notice(_)) {
                    self.state = PlayerState::Idle;
                }
                self.report_state(Playback::Stopped, 0);
            }
            // (autoplay, queue.md §76-77) O contexto exauriu e o motor
            // semeia a rádio. POR ENQUANTO o app ignora: buscar as
            // faixas da estação (`tracks/{id}/radio` — crate `tidal`,
            // Task 4) e responder com `Command::ContinueWith` é a
            // ligação de rádio desta fase; sem resposta, a fila
            // encerra como antes (o motor já emitiu o `QueueEnded`).
            Event::NeedAutoplay { .. } => {}
            // O fim natural encerra a listen (o fim é interpolado pelo
            // reporter); o hold segura a faixa sem contar o trecho.
            Event::Finished { .. } => self.report_state(Playback::Stopped, 0),
            Event::Held { .. } => {
                let position_ms = match &self.state {
                    PlayerState::Playing { position_secs, .. } => (*position_secs * 1000.0) as u32,
                    _ => 0,
                };
                self.report_state(Playback::Paused, position_ms);
            }
            // O retrato da fila (painel da Task 10) nomeia o contexto de
            // onde a faixa atual toca — é o sourceType/sourceId do report.
            Event::QueueChanged(view) => self.report_context = view.context_uri,
            // (adaptativo) a direção já foi aplicada pela costura
            // `Resolver::apply_quality`, antes da resolução da próxima
            // faixa: aqui não há nada a mudar — a faixa corrente NUNCA
            // troca de qualidade no meio; o próximo manifesto já pede o
            // degrau novo.
            Event::QualitySuggestion { .. } => {}
            // Parou (comando ou motor): nada tocando — e o aviso
            // pendente, que explica a parada, permanece visível.
            Event::Stopped => {
                if !matches!(self.state, PlayerState::Notice(_)) {
                    self.state = PlayerState::Idle;
                }
                self.report_state(Playback::Stopped, 0);
            }
        }
        cx.notify();
    }

    /// Alimenta o play report com um retrato do que o motor está fazendo
    /// (sem reporter — testes sem dir de state — não faz nada).
    fn report_state(&mut self, playback: Playback, position_ms: u32) {
        let Some(reporter) = &self.reporter else {
            return;
        };
        let track = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => {
                self.meta.get(&id.0).map(|meta| ReportTrack {
                    id: id.0,
                    uri: format!("tidal:track:{}", id.0),
                    duration_ms: meta.duration_secs.saturating_mul(1000),
                    quality: Some(meta.actual_quality),
                })
            }
            PlayerState::Idle | PlayerState::Notice(_) => None,
        };
        reporter.observe(&Report {
            sequence: self.report_seq,
            track,
            playback,
            position_ms,
            seek_sequence: self.report_seek,
            context_uri: self.report_context.clone(),
        });
    }

    /// O tique do relógio: lê a posição ouvida do motor e, se mudou,
    /// marca a entidade para re-renderizar — e alimenta o play report
    /// (a amostragem é o que deteta os seeks por salto > 3 s).
    fn tick_position(&mut self, cx: &mut Context<Self>) {
        let PlayerState::Playing {
            paused,
            position_secs,
            ..
        } = &mut self.state
        else {
            return;
        };
        if let Some(secs) = self.handle.position_secs()
            && (*position_secs - secs).abs() > f64::EPSILON
        {
            *position_secs = secs;
            let (paused, secs) = (*paused, secs);
            self.report_state(
                if paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                },
                (secs * 1000.0) as u32,
            );
            cx.notify();
        }
    }

    /// A sessão mudou: sincroniza a API do slot, desata o play pendente
    /// no `SignedIn` e, fora dele, para a reprodução — a faixa em curso
    /// não sobrevive ao logout (decisão no ledger da fase). O play report
    /// segue a conta: os eventos só saem com o token da conta deles.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        *self.api.lock().expect("slot da api") = self.session.read(cx).api();
        let signed_in = matches!(
            self.session.read(cx).state(),
            crate::session::AuthState::SignedIn { .. }
        );
        if let Some(reporter) = &self.reporter {
            if signed_in {
                reporter.set_account(self.api());
            } else {
                // Logout encerra a listen em curso e troca de conta.
                reporter.finish_listen();
                reporter.set_account(None);
            }
        }
        if signed_in && let Some(ids) = self.pending.take() {
            self.play_ids(&ids, cx);
        }
        if !signed_in && matches!(self.state, PlayerState::Playing { .. }) {
            self.handle.send(Command::Stop);
        }
    }
}

/// A superfície que a barra do player (Task 7) chama e observa.
impl Player {
    /// O estado corrente, para a UI observar.
    pub fn state(&self) -> &PlayerState {
        &self.state
    }

    /// Título e artista da faixa em curso — ou da que está a caminho no
    /// `Loading` (os metadados chegam com a resolução). A barra do player
    /// mostra isso; `None` no `Idle`/`Notice`.
    ///
    /// Adicionado na Task 7: a barra precisa dos nomes da faixa, que o
    /// `PlayRequest` carrega e o estado não.
    pub fn now_playing(&self) -> Option<(&str, &str)> {
        let id = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => id.0,
            PlayerState::Idle | PlayerState::Notice(_) => return None,
        };
        self.meta
            .get(&id)
            .map(|meta| (meta.title.as_str(), meta.artist.as_str()))
    }

    /// O volume de software atual, de 0.0 a 1.0 — o que a barra do player
    /// mostra no slider de volume.
    ///
    /// Adicionado na Task 7: o `volume` guarda o valor para a UI.
    pub fn volume_level(&self) -> f32 {
        self.volume
    }

    /// Pausa: drena e libera o dispositivo, sem gastar CPU.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Pause);
        cx.notify();
    }

    /// Retoma de onde pausou.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Resume);
        cx.notify();
    }

    /// Pausa se estiver tocando; retoma se estiver pausada.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        match &self.state {
            PlayerState::Playing { paused: false, .. } => self.pause(cx),
            _ => self.resume(cx),
        }
    }

    /// Salta para a posição `secs` da faixa em curso.
    pub fn seek(&mut self, secs: f64, cx: &mut Context<Self>) {
        self.handle.send(Command::Seek(secs));
        // O seek vira stop+start no play report (a sequência de seeks muda).
        self.report_seek += 1;
        let playback = match &self.state {
            PlayerState::Playing { paused, .. } => {
                if *paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                }
            }
            _ => Playback::Stopped,
        };
        self.report_state(playback, (secs * 1000.0) as u32);
        cx.notify();
    }

    /// Volume de software, de 0.0 a 1.0.
    pub fn volume(&mut self, value: f32, cx: &mut Context<Self>) {
        let value = value.clamp(0.0, 1.0);
        self.volume = value;
        self.handle.send(Command::SetVolume(value));
        cx.notify();
    }

    /// Salta para a próxima faixa da fila.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Next);
        cx.notify();
    }

    /// Volta uma faixa (recomeça a atual, como no TIDAL).
    pub fn prev(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Prev);
        cx.notify();
    }
}

/// Resolve os metadados de cada id (a fila leve para o motor) e o que a
/// UI precisa: título/artista/duração do catálogo e a qualidade REAL do
/// `playbackinfo` — o manifesto em si o motor pede na hora de tocar,
/// pela costura [`Resolver`]. Política da fase (pular e continuar): o id
/// que falhou é pulado com o aviso legível dele — o resto da fila toca.
async fn resolve(api: &TidalApi, quality: AudioQuality, ids: &[TrackId]) -> Resolved {
    let mut tracks = Vec::with_capacity(ids.len());
    let mut meta = HashMap::with_capacity(ids.len());
    let mut skipped = Vec::new();
    for &id in ids {
        match resolve_one(api, quality, id).await {
            Ok((track, info)) => {
                let actual_quality = info.actual_quality;
                tracks.push(EngineTrack {
                    id: id.0,
                    title: track.title.clone(),
                    artist: artist_names(&track),
                    duration_secs: track.duration_secs,
                    // O catálogo traz ISRC desde a F4/T4; a dedupe por
                    // gravação (Task 2) usa.
                    isrc: track.isrc.clone(),
                    artist_ids: track.artists.iter().map(|artist| artist.id.0).collect(),
                });
                meta.insert(
                    id.0,
                    TrackMeta {
                        title: track.title.clone(),
                        artist: artist_names(&track),
                        duration_secs: track.duration_secs,
                        actual_quality,
                    },
                );
            }
            Err(error) => skipped.push((id, error.to_string())),
        }
    }
    Resolved {
        tracks,
        meta,
        skipped,
    }
}

/// Um id da fila: o catálogo e o manifesto dele.
async fn resolve_one(
    api: &TidalApi,
    quality: AudioQuality,
    id: TrackId,
) -> Result<(model::Track, model::PlaybackManifest), ApiError> {
    let track = api.track(id).await?;
    let info = api.playback_info(track.id, quality).await?;
    Ok((track, info))
}

/// O aviso das faixas que não puderam ser tocadas: a contagem e a razão
/// da primeira (legível — o `Display` do erro nunca carrega URL/token).
/// Uma linha só, mesmo com várias recusas.
fn skip_notice(skipped: &[(TrackId, String)]) -> String {
    let Some((_, reason)) = skipped.first() else {
        return "nada para tocar".into();
    };
    let noun = if skipped.len() == 1 {
        "track"
    } else {
        "tracks"
    };
    format!("{} {noun} couldn't be played: {reason}", skipped.len())
}

/// O container dos bytes de um stream BTS: FLAC vem cru (`.flac`) e o
/// AAC (LC e HE) vem em MP4 (`.m4a`) — é assim que o TIDAL serve e como
/// o TidalFast trata. O `Container::Adts` fica para streams `.aac`
/// crus, que o BTS não serve nesta fase.
fn container_of(codec: &str) -> Container {
    if codec.eq_ignore_ascii_case("flac") {
        Container::Flac
    } else {
        Container::Mp4
    }
}

/// A costura `Resolver` do motor: o manifesto de uma faixa, na hora de
/// tocá-la, sai do `playback_info` no runtime tokio da F1 — a thread do
/// motor só bloqueia até a resposta. A URL assinada carrega token:
/// nunca logada (o `TidalApi` garante).
struct TidalResolver {
    /// O slot da API corrente; o login/logout o troca.
    slot: Arc<Mutex<Option<Arc<TidalApi>>>>,
    /// O degrau escolhido para a PRÓXIMA resolução (o callback do motor
    /// o move no fim de cada faixa); o teto é a qualidade pedida.
    adaptive: Arc<Mutex<AdaptiveQuality>>,
}

impl Resolver for TidalResolver {
    fn apply_quality(&self, direction: SuggestedQuality) -> bool {
        self.adaptive
            .lock()
            .expect("qualidade adaptativa")
            .apply(direction)
    }

    fn resolve(&self, track: &EngineTrack) -> Result<ManifestSpec, FetchError> {
        // Clone curto dentro do lock; a resolução corre fora dele.
        let Some(api) = self.slot.lock().expect("slot da api").clone() else {
            return Err(FetchError::Permanent(
                "sem sessão do TIDAL; faça login".into(),
            ));
        };
        // (adaptativo) uma resolução = uma faixa: o degrau vale para ela
        // e NUNCA acima da qualidade pedida (o estado já segura o teto).
        let quality = self.adaptive.lock().expect("qualidade adaptativa").next();
        let manifest = crate::runtime::runtime().block_on(async {
            let info = api.playback_info(TrackId(track.id), quality).await?;
            Ok(match info.source {
                model::ManifestSource::Bts { url } => ManifestSpec::HttpFile {
                    url,
                    container: container_of(&info.codec),
                },
                model::ManifestSource::Dash(xml) => ManifestSpec::Dash { mpd: xml },
            })
        });
        manifest.map_err(|error: ApiError| match error {
            // 5xx e 429 são transitórios: o motor segura a faixa e
            // retenta com backoff (a mesma política do fetch de bytes).
            ApiError::Status { status, .. } if status == 429 || (500..600).contains(&status) => {
                FetchError::Transient
            }
            ApiError::RateLimited | ApiError::Network(_) => FetchError::Transient,
            // 4xx (URL vencida, remoção) e o resto são definitivos: pula.
            error => FetchError::Permanent(error.to_string()),
        })
    }
}

/// Os nomes dos artistas, como a UI mostra.
fn artist_names(track: &model::Track) -> String {
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// O fetch do app: os bytes do stream saem pela API da sessão, no runtime
/// tokio da F1 — a thread do motor só bloqueia até a resposta. A URL
/// assinada carrega token: nunca logada (o `TidalApi` garante).
struct TidalFetcher {
    /// O slot da API corrente; o login/logout o troca.
    slot: Arc<Mutex<Option<Arc<TidalApi>>>>,
}

impl Fetch for TidalFetcher {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        // Clone curto dentro do lock; o download corre fora dele.
        let Some(api) = self.slot.lock().expect("slot da api").clone() else {
            return Err(FetchError::Permanent(
                "sem sessão do TIDAL; faça login".into(),
            ));
        };
        match crate::runtime::runtime().block_on(api.get_bytes(url)) {
            Ok(bytes) => Ok(bytes),
            // 5xx e 429 são transitórios: o motor segura a faixa e retenta
            // com backoff. O 429 do stream chega como `Status` (a busca é
            // crua) e como `RateLimited` pelo pipeline — os dois seguram.
            Err(ApiError::Status { status, .. })
                if status == 429 || (500..600).contains(&status) =>
            {
                Err(FetchError::Transient)
            }
            Err(ApiError::RateLimited | ApiError::Network(_)) => Err(FetchError::Transient),
            // 4xx (URL vencida, remoção) e o resto são definitivos: pula.
            Err(error) => Err(FetchError::Permanent(error.to_string())),
        }
    }
}

/// A fábrica das plataformas sem backend nesta fase (a F5 traz os
/// demais): toda abertura falha e o motor fica parado.
#[cfg(not(target_os = "linux"))]
struct NoAudio;

#[cfg(not(target_os = "linux"))]
impl OutputFactory for NoAudio {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        Err(OutputError::Unavailable(
            "sem saída de áudio nesta plataforma".into(),
        ))
    }

    fn name(&self) -> &'static str {
        "no-audio"
    }
}

#[cfg(test)]
mod tests;
