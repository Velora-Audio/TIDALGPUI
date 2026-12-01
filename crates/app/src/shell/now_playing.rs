//! O now playing do TIDAL: a tela cheia que sobe sobre o player bar com a
//! capa grande, o fundo animado e as abas Similar tracks / Credits / Lyrics.
//!
//! Geometria com pílulas de 30 px, créditos, cards de rádio e "Suggested
//! tracks"; fundo animado com giro 360°/min, costa de 30° na pausa, escala
//! 1.18→1.26, fade de .65 s e a opção COLOR.
//!
//! Decisões:
//! - **Fundo**: o GPUI 0.3.14 não tem filtro de imagem nem transformação
//!   afim para `img`/`div`. A capa é desfocada fora da thread da UI e vira
//!   uma tira de rotação pré-renderizada (ver `backdrop.rs`); a escala é o
//!   tamanho do elemento e o fade é uma `Animation` de opacidade.
//! - **Aba Lyrics**: só aparece quando a faixa tem palavras (ou enquanto a
//!   busca está a caminho/falhou, para a aba poder dizer o que houve); o
//!   conteúdo é SINCRONIZADO com a posição: linha ativa, clique
//!   busca, ♪ nas vazias, instrumental some com a aba, seguidor com spring
//!   ω=11 e linha a 25% do topo, pausa manual + botão Sync, `rtl` à direita.
//! - **Painel lateral de letras**: o
//!   botão "Lyrics panel" encaixa as mesmas letras à direita da página
//!   (`lyrics_panel`, montado pela shell). Aba e painel passam pelo mesmo
//!   `synced_lyrics` (linha ativa, spring, clique-busca); cada superfície
//!   tem o próprio `LyricsFollower`. O Esc fecha o painel por último.
//! - **Tilt da capa**: o GPUI não inclina imagens; o ponteiro desloca a
//!   capa em até 6 px (parallax), o mais próximo do tilt do TIDAL.
//! - **Data loading** é guardado pela geração da faixa: uma resposta de
//!   letra/crédito/rádio/capa de uma faixa anterior é descartada.

pub(crate) mod backdrop;
mod video_cover;

#[cfg(test)]
mod tests;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use desktop_platform::paths::AppDirs;
use gpui_kit::base::{Easing, Transition};
use gpui_kit::base::{ElementExt, TestSupportExt, box_shadow, transition};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::v_flex;
use gpui_kit::component::{Icon, IconName, Selectable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Bounds, BoxShadow, Context, Entity, Global,
    InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, ObjectFit, ParentElement, Pixels,
    Render, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Task, Window, div, img, linear_color_stop, linear_gradient, point,
    px,
};
use tidalgpui_model as model;

use crate::error_text::api_error_text;
use crate::gpu::FpsMeter;
use crate::lyrics::{FollowState, LyricsQuery, LyricsService, failure_notice};
use crate::messages;
use crate::player::{Player, PlayerState};
use crate::router::{RadioSeed, Route, Router};
use crate::runtime;
use crate::session::Session;
use crate::settings::{PlayerBackground, Settings};
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::track_menu::{self, TrackMenu};
use super::{icon, with_text_style};

/// A capa sozinha ocupa 2/3 da altura útil (720 num view de 1079).
const COVER_HEIGHT_SHARE: f32 = 0.667;
/// Com uma aba, a capa é metade da largura menos 320 (682 em 2000).
const COVER_TAB_WIDTH_OFFSET: f32 = 320.0;
const COVER_TAB_HEIGHT_SHARE: f32 = 0.632;
/// Abaixo disto a capa some e a aba ocupa a coluna inteira (TIDAL: 1000
/// com o painel da fila aberto).
const NO_COVER_BELOW: f32 = 160.0;
/// A pílula da aba: 30 de altura, 14/20 w600 (referência).
const TAB_HEIGHT: f32 = 30.0;
/// Distância do topo para a fileira de pílulas.
const HEADER_TOP: f32 = 12.0;
/// O vão entre a capa e a coluna da aba: 128 − 1.88% da largura.
const COVER_GAP_BASE: f32 = 128.0;
/// A margem direita da coluna da aba: 12.15% da largura.
const CONTENT_RIGHT_SHARE: f32 = 0.1215;
/// A coluna da aba começa em 42.25% da largura + 171 px (x 1016 em 2000).
const CONTENT_LEFT_SHARE: f32 = 0.4225;
const CONTENT_LEFT_OFFSET: f32 = 171.0;
/// O teto da coluna de conteúdo (900 de palavras).
const CONTENT_MAX_WIDTH: f32 = 900.0;

/// 360°/min = 6°/s; a costa da pausa é 30° em 1.5 s ease-out.
const SPIN_DEGREES_PER_SECOND: f32 = 6.0;
const COAST_DEGREES: f32 = 30.0;
const COAST_SECONDS: f32 = 1.5;
/// O fade da capa nova sobre a velha.
const COVER_FADE: Duration = Duration::from_millis(650);
/// A escala do fundo tocando e pausado (referência).
const SCALE_PLAYING: f32 = 1.26;
const SCALE_PAUSED: f32 = 1.18;

const TAB_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
const SECTION_TITLE: typography::TextStyle = typography::TextStyle {
    size: 19.0,
    line_height: 26.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};
const ROLE_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};
const CREDIT_NAME: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};
const SUGGESTED_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};
const LYRIC_LINE: typography::TextStyle = typography::TextStyle {
    size: 20.0,
    line_height: 32.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};
/// A altura aproximada de uma linha de letra (texto 32 + vão 8): o passo
/// do seguidor até a linha ativa.
const LYRIC_ROW_HEIGHT: f32 = 40.0;
/// O respiro no topo da lista de letras (a primeira linha já nasce perto
/// do descanso de 25%).
const LYRIC_TOP_PAD: f32 = 20.0;
/// A transição da linha: .46 s após 90 ms (a curva da referência).
const LYRIC_TRANSITION: Duration = Duration::from_millis(550);

/// O now playing publicado para os itens de menu (*Credits*).
struct Shared(Entity<NowPlaying>);

impl Global for Shared {}

/// Publica o now playing da shell para [`show_credits`].
pub(super) fn install(now_playing: &Entity<NowPlaying>, cx: &mut App) {
    cx.set_global(Shared(now_playing.clone()));
}

/// O item *Credits* do menu da faixa: abre o now playing na aba Credits.
pub(super) fn show_credits(cx: &mut App) {
    let Some(shared) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) else {
        return;
    };
    shared.update(cx, |now, cx| {
        if now.player.read(cx).current_track().is_none() {
            return;
        }
        now.tab = NowPlayingTab::Credits;
        now.player
            .update(cx, |player, cx| player.set_now_playing_open(true, cx));
        cx.notify();
    });
}

/// As três abas do now playing (a Lyrics pode não existir na faixa).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NowPlayingTab {
    Similar,
    Credits,
    Lyrics,
}

impl NowPlayingTab {
    fn slug(self) -> &'static str {
        match self {
            NowPlayingTab::Similar => "similar",
            NowPlayingTab::Credits => "credits",
            NowPlayingTab::Lyrics => "lyrics",
        }
    }

    fn label(self) -> &'static str {
        match self {
            NowPlayingTab::Similar => messages::SIMILAR_TRACKS.text(),
            NowPlayingTab::Credits => messages::CREDITS.text(),
            NowPlayingTab::Lyrics => messages::LYRICS.text(),
        }
    }
}

/// O estado de uma busca da tela (sem geração: a geração é da entidade e
/// envolve TODAS as buscas da faixa).
#[derive(Clone, Debug, PartialEq)]
enum DataState<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// A posição calculada da capa e da coluna de conteúdo, em pixels lógicos.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PlacementRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    cover: Option<PlacementRect>,
    content: Option<PlacementRect>,
}

/// O layout medido do TIDAL: a capa
/// sozinha centralizada, ou a capa à esquerda e a coluna da aba à direita.
fn place(width: f32, height: f32, chrome: f32, content_bottom: f32, tab: bool) -> Placement {
    let top = chrome;
    let view_height = (height - top).max(0.0);
    let centre_y = top + view_height / 2.0;
    if !tab {
        let side = (view_height * COVER_HEIGHT_SHARE)
            .min((width - 210.0).max(0.0))
            .max(0.0);
        return Placement {
            cover: Some(PlacementRect {
                x: (width - side) / 2.0,
                y: centre_y - side / 2.0,
                width: side,
                height: side,
            }),
            content: None,
        };
    }
    let margin = width * CONTENT_RIGHT_SHARE;
    let side = (width * 0.5 - COVER_TAB_WIDTH_OFFSET)
        .min(view_height * COVER_TAB_HEIGHT_SHARE)
        .max(0.0);
    let gap = COVER_GAP_BASE - width * 0.0188;
    let default_left = width * CONTENT_LEFT_SHARE + CONTENT_LEFT_OFFSET;
    let (cover, content_left) = if side < NO_COVER_BELOW {
        (None, 58.0)
    } else {
        (
            Some(PlacementRect {
                x: default_left - gap - side,
                y: centre_y - side / 2.0,
                width: side,
                height: side,
            }),
            default_left,
        )
    };
    let content_right = (width - margin).min(content_left + CONTENT_MAX_WIDTH);
    Placement {
        cover,
        content: Some(PlacementRect {
            x: content_left,
            y: top + TAB_HEIGHT + 22.0 + 44.0,
            width: (content_right - content_left).max(0.0),
            height: (content_bottom - (top + TAB_HEIGHT + 22.0 + 44.0)).max(0.0),
        }),
    }
}

/// O retângulo das letras em tela cheia: a janela toda, abaixo da fileira
/// do topo, com 10% de margem de cada lado.
///
/// **Desvio do inventário** (c-reproducao §10): o texto não cresce com a
/// largura (28–42 px); o seguidor de letras mede as linhas em altura fixa
/// (`LYRIC_ROW_HEIGHT`), então a tela cheia só dá mais espaço ao mesmo
/// texto.
fn fullscreen_lyrics_rect(width: f32, content_bottom: f32) -> PlacementRect {
    let top = HEADER_TOP + TAB_HEIGHT + 22.0;
    PlacementRect {
        x: width * 0.1,
        y: top,
        width: width * 0.8,
        height: (content_bottom - top).max(0.0),
    }
}

/// O now playing: uma entidade viva que observa o player e as configurações.
pub struct NowPlaying {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    tab: NowPlayingTab,
    /// A faixa atual (o id vem do player; os metadados completos da API).
    track_id: Option<model::TrackId>,
    /// O último id visto no player: a troca (inclusive para `None`, ao
    /// parar) reinicia as buscas e o fundo.
    player_track: Option<model::TrackId>,
    /// A faixa entrou sem API (login ainda a caminho): a próxima
    /// notificação com sessão de pé dispara a busca.
    track_pending: bool,
    track: Option<model::Track>,
    track_error: Option<String>,
    album: Option<model::Album>,
    lyrics: DataState<Option<model::Lyrics>>,
    credits: DataState<Vec<model::Credit>>,
    suggested: DataState<Vec<model::Track>>,
    /// A geração da faixa: toda resposta de outra geração é descartada.
    generation: u64,
    /// O fundo da faixa atual e o anterior durante o fade de .65 s.
    backdrop: Option<backdrop::Backdrop>,
    previous_backdrop: Option<backdrop::Backdrop>,
    backdrop_started: Option<Instant>,
    /// O relógio do giro (mutado no render, fora da thread de tasks).
    angle: f32,
    playing: bool,
    coast: Option<Coast>,
    last_frame: Instant,
    /// Os quadros da animação: a média sai no log a cada 10 s.
    fps: FpsMeter,
    /// O deslocamento do parallax da capa (até 6 px).
    cover_tilt: (f32, f32),
    cover_bounds: Option<Bounds<Pixels>>,
    /// O decodificador H.264 da sessão (sondado uma vez: a OpenH264 não
    /// entra nem sai em voo). Decide o loop da capa animada no `big_cover`.
    cover_decoder: Option<bool>,
    /// A tira do loop mudo sobre a capa (só com o gate pedindo a URL que
    /// a gerou; fora disso, só a fixa).
    cover_loop: Option<video_cover::CoverLoop>,
    /// A URL em baixa (a guarda evita um download por quadro pintado).
    cover_loop_loading: Option<String>,
    /// A URL que falhou (baixa ou decode vazio): não tenta de novo
    /// enquanto o gate pedir a mesma — cada `notify` do `Settings`
    /// baixava e decodificava o mp4 outra vez.
    cover_loop_failed: Option<String>,
    /// O último gate visto (`None` sem URL): mudou, a falha sai e a URL
    /// nova pode tentar de novo.
    cover_loop_gate: Option<String>,
    /// A baixa em voo do loop (task própria: soltar cancela o `await`; o
    /// `cancel` aposenta o decode no `spawn_blocking` entre um NAL e
    /// outro, em vez de decodificar 60 quadros à toa na troca de faixa).
    cover_loop_task: Option<Task<()>>,
    cover_loop_cancel: Option<Arc<AtomicBool>>,
    /// O dono do timer do loop: cada `apply` gera um token novo e só o
    /// timer com o token atual avança; o antigo sai sem tocar na tira nova
    /// (sem isso, dois timers dobrariam a cadência a cada reaplicação).
    cover_loop_timer: u64,
    /// O timer em task própria: fechou ou pausou, a task sai (em vez de
    /// notificar 30×/s à toa); abriu e tocou, o `refresh` recria.
    cover_loop_timer_task: Option<Task<()>>,
    /// O seguidor das letras da aba.
    tab_lyrics: LyricsFollower,
    /// O seguidor do painel lateral de letras (rola e pausa por conta
    /// própria; a sincronia é a mesma da aba).
    panel_lyrics: LyricsFollower,
    /// O painel lateral de letras, encaixado à direita da página.
    lyrics_panel_open: bool,
    /// As letras em tela cheia: a aba Lyrics ocupa a janela toda (sem capa
    /// e sem abas). O Esc sai daqui primeiro.
    lyrics_fullscreen: bool,
    /// Os pedidos em voo: morrem com a entidade.
    _tasks: Vec<Task<()>>,
    _player: Subscription,
    _settings: Subscription,
}

/// O seguidor de uma superfície de letras sincronizadas: seguindo ou
/// pausado pela rolagem manual (≥2 px; o botão Sync retoma), a rolagem em
/// que o spring escreve e o último passo dele.
struct LyricsFollower {
    follow: FollowState,
    scroll: ScrollHandle,
    last_step: Option<Instant>,
}

impl LyricsFollower {
    fn new() -> Self {
        Self {
            follow: FollowState::following(),
            scroll: ScrollHandle::new(),
            last_step: None,
        }
    }

    fn reset(&mut self) {
        self.follow.resume();
        self.last_step = None;
    }
}

/// Onde as letras aparecem: a aba do now playing ou o painel lateral. As
/// duas usam a mesma renderização (linha ativa, spring, clique-busca).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LyricsSurface {
    Tab,
    Panel,
}

impl LyricsSurface {
    /// O prefixo dos ids das linhas, dos estados e do botão Sync.
    fn prefix(self) -> &'static str {
        match self {
            Self::Tab => "np-lyrics",
            Self::Panel => "lyrics-panel",
        }
    }

    fn column_id(self) -> &'static str {
        match self {
            Self::Tab => "np-lyrics",
            Self::Panel => "lyrics-panel-lines",
        }
    }

    fn content_id(self) -> &'static str {
        match self {
            Self::Tab => "np-tab-content",
            Self::Panel => "lyrics-panel-content",
        }
    }
}

/// A largura do painel lateral de letras.
const LYRICS_PANEL_WIDTH: f32 = 360.0;
/// A faixa de título do painel lateral.
const LYRICS_PANEL_HEAD: f32 = 48.0;

#[derive(Clone, Copy)]
struct Coast {
    from: f32,
    started: Instant,
}

impl NowPlaying {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let player_subscription = cx.observe(&player, |this, _, cx| this.sync_player(cx));
        let settings_subscription = cx.observe(&settings, |this, _, cx| {
            // Ligar "Capas animadas" com o álbum parado baixa o loop; a
            // URL que falhou segue bloqueada (o gate igual não tenta de
            // novo) e o timer respeita a vitrine.
            this.maybe_load_cover_loop(cx);
            this.refresh_cover_loop_timer(cx);
            cx.notify();
        });
        let mut this = Self {
            session,
            router,
            player,
            settings,
            dirs,
            tab: NowPlayingTab::Similar,
            track_id: None,
            player_track: None,
            track_pending: false,
            track: None,
            track_error: None,
            album: None,
            lyrics: DataState::Ready(None),
            credits: DataState::Loading,
            suggested: DataState::Loading,
            generation: 0,
            backdrop: None,
            previous_backdrop: None,
            backdrop_started: None,
            angle: 0.0,
            playing: false,
            coast: None,
            last_frame: Instant::now(),
            fps: FpsMeter::new(),
            cover_tilt: (0.0, 0.0),
            cover_bounds: None,
            cover_decoder: None,
            cover_loop: None,
            cover_loop_loading: None,
            cover_loop_failed: None,
            cover_loop_gate: None,
            cover_loop_task: None,
            cover_loop_cancel: None,
            cover_loop_timer: 0,
            cover_loop_timer_task: None,
            tab_lyrics: LyricsFollower::new(),
            panel_lyrics: LyricsFollower::new(),
            lyrics_panel_open: false,
            lyrics_fullscreen: false,
            _tasks: Vec::new(),
            _player: player_subscription,
            _settings: settings_subscription,
        };
        this.sync_player(cx);
        this
    }

    /// O fundo pedido nas configurações.
    fn background(&self, cx: &Context<Self>) -> PlayerBackground {
        self.settings.read(cx).player_background
    }

    /// O player mudou (faixa, play/pause): a faixa nova abre as buscas; a
    /// pausa dispara a costa de 30°.
    fn sync_player(&mut self, cx: &mut Context<Self>) {
        let state = self.player.read(cx).state().clone();
        let playing = matches!(state, PlayerState::Playing { paused: false, .. });
        if self.playing && !playing {
            self.coast = Some(Coast {
                from: self.angle,
                started: Instant::now(),
            });
        } else if !self.playing
            && playing
            && let Some(coast) = self.coast.take()
        {
            let elapsed = coast.started.elapsed().as_secs_f32() / COAST_SECONDS;
            self.angle = coast.from + COAST_DEGREES * ease_out_cubic(elapsed.min(1.0));
        }
        self.playing = playing;
        let id = self.player.read(cx).current_track();
        if id != self.player_track {
            self.player_track = id;
            self.track_id = id;
            self.generation = self.generation.wrapping_add(1);
            self.track = None;
            self.track_error = None;
            self.track_pending = false;
            self.album = None;
            self.lyrics = DataState::Loading;
            self.credits = DataState::Loading;
            self.suggested = DataState::Loading;
            self.tab = NowPlayingTab::Similar;
            release_backdrop(self.previous_backdrop.take(), cx);
            release_backdrop(self.backdrop.take(), cx);
            self.backdrop_started = None;
            self.angle = 0.0;
            self.coast = None;
            self.cover_tilt = (0.0, 0.0);
            // A tira e a baixa em voo ficam: no mesmo álbum, o gate novo é
            // o mesmo e nada pisca nem baixa de novo; com álbum novo, a
            // resolução do álbum decide (mantém ou solta).
            self.tab_lyrics.reset();
            self.panel_lyrics.reset();
            if let Some(id) = id {
                self.load_track(id, cx);
            }
        } else if self.track_pending && self.session.read(cx).api().is_some() {
            // O login chegou depois de a faixa entrar: a busca começa agora.
            self.track_pending = false;
            if let Some(id) = self.track_id {
                self.load_track(id, cx);
            }
        }
        // O play/pause e o abrir/fechar ligam e desligam o timer do loop.
        self.refresh_cover_loop_timer(cx);
        cx.notify();
    }

    /// Busca a faixa completa (artistas, álbum e capa) com a geração
    /// corrente; depois dispara as buscas que dependem dela.
    fn load_track(&mut self, id: model::TrackId, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            // Sem API: a tela fica no estado de carregamento e a próxima
            // notificação com sessão de pé dispara a busca.
            self.track_pending = true;
            return;
        };
        self.track_pending = false;
        let generation = self.generation;
        let task = cx.spawn(async move |this, cx| {
            let result = runtime::spawn(async move { api.track(id).await })
                .await
                .map_err(|_| messages::TRACK_CRASHED.text().to_string())
                .and_then(|result| result.map_err(|error| api_error_text(&error)));
            let _ = this.update(cx, |now, cx| now.apply_track(generation, id, result, cx));
        });
        self._tasks.push(task);
    }

    fn apply_track(
        &mut self,
        generation: u64,
        id: model::TrackId,
        result: Result<model::Track, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation || self.track_id != Some(id) {
            return;
        }
        match result {
            Ok(track) => {
                // Sem álbum na faixa, nenhum `videoCover` virá: solta a
                // tira velha aqui; com álbum, a resolução dele decide.
                if track.album.is_none() {
                    self.clear_cover_loop(cx);
                }
                self.track = Some(track);
                self.load_extras(cx);
            }
            Err(notice) => {
                self.track_error = Some(notice);
                self.lyrics = DataState::Failed(messages::TRACK_NOT_LOADED.text().into());
                self.credits = DataState::Failed(messages::TRACK_NOT_LOADED.text().into());
                self.suggested = DataState::Failed(messages::TRACK_NOT_LOADED.text().into());
            }
        }
        cx.notify();
    }

    /// As buscas por faixa: letras, créditos, álbum (Released/Label), rádio
    /// (Suggested tracks) e o fundo. Todas guardadas pela geração.
    fn load_extras(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.track.clone() else {
            return;
        };
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let generation = self.generation;
        let id = track.id;

        // Letras: o TIDAL primeiro; sem ele, o LRCLIB com o cache de 30
        // dias. O host do LRCLIB nunca recebe tokens do TIDAL
        // (cliente próprio, sem auth); os logs levam só host+caminho.
        let lyrics_api = Arc::clone(&api);
        let lyrics_cache = self.dirs.clone().map(|dirs| dirs.cache.join("lyrics"));
        let lyrics_meta = self.track.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = runtime::spawn(async move {
                let query = lyrics_meta.as_ref().map(|track| {
                    let artist = track
                        .artists
                        .first()
                        .map(|artist| artist.name.clone())
                        .unwrap_or_default();
                    let album = track
                        .album
                        .as_ref()
                        .map(|album| album.title.clone())
                        .unwrap_or_default();
                    LyricsQuery::new(
                        artist,
                        track.title.clone(),
                        album,
                        track.duration_secs.saturating_mul(1000),
                    )
                });
                match (query, lyrics_cache) {
                    // O serviço resolve: TIDAL primeiro, LRCLIB depois.
                    (Some(query), Some(cache_dir)) => LyricsService::new(cache_dir)
                        .resolve(&lyrics_api, id, &query)
                        .await
                        .map_err(|error| failure_notice(&error)),
                    // Sem dir de cache (só testes): o TIDAL sozinho.
                    _ => lyrics_api
                        .lyrics(id)
                        .await
                        .map_err(|error| api_error_text(&error)),
                }
            })
            .await;
            let _ = this.update(cx, |now, cx| {
                if now.generation != generation || now.track_id != Some(id) {
                    return;
                }
                now.lyrics = match result {
                    Ok(Ok(found)) => DataState::Ready(found),
                    Ok(Err(notice)) => DataState::Failed(notice),
                    Err(_) => DataState::Failed(messages::LYRICS_CRASHED.text().into()),
                };
                cx.notify();
            });
        });
        self._tasks.push(task);

        // Créditos da faixa.
        let credits_api = Arc::clone(&api);
        let task = cx.spawn(async move |this, cx| {
            let result = runtime::spawn(async move { credits_api.track_credits(id).await }).await;
            let _ = this.update(cx, |now, cx| {
                if now.generation != generation || now.track_id != Some(id) {
                    return;
                }
                now.credits = match result {
                    Ok(Ok(credits)) => DataState::Ready(credits),
                    Ok(Err(error)) => DataState::Failed(api_error_text(&error)),
                    Err(_) => DataState::Failed(messages::CREDITS_CRASHED.text().into()),
                };
                cx.notify();
            });
        });
        self._tasks.push(task);

        // O álbum: a capa grande, o Released e o Label.
        if let Some(album) = track.album.as_ref().map(|album| album.id) {
            let album_api = Arc::clone(&api);
            let task = cx.spawn(async move |this, cx| {
                let result = runtime::spawn(async move { album_api.album(album).await }).await;
                let _ = this.update(cx, |now, cx| {
                    if now.generation != generation || now.track_id != Some(id) {
                        return;
                    }
                    if let Ok(Ok(album)) = result {
                        now.album = Some(album);
                        // O uuid do `videoCover` chegou: mantém a tira do
                        // mesmo álbum ou baixa a do novo.
                        now.resolver_loop_do_album(cx);
                        cx.notify();
                    }
                });
            });
            self._tasks.push(task);
        }

        // A rádio da faixa: "Suggested tracks" e a semente do card.
        let radio_api = Arc::clone(&api);
        let task = cx.spawn(async move |this, cx| {
            let result = runtime::spawn(async move { radio_api.track_radio(id, 10).await }).await;
            let _ = this.update(cx, |now, cx| {
                if now.generation != generation || now.track_id != Some(id) {
                    return;
                }
                now.suggested = match result {
                    Ok(Ok(tracks)) => DataState::Ready(tracks),
                    Ok(Err(error)) => DataState::Failed(api_error_text(&error)),
                    Err(_) => DataState::Failed(messages::RADIO_CRASHED.text().into()),
                };
                cx.notify();
            });
        });
        self._tasks.push(task);

        // O fundo (só com capa; os testes sem capa não tocam a rede).
        if let Some(cover) = track.album.and_then(|album| album.cover) {
            self.load_backdrop(cover, cx);
        }
        // A próxima da fila aquece o cache: a troca não paga rede.
        self.prefetch_next_cover(cx);
    }

    /// Aquece o cache com a capa da próxima faixa (a enfileirada à mão
    /// primeiro, senão a continuação do contexto): a troca de faixa pinta
    /// a capa do disco.
    fn prefetch_next_cover(&self, cx: &App) {
        let next = {
            let player = self.player.read(cx);
            let view = player.whole_queue();
            view.queued
                .first()
                .or_else(|| view.next_up.first())
                .cloned()
        };
        let Some(row) = next else {
            return;
        };
        let url = {
            let player = self.player.read(cx);
            player
                .queue_row_track(&row)
                .album
                .and_then(|album| album.cover)
                .map(|cover| {
                    cover.url(
                        crate::image_cache::MAX_COVER_PX,
                        crate::image_cache::MAX_COVER_PX,
                    )
                })
        };
        if let Some(url) = url {
            crate::image_cache::prefetch(vec![url]);
        }
    }

    /// Baixa a capa (na máxima do cache de disco), desfoca/satura e monta
    /// a tira de rotação fora da thread da UI; a resposta de uma geração
    /// velha é descartada. A desfocada pronta sai do cache sem rede nem
    /// blur; senão, a original baixa uma vez e a desfocada é guardada
    /// para as próximas trocas.
    fn load_backdrop(&mut self, cover: model::Image, cx: &mut Context<Self>) {
        let generation = self.generation;
        let url = cover.url(256, 256);
        let task = cx.spawn(async move |this, cx| {
            let prepared = runtime::spawn(async move {
                // Os bytes originais (cache em disco ou rede): a tinta da
                // opção COLOR sai deles, não do jpeg desfocado.
                let bytes = match crate::image_cache::global().cloned() {
                    Some(cache) => cache
                        .fetch(&url)
                        .await
                        .and_then(|caminho| std::fs::read(caminho).ok()),
                    None => reqwest::get(&url)
                        .await
                        .ok()?
                        .bytes()
                        .await
                        .ok()
                        .map(|corpo| corpo.to_vec()),
                }?;
                let tint = backdrop::accent_tint(&bytes).unwrap_or(media::TINT_FALLBACK);
                if let Some(tira) = crate::image_cache::global()
                    .and_then(|cache| cache.get_blurred(&url))
                    .and_then(|caminho| std::fs::read(caminho).ok())
                    .and_then(|jpeg| image::load_from_memory(&jpeg).ok())
                    .map(|imagem| imagem.to_rgba8())
                {
                    return tokio::task::spawn_blocking(move || backdrop::assemble(tira, tint))
                        .await
                        .ok();
                }
                let (jpeg, tira) = tokio::task::spawn_blocking(move || {
                    let tira = backdrop::prepare(&bytes)?;
                    let jpeg = backdrop::desfocada_jpeg(&bytes)?;
                    Some((jpeg, tira))
                })
                .await
                .ok()??;
                if let Some(cache) = crate::image_cache::global() {
                    let _ = cache.store_blurred(&url, &jpeg);
                }
                Some(tira)
            })
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |now, cx| {
                if now.generation != generation {
                    return;
                }
                if let Some(prepared) = prepared {
                    release_backdrop(now.previous_backdrop.take(), cx);
                    now.previous_backdrop = now.backdrop.take();
                    now.backdrop_started = Some(Instant::now());
                    now.backdrop = Some(prepared);
                    cx.notify();
                }
            });
        });
        self._tasks.push(task);
    }

    /// A URL do loop mudo pedida agora: "Capas animadas" ligada + uuid da
    /// `videoCover` + decodificador por perto. O `render` só mostra a tira
    /// quando ela ainda é esta URL.
    fn cover_loop_url(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let decoder = *self
            .cover_decoder
            .get_or_insert_with(video_cover::decoder_present);
        video_cover::loop_url(
            self.album
                .as_ref()
                .and_then(|album| album.video_cover.as_deref()),
            self.settings.read(cx).animated_covers,
            decoder,
            video_cover::COVER_LOOP_PX,
        )
    }

    /// Aposenta a baixa em voo: a task sai daqui (o `await` pendente é
    /// cancelado) e o decode para no próximo NAL (o `spawn_blocking`
    /// solto seguiria decodificando à toa).
    fn aposentar_baixa(&mut self) {
        if let Some(cancel) = self.cover_loop_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.cover_loop_task = None;
        self.cover_loop_loading = None;
    }

    /// O álbum resolveu (ou sumiu): com a mesma URL da tira, mantém tudo
    /// (sem piscar nem baixar de novo); senão, solta a tira e a baixa
    /// velha e pede a URL nova.
    fn resolver_loop_do_album(&mut self, cx: &mut Context<Self>) {
        let wanted = self.cover_loop_url(cx);
        let mesma = match (&self.cover_loop, &wanted) {
            (Some(tira), Some(url)) => tira.url() == url,
            _ => false,
        };
        if !mesma {
            self.clear_cover_loop(cx);
        }
        if wanted.is_some() {
            self.maybe_load_cover_loop(cx);
        }
        self.refresh_cover_loop_timer(cx);
    }

    /// Baixa o mp4 do loop e decodifica fora da thread da UI; a resposta
    /// com o gate mudado é descartada no `apply` (a validade é a URL, não
    /// a geração: no mesmo álbum, a baixa atravessa a troca de faixa). A
    /// URL que já falhou não tenta de novo enquanto o gate pedir a mesma.
    fn maybe_load_cover_loop(&mut self, cx: &mut Context<Self>) {
        let gate = self.cover_loop_url(cx);
        if gate != self.cover_loop_gate {
            self.cover_loop_failed = None;
        }
        self.cover_loop_gate = gate.clone();
        let Some(url) = gate else {
            return;
        };
        if self.cover_loop_failed.as_deref() == Some(url.as_str()) {
            return;
        }
        if self
            .cover_loop
            .as_ref()
            .is_some_and(|loop_| loop_.url() == url)
        {
            return;
        }
        if self.cover_loop_loading.as_deref() == Some(url.as_str()) {
            return;
        }
        // URL nova: a baixa velha sai (a task e o decode param) e outra
        // começa no lugar.
        self.aposentar_baixa();
        self.cover_loop_loading = Some(url.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cover_loop_cancel = Some(cancel.clone());
        let cancel_update = cancel.clone();
        let download_url = url.clone();
        let task = cx.spawn(async move |this, cx| {
            let images = runtime::spawn(async move {
                // O mp4 sai do cache (na máxima) ou baixa uma vez e guarda.
                let bytes = match crate::image_cache::global().cloned() {
                    Some(cache) => cache
                        .fetch(&download_url)
                        .await
                        .and_then(|caminho| std::fs::read(caminho).ok()),
                    None => reqwest::get(download_url)
                        .await
                        .ok()?
                        .bytes()
                        .await
                        .ok()
                        .map(|corpo| corpo.to_vec()),
                }?;
                tokio::task::spawn_blocking(move || {
                    let mut decoder = tidalgpui_engine::h264::Decoder::load()?;
                    let frames = video_cover::decode_loop_frames_cancelavel(
                        |chunk| {
                            if cancel.load(Ordering::Relaxed) {
                                return Err(tidalgpui_engine::h264::H264Error::Unsupported);
                            }
                            decoder.decode(chunk)
                        },
                        &bytes,
                        &cancel,
                    );
                    Some(video_cover::loop_images(frames))
                })
                .await
                .ok()?
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
            let _ = this.update(cx, |now, cx| {
                if cancel_update.load(Ordering::Relaxed) {
                    return;
                }
                now.apply_cover_loop_inner(url, images, cx);
            });
        });
        self.cover_loop_task = Some(task);
    }

    /// Guarda a tira do loop se o gate ainda pede esta URL (senão, a
    /// resposta tardia é descartada e segue a fixa); vazio marca a falha.
    /// Quem chama em teste injeta os quadros sem passar pela rede.
    #[cfg(test)]
    pub(super) fn apply_cover_loop(
        &mut self,
        url: String,
        images: Vec<Arc<gpui_kit::RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        self.apply_cover_loop_inner(url, images, cx);
    }

    /// O `apply` da produção: a baixa do mp4 chega pelo mesmo caminho.
    fn apply_cover_loop_inner(
        &mut self,
        url: String,
        images: Vec<Arc<gpui_kit::RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        // Só limpa a guarda da URL que chegou: resposta velha não cancela
        // a guarda de uma baixa nova em voo.
        if self.cover_loop_loading.as_deref() == Some(url.as_str()) {
            self.cover_loop_loading = None;
        }
        let wanted = self.cover_loop_url(cx);
        if wanted.as_deref() != Some(url.as_str()) {
            return;
        }
        if images.is_empty() {
            // O mp4 não rendeu quadros (bytes inválidos ou decode vazio):
            // marca a falha para o próximo `notify` não baixar de novo.
            self.cover_loop_failed = Some(url);
            return;
        }
        self.cover_loop_failed = None;
        if let Some(old) = self.cover_loop.take() {
            release_cover_loop(old, cx);
        }
        self.cover_loop = Some(video_cover::CoverLoop::new(url, images));
        // A tira nova pede o timer (só com a vitrine aberta e tocando).
        self.refresh_cover_loop_timer(cx);
        cx.notify();
    }

    /// Deixa o timer do jeito que a vitrine pede: com a tira, aberto e
    /// tocando, uma task roda; senão, a task sai e nada notifica (antes,
    /// cada batida repintava a janela inteira 30×/s até fechada).
    fn refresh_cover_loop_timer(&mut self, cx: &mut Context<Self>) {
        let quer =
            self.cover_loop.is_some() && self.playing && self.player.read(cx).now_playing_open();
        if quer && self.cover_loop_timer_task.is_none() {
            // Token novo: o timer antigo sai na próxima batida sem tocar
            // na tira nova; só o timer deste `refresh` avança.
            self.cover_loop_timer = self.cover_loop_timer.wrapping_add(1);
            let timer = self.cover_loop_timer;
            self.spawn_cover_loop_timer(cx, timer);
        } else if !quer {
            self.cover_loop_timer = self.cover_loop_timer.wrapping_add(1);
            self.cover_loop_timer_task = None;
        }
    }

    /// O timer do loop: a cada 1/fps avança um quadro e repinta, só com a
    /// vitrine aberta e tocando (fechou ou pausou, descansa sem notificar;
    /// o `refresh` aposenta a task). O timer sem o token atual sai sem
    /// tocar em nada (é o de uma tira já trocada).
    fn spawn_cover_loop_timer(&mut self, cx: &mut Context<Self>, timer: u64) {
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs_f64(1.0 / video_cover::LOOP_FPS))
                    .await;
                let keep = this
                    .update(cx, |now, cx| {
                        if now.cover_loop_timer != timer {
                            return false;
                        }
                        if now.cover_loop.is_none() {
                            return false;
                        }
                        // Fora da vitrine, descansa sem notificar (a troca
                        // de álbum no meio resolve: mantém ou solta a tira).
                        if !now.playing || !now.player.read(cx).now_playing_open() {
                            return true;
                        }
                        let tira_url = now.cover_loop.as_ref().map(|tira| tira.url().to_string());
                        let wanted = now.cover_loop_url(cx);
                        if wanted.as_deref() != tira_url.as_deref() {
                            return true;
                        }
                        if let Some(tira) = now.cover_loop.as_mut() {
                            tira.advance();
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
            let _ = this.update(cx, |now, _| {
                if now.cover_loop_timer == timer {
                    now.cover_loop_timer_task = None;
                }
            });
        });
        self.cover_loop_timer_task = Some(task);
    }

    /// Solta a tira do loop (as texturas saem do atlas como no backdrop),
    /// aposenta a baixa em voo e o timer.
    fn clear_cover_loop(&mut self, cx: &mut Context<Self>) {
        if let Some(loop_) = self.cover_loop.take() {
            release_cover_loop(loop_, cx);
        }
        self.aposentar_baixa();
        self.cover_loop_timer = self.cover_loop_timer.wrapping_add(1);
        self.cover_loop_timer_task = None;
    }

    /// O atalho das letras: abre o now playing na aba Lyrics, ou o fecha se
    /// ela já está à vista. Sem faixa, nada acontece.
    pub fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
        if self.player.read(cx).current_track().is_none() {
            return;
        }
        let shown = self.player.read(cx).now_playing_open() && self.tab == NowPlayingTab::Lyrics;
        if !shown {
            self.tab = NowPlayingTab::Lyrics;
            cx.notify();
        } else {
            self.lyrics_fullscreen = false;
        }
        self.player
            .update(cx, |player, cx| player.set_now_playing_open(!shown, cx));
    }

    /// As letras estão em tela cheia?
    pub fn lyrics_fullscreen(&self) -> bool {
        self.lyrics_fullscreen
    }

    /// Liga ou desliga as letras em tela cheia (só valem com a aba Lyrics
    /// à vista; a render desliga se a aba some).
    pub fn set_lyrics_fullscreen(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.lyrics_fullscreen != on {
            self.lyrics_fullscreen = on;
            cx.notify();
        }
    }

    /// O painel lateral de letras está aberto?
    pub fn lyrics_panel_open(&self) -> bool {
        self.lyrics_panel_open
    }

    /// O botão "Lyrics panel": abre o painel encaixado ao lado da página
    /// (o now playing sai da frente para ele aparecer) ou o fecha.
    pub fn toggle_lyrics_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lyrics_panel_open = !self.lyrics_panel_open;
        if self.lyrics_panel_open {
            self.panel_lyrics.reset();
            if self.player.read(cx).now_playing_open() {
                self.close(window, cx);
            }
        }
        cx.notify();
    }

    pub fn close_lyrics_panel(&mut self, cx: &mut Context<Self>) {
        if self.lyrics_panel_open {
            self.lyrics_panel_open = false;
            cx.notify();
        }
    }

    fn follower(&mut self, surface: LyricsSurface) -> &mut LyricsFollower {
        match surface {
            LyricsSurface::Tab => &mut self.tab_lyrics,
            LyricsSurface::Panel => &mut self.panel_lyrics,
        }
    }

    /// O now playing fecha por aqui (o X, o Esc): sai das letras em tela
    /// cheia e da tela cheia da janela que ele mesmo abriu.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lyrics_fullscreen = false;
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.player
            .update(cx, |player, cx| player.set_now_playing_open(false, cx));
        cx.notify();
    }

    /// As abas disponíveis: Lyrics só com palavras (ou enquanto a busca
    /// corre/falhou, para a aba poder explicar).
    fn available_tabs(&self) -> Vec<NowPlayingTab> {
        let mut tabs = vec![NowPlayingTab::Similar, NowPlayingTab::Credits];
        let words = match &self.lyrics {
            DataState::Ready(Some(lyrics)) => !lyrics.instrumental && !lyrics.lines.is_empty(),
            DataState::Ready(None) => false,
            DataState::Loading | DataState::Failed(_) => true,
        };
        if words {
            tabs.push(NowPlayingTab::Lyrics);
        }
        tabs
    }

    /// A aba efetiva: a escolhida, se ainda existir; senão Similar.
    fn effective_tab(&self, tabs: &[NowPlayingTab]) -> NowPlayingTab {
        if tabs.contains(&self.tab) {
            self.tab
        } else {
            NowPlayingTab::Similar
        }
    }

    /// Regista um quadro de animação: a média sai no log a cada 10 s, sob
    /// `tidalgpui::perf`.
    fn tick_fps(&mut self, now: Instant) {
        if let Some(average) = self.fps.tick(now) {
            log::info!(target: "tidalgpui::perf", "fps médio {average:.1}");
        }
    }

    /// O relógio do fundo: só corre enquanto a tela está montada e algo se
    /// move (nunca um `notify` incondicional).
    fn advance_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if cx.reduce_motion() {
            self.last_frame = now;
            self.coast = None;
            return;
        }
        // Sem as capas animadas, a capa fica parada (o ângulo congela).
        let animated = self.settings.read(cx).animated_covers;
        let dt = (now - self.last_frame).as_secs_f32();
        if self.playing && animated {
            if dt >= 1.0 / 30.0 {
                self.angle = (self.angle + SPIN_DEGREES_PER_SECOND * dt) % 360.0;
                self.last_frame = now;
            }
            self.tick_fps(now);
            window.request_animation_frame();
        } else if self.playing {
            self.last_frame = now;
        } else if let Some(coast) = self.coast {
            if !animated {
                self.coast = None;
                self.last_frame = now;
            } else {
                let elapsed = (now - coast.started).as_secs_f32() / COAST_SECONDS;
                self.angle = coast.from + COAST_DEGREES * ease_out_cubic(elapsed.min(1.0));
                if elapsed < 1.0 {
                    self.tick_fps(now);
                    window.request_animation_frame();
                } else {
                    self.coast = None;
                    self.last_frame = now;
                }
            }
        } else {
            self.last_frame = now;
        }
        if let Some(started) = self.backdrop_started
            && now.duration_since(started) > COVER_FADE
        {
            release_backdrop(self.previous_backdrop.take(), cx);
            self.backdrop_started = None;
        }
    }

    /// O fundo: a capa desfocada girando (BLUR) ou a cor média clareada
    /// (COLOR), sob os scrims radiais/verticais do TIDAL.
    fn backdrop_layer(
        &self,
        window: &mut Window,
        tidal: &Palette,
        scale: f32,
        background: PlayerBackground,
    ) -> AnyElement {
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let base = 1.6 * width.max(height) * scale;
        let mut layer = div()
            .id("np-backdrop")
            .test_support()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(tidal.window_bg);
        let color = self
            .backdrop
            .as_ref()
            .map(|backdrop| backdrop.tint)
            .unwrap_or(media::TINT_FALLBACK);
        if background == PlayerBackground::Color {
            layer = layer.bg(media::art(color));
        } else if let Some(current) = &self.backdrop {
            let left = (width - base) / 2.0;
            let top = (height - base) / 2.0;
            if let Some(previous) = &self.previous_backdrop {
                layer = layer.child(backdrop_image(
                    previous.frame(self.angle).clone(),
                    base,
                    left,
                    top,
                ));
                let fading = backdrop_image(current.frame(self.angle).clone(), base, left, top)
                    .with_animation(
                        (
                            "np-backdrop-fade",
                            self.track_id.map(|id| id.0).unwrap_or_default(),
                        ),
                        Animation::new(COVER_FADE).with_easing(ease_out_cubic),
                        |element, progress| element.opacity(progress),
                    );
                layer = layer.child(fading);
            } else {
                layer = layer.child(backdrop_image(
                    current.frame(self.angle).clone(),
                    base,
                    left,
                    top,
                ));
            }
        } else {
            // Sem capa: um degradê morno da cor padrão, sem imagem.
            layer = layer.child(div().absolute().inset_0().bg(linear_gradient(
                160.0,
                linear_color_stop(media::art(color), 0.0),
                linear_color_stop(tidal.window_bg, 1.0),
            )));
        }
        // Os scrims do TIDAL: escuro no topo, escuro no pé e um vinheta
        // radial (aproximada por sombra interna — o GPUI não tem gradiente
        // radial).
        layer
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.0,
                linear_color_stop(media::scrim(f32::from(0xd9u8) / 255.0), 0.0),
                linear_color_stop(media::scrim(0.0), 0.55),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                0.0,
                linear_color_stop(media::scrim(f32::from(0xa6u8) / 255.0), 0.0),
                linear_color_stop(media::scrim(0.0), 0.5),
            )))
            .child(div().absolute().inset_0().shadow(vec![BoxShadow {
                color: media::scrim(f32::from(0xa6u8) / 255.0),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(240.0),
                spread_radius: px(0.0),
                inset: true,
            }]))
            .into_any_element()
    }

    /// A fileira do topo: fechar, o pill Blur/Color e as abas.
    fn header(
        &self,
        tidal: &Palette,
        tabs: &[NowPlayingTab],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.effective_tab(tabs);
        let lyrics_full = self.lyrics_fullscreen && current == NowPlayingTab::Lyrics;
        let window_full = window.is_fullscreen();
        let panel_open = self.lyrics_panel_open;
        let mut tab_pills = h_flex().items_center().gap(px(space::SCALE[1]));
        for tab in tabs {
            let tab = *tab;
            let selected = current == tab;
            tab_pills = tab_pills.child(
                div()
                    .id(format!("np-tab-{}", tab.slug()))
                    .test_support()
                    .h(px(TAB_HEIGHT))
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .bg(if selected {
                        tidal.text_10
                    } else {
                        tidal.window_bg.opacity(0.0)
                    })
                    .text_color(if selected {
                        media::ink_on_light()
                    } else {
                        tidal.text_20
                    })
                    .cursor_pointer()
                    .hover(move |style| {
                        if selected {
                            style
                        } else {
                            style.bg(tidal.fill_30).text_color(tidal.text_10)
                        }
                    })
                    .on_click(cx.listener(move |now, _, _, cx| {
                        now.tab = tab;
                        cx.notify();
                    }))
                    .child(with_text_style(div().child(tab.label()), TAB_LABEL)),
            );
        }
        let background_label = match self.background(cx) {
            PlayerBackground::Blur => messages::BACKGROUND_BLUR.text(),
            PlayerBackground::Color => messages::BACKGROUND_COLOR.text(),
        };
        let settings = self.settings.clone();
        let dirs = self.dirs.clone();
        h_flex()
            .absolute()
            .top(px(HEADER_TOP))
            .left(px(18.0))
            .right(px(32.0))
            .h(px(TAB_HEIGHT))
            .items_center()
            .justify_between()
            .child(
                Button::new("np-close")
                    .ghost()
                    .tooltip(messages::CLOSE_NOW_PLAYING.text())
                    .icon(icon("arrow-down-to-line", 20.0).text_color(tidal.text_20))
                    .h(px(30.0))
                    .w(px(30.0))
                    .p_0()
                    .rounded_full()
                    .on_click(cx.listener(|now, _, window, cx| now.close(window, cx))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[4]))
                    .when(!lyrics_full, |group| {
                        group.child(
                            div()
                                .id("np-background-toggle")
                                .test_support()
                                .h(px(TAB_HEIGHT))
                                .px(px(12.0))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .border_1()
                                .border_color(tidal.divider_20)
                                .text_color(tidal.text_20)
                                .cursor_pointer()
                                .hover(|style| style.bg(tidal.fill_30).text_color(tidal.text_10))
                                .on_click(move |_, _, cx| {
                                    settings.update(cx, |settings, _| {
                                    if let Err(error) =
                                        settings.cycle_player_background(dirs.as_ref())
                                    {
                                        log::warn!(
                                            "the player background setting did not save: {error}"
                                        );
                                    }
                                });
                                })
                                .child(with_text_style(div().child(background_label), TAB_LABEL)),
                        )
                    })
                    .when(
                        !lyrics_full && tabs.contains(&NowPlayingTab::Lyrics),
                        |group| {
                            group.child(
                                Button::new("np-lyrics-panel")
                                    .ghost()
                                    .selected(panel_open)
                                    .tooltip(messages::LYRICS_PANEL.text())
                                    .icon(icon("mic", 16.0).text_color(tidal.text_20))
                                    .label(messages::LYRICS_PANEL.text())
                                    .h(px(TAB_HEIGHT))
                                    .rounded_full()
                                    .on_click(cx.listener(|now, _, window, cx| {
                                        now.toggle_lyrics_panel(window, cx)
                                    })),
                            )
                        },
                    )
                    .when(!lyrics_full, |group| group.child(tab_pills))
                    .when(current == NowPlayingTab::Lyrics, |group| {
                        group.child(
                            Button::new("np-lyrics-fullscreen")
                                .ghost()
                                .tooltip(if lyrics_full {
                                    messages::LEAVE_FULL_SCREEN.text()
                                } else {
                                    messages::FULL_SCREEN_LYRICS.text()
                                })
                                .icon(
                                    icon(if lyrics_full { "shrink" } else { "expand" }, 16.0)
                                        .text_color(tidal.text_20),
                                )
                                .h(px(30.0))
                                .w(px(30.0))
                                .p_0()
                                .rounded_full()
                                .on_click(cx.listener(move |now, _, _, cx| {
                                    now.set_lyrics_fullscreen(!lyrics_full, cx)
                                })),
                        )
                    })
                    .when(!lyrics_full, |group| {
                        group.child(
                            Button::new("np-fullscreen")
                                .ghost()
                                .tooltip(if window_full {
                                    messages::LEAVE_FULL_SCREEN.text()
                                } else {
                                    messages::FULL_SCREEN.text()
                                })
                                .icon(
                                    icon(if window_full { "shrink" } else { "expand" }, 16.0)
                                        .text_color(tidal.text_20),
                                )
                                .h(px(30.0))
                                .w(px(30.0))
                                .p_0()
                                .rounded_full()
                                .on_click(cx.listener(|_, _, window, cx| {
                                    window.toggle_fullscreen();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    /// A capa grande, quadrada e sem cantos, com a sombra do TIDAL e um
    /// parallax de até 6 px (o GPUI não inclina imagens).
    fn big_cover(
        &mut self,
        tidal: &Palette,
        rect: PlacementRect,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(track) = self.track.as_ref() else {
            return div().into_any_element();
        };
        let Some(cover) = track.album.as_ref().and_then(|album| album.cover.as_ref()) else {
            return div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .bg(tidal.surface_10)
                .shadow(vec![box_shadow(
                    0.0,
                    16.0,
                    32.0,
                    0.0,
                    media::scrim(f32::from(0x4du8) / 255.0),
                )])
                .into_any_element();
        };
        let url = cover.url(640, 640);
        // O loop mudo sobre a fixa: com "Capas animadas" ligada, o uuid da
        // `videoCover` do álbum e um decodificador por perto, o mp4 baixa
        // fora da UI, decodifica em imagens de 640 px e pinta em loop sobre
        // a fixa. A fixa pinta por baixo de todo jeito — é a base do
        // primeiro quadro na referência; sem tira pronta (ou com o gate
        // mudado), só ela aparece.
        let gate = self.cover_loop_url(cx);
        let loop_frame = match (&gate, &self.cover_loop) {
            (Some(url), Some(loop_)) if loop_.url() == url => loop_.current().cloned(),
            _ => None,
        };
        let this = cx.entity();
        let weak = this.downgrade();
        div()
            .id("np-cover")
            .test_support()
            .absolute()
            .left(px(rect.x + self.cover_tilt.0))
            .top(px(rect.y + self.cover_tilt.1))
            .w(px(rect.width))
            .h(px(rect.height))
            .shadow(vec![box_shadow(
                0.0,
                16.0,
                32.0,
                0.0,
                media::scrim(f32::from(0x4du8) / 255.0),
            )])
            .on_prepaint(move |bounds, _, cx| {
                let _ = weak.update(cx, |now, _| now.cover_bounds = Some(bounds));
            })
            .on_mouse_move(cx.listener(|now, event: &MouseMoveEvent, _, cx| {
                let Some(bounds) = now.cover_bounds else {
                    return;
                };
                let half_width = f32::from(bounds.size.width) / 2.0;
                let half_height = f32::from(bounds.size.height) / 2.0;
                if half_width <= 0.0 || half_height <= 0.0 {
                    return;
                }
                let centre = point(
                    bounds.origin.x + px(half_width),
                    bounds.origin.y + px(half_height),
                );
                now.cover_tilt = (
                    ((event.position.x - centre.x) / px(half_width)).clamp(-1.0, 1.0) * 6.0,
                    ((event.position.y - centre.y) / px(half_height)).clamp(-1.0, 1.0) * 6.0,
                );
                cx.notify();
            }))
            .child(
                crate::image_cache::cover_img(&url)
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .when_some(loop_frame, |cover, frame| {
                cover.child(
                    div()
                        .id("now-playing-cover-loop")
                        .test_support()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .size_full()
                        .child(img(frame).size_full().object_fit(ObjectFit::Cover)),
                )
            })
            .into_any_element()
    }

    /// A coluna da aba: o conteúdo escolhido, com a rolagem própria. A aba
    /// de letras tem o seguidor sincronizado (scroll próprio + botão Sync
    /// sobreposto); as outras rolam como antes.
    fn tab_panel(
        &mut self,
        tidal: &Palette,
        rect: PlacementRect,
        tab: NowPlayingTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if tab == NowPlayingTab::Lyrics {
            return self.lyrics_tab(tidal, rect, window, cx);
        }
        let content = match tab {
            NowPlayingTab::Similar => self.similar_panel(tidal, cx),
            NowPlayingTab::Credits => self.credits_panel(tidal),
            NowPlayingTab::Lyrics => div().into_any_element(),
        };
        div()
            .id("np-tab-content")
            .test_support()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(v_flex().flex_none().w_full().child(content))
            .into_any_element()
    }

    fn similar_panel(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut column = v_flex()
            .id("np-similar")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[6]))
            .pb(px(24.0))
            .child(
                with_text_style(div().child(messages::MIXES_AND_RADIO.text()), SECTION_TITLE)
                    .text_color(tidal.text_10),
            );
        let mut cards = h_flex().items_start().gap(px(space::SCALE[4]));
        if let Some(artist) = self.track.as_ref().and_then(|track| track.artists.first()) {
            cards = cards.child(radio_card(
                "np-radio-artist",
                messages::ARTIST_RADIO_CARD.text(),
                artist.name.clone(),
                RadioSeed::Artist(artist.id),
                self.router.clone(),
                tidal,
            ));
        }
        if let Some(id) = self.track_id {
            let subtitle = self
                .track
                .as_ref()
                .map(|track| track.title.clone())
                .unwrap_or_default();
            cards = cards.child(radio_card(
                "np-radio-track",
                messages::TRACK_RADIO_CARD.text(),
                subtitle,
                RadioSeed::Track(id),
                self.router.clone(),
                tidal,
            ));
        }
        column = column.child(cards).child(
            with_text_style(
                div().child(messages::SUGGESTED_TRACKS.text()),
                SECTION_TITLE,
            )
            .text_color(tidal.text_10),
        );
        match &self.suggested {
            DataState::Loading => {
                column = column.child(
                    with_text_style(
                        div()
                            .id("np-similar-loading")
                            .test_support()
                            .child(messages::LOADING_SUGGESTED.text()),
                        typography::PARAGRAPH_10,
                    )
                    .text_color(tidal.text_30),
                );
            }
            DataState::Failed(notice) => {
                column = column.child(
                    with_text_style(
                        div()
                            .id("np-similar-failed")
                            .test_support()
                            .child(notice.clone()),
                        typography::PARAGRAPH_10,
                    )
                    .text_color(tidal.text_30),
                );
            }
            DataState::Ready(tracks) => {
                if tracks.is_empty() {
                    column = column.child(
                        with_text_style(
                            div().child(messages::NO_SUGGESTIONS.text()),
                            typography::PARAGRAPH_10,
                        )
                        .text_color(tidal.text_30),
                    );
                } else {
                    let ids: Vec<model::TrackId> = tracks.iter().map(|track| track.id).collect();
                    for (index, track) in tracks.iter().enumerate() {
                        column = column.child(self.suggested_row(index, track, &ids, tidal, cx));
                    }
                }
            }
        }
        column.into_any_element()
    }

    fn suggested_row(
        &self,
        index: usize,
        track: &model::Track,
        ids: &[model::TrackId],
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let player = self.player.clone();
        let ids = ids.to_vec();
        let add_track = track.clone();
        let add_player = self.player.clone();
        let menu = TrackMenu {
            track: track.clone(),
            queue_row: None,
            player: self.player.clone(),
            router: self.router.clone(),
            offer_block: false,
            playlist_row: None,
        };
        let cover = track.album.as_ref().and_then(|album| album.cover.as_ref());
        let cover: AnyElement = match cover {
            Some(cover) => crate::image_cache::cover_img(&cover.url(160, 160))
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        };
        let row = h_flex()
            .id(format!("np-suggested-{index}"))
            .test_support()
            .w_full()
            .h(px(56.0))
            .items_center()
            .gap(px(space::SCALE[3]))
            .px(px(8.0))
            .rounded(px(radius::SMALL))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30))
            .on_click(cx.listener(move |_, _, _, cx| {
                let from = index.min(ids.len().saturating_sub(1));
                let play = &ids[from..];
                player.update(cx, |player, cx| player.play_ids(play, cx));
            }))
            .child(cover)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        with_text_style(div().child(track.title.clone()), SUGGESTED_TITLE)
                            .text_color(tidal.text_10)
                            .text_ellipsis(),
                    )
                    .child(
                        with_text_style(
                            div().child(
                                track
                                    .artists
                                    .iter()
                                    .map(|artist| artist.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            ),
                            typography::PARAGRAPH_10,
                        )
                        .text_color(tidal.text_30)
                        .text_ellipsis(),
                    ),
            )
            .child(
                Button::new(format!("np-suggested-add-{index}"))
                    .ghost()
                    .tooltip(messages::ADD_TO_QUEUE.text())
                    .icon(icon("circle-plus", 20.0).text_color(tidal.text_20))
                    .h(px(32.0))
                    .w(px(32.0))
                    .p_0()
                    .rounded_full()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        add_player.update(cx, |player, cx| {
                            player.queue_track(&add_track, cx);
                        });
                    }),
            )
            .child(track_menu::more_button(
                track_menu::row_trigger(format!("np-suggested-more-{index}"), tidal, 16.0)
                    .h(px(32.0))
                    .w(px(32.0)),
                menu.clone(),
                |_, _| {},
            ));
        track_menu::on_right_click(row, menu).into_any_element()
    }

    fn credits_panel(&self, tidal: &Palette) -> AnyElement {
        let mut column = v_flex()
            .id("np-credits")
            .test_support()
            .w_full()
            .max_w(px(560.0))
            .mx_auto()
            .gap(px(space::SCALE[5]))
            .pb(px(32.0))
            .pt(px(20.0));
        let credits = match &self.credits {
            DataState::Loading => {
                return with_text_style(
                    div()
                        .id("np-credits-loading")
                        .test_support()
                        .child(messages::LOADING_CREDITS.text()),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_30)
                .into_any_element();
            }
            DataState::Failed(notice) => {
                return with_text_style(
                    div()
                        .id("np-credits-failed")
                        .test_support()
                        .child(notice.clone()),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_30)
                .into_any_element();
            }
            DataState::Ready(credits) => credits,
        };
        // Agrupa por papel preservando a ordem do TIDAL; papel vazio cai em
        // "Credits" (o rótulo genérico da referência).
        let mut groups: Vec<(String, Vec<&model::Credit>)> = Vec::new();
        for credit in credits {
            let role = credit
                .role
                .clone()
                .unwrap_or_else(|| messages::CREDITS.text().to_string());
            match groups.iter_mut().find(|(name, _)| name == &role) {
                Some((_, people)) => people.push(credit),
                None => groups.push((role, vec![credit])),
            }
        }
        if let Some(year) = self.release_year() {
            groups.push((messages::RELEASED.en.into(), Vec::new()));
            column =
                column.child(self.credit_group(messages::RELEASED.text(), &[], Some(&year), tidal));
        }
        if let Some(label) = self
            .album
            .as_ref()
            .and_then(|album| album.copyright.clone())
        {
            column = column.child(self.credit_group(
                messages::RECORD_LABEL.text(),
                &[],
                Some(&label),
                tidal,
            ));
        }
        // As linhas de papel que vieram da API (o Released/Label acima usa
        // o mesmo desenho).
        let mut ordered = v_flex().w_full().gap(px(space::SCALE[5]));
        for (role, people) in &groups {
            if role == messages::RELEASED.en || role == messages::RECORD_LABEL.en {
                continue;
            }
            ordered = ordered.child(self.credit_group(role, people, None, tidal));
        }
        column.child(ordered).into_any_element()
    }

    fn release_year(&self) -> Option<String> {
        let date = self.album.as_ref()?.release_date.as_deref()?;
        let year = date.get(..4)?;
        year.chars()
            .all(|c| c.is_ascii_digit())
            .then(|| year.to_string())
    }

    fn credit_group(
        &self,
        role: &str,
        people: &[&model::Credit],
        extra: Option<&str>,
        tidal: &Palette,
    ) -> AnyElement {
        let mut names = h_flex().flex_wrap().gap(px(0.0));
        let total = people.len();
        for (index, person) in people.iter().enumerate() {
            let comma = if index + 1 < total { ", " } else { "" };
            if let Some(artist) = person.artist_id {
                let router = self.router.clone();
                let slug = role_slug(role);
                names = names.child(
                    div()
                        .id(format!("np-credit-artist-{}-{slug}", artist.0))
                        .test_support()
                        .cursor_pointer()
                        .text_color(tidal.accent)
                        .hover(|style| style.underline())
                        .on_click(move |_, _, cx| {
                            router.update(cx, |router, cx| router.open(Route::Artist(artist), cx));
                        })
                        .child(with_text_style(
                            div().child(format!("{}{}", person.name, comma)),
                            CREDIT_NAME,
                        )),
                );
            } else {
                names = names.child(
                    with_text_style(
                        div().child(format!("{}{}", person.name, comma)),
                        CREDIT_NAME,
                    )
                    .text_color(tidal.text_30),
                );
            }
        }
        if let Some(extra) = extra {
            names = names.child(
                div()
                    .id(format!("np-credit-{}", role.to_ascii_lowercase()))
                    .test_support()
                    .child(with_text_style(div().child(extra.to_string()), CREDIT_NAME))
                    .text_color(tidal.text_30),
            );
        }
        v_flex()
            .w_full()
            .gap(px(space::SCALE[0]))
            .child(
                with_text_style(div().child(role.to_string()), ROLE_LABEL)
                    .text_color(tidal.text_10),
            )
            .child(names)
            .into_any_element()
    }

    /// A aba de letras sincronizadas: a linha ativa é a última
    /// com `at_ms ≤ heard` (`heard = position − atraso de saída`, aqui 0 —
    /// a posição do motor já é a ouvida); o clique numa linha com carimbo
    /// busca e volta a seguir; a linha vazia com carimbo rende ♪;
    /// instrumental mostra "Instrumental"; a linha ativa descansa a 25% do
    /// topo num spring ω=11 (passo máximo 1/30 s); a escala .9/op .55 vai a
    /// 1/1 em .46 s após 90 ms; a rolagem manual ≥2 px pausa e o botão
    /// "Sync Lyrics" retoma; `rtl` alinha à direita.
    fn lyrics_tab(
        &mut self,
        tidal: &Palette,
        rect: PlacementRect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = self.lyrics_body(LyricsSurface::Tab, tidal, rect.height, window, cx);
        div()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .child(body)
            .into_any_element()
    }

    /// O painel lateral de letras (encaixado à direita da página pela
    /// shell): o título, o X e as mesmas letras da aba, com o seguidor
    /// próprio. `None` com o painel fechado.
    pub fn lyrics_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.lyrics_panel_open {
            return None;
        }
        let tidal = cx.tidal().clone();
        let height = (f32::from(window.viewport_size().height)
            - layout::HEADER_HEIGHT
            - layout::PLAYER_BAR_HEIGHT
            - LYRICS_PANEL_HEAD)
            .max(120.0);
        let body = self.lyrics_body(LyricsSurface::Panel, &tidal, height, window, cx);
        Some(
            v_flex()
                .id("lyrics-panel")
                .test_support()
                .w(px(LYRICS_PANEL_WIDTH))
                .h_full()
                .flex_shrink_0()
                .pb(px(layout::PLAYER_BAR_HEIGHT))
                .bg(tidal.window_bg)
                .border_l_1()
                .border_color(tidal.divider_20)
                .child(
                    h_flex()
                        .h(px(LYRICS_PANEL_HEAD))
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .px(px(space::SCALE[4]))
                        .child(with_text_style(
                            div().child(messages::LYRICS.text()),
                            typography::SMALL_HEADER_TITLE,
                        ))
                        .child(
                            Button::new("lyrics-panel-close")
                                .ghost()
                                .tooltip(messages::CLOSE_LYRICS_PANEL.text())
                                .icon(Icon::new(IconName::Close).text_color(tidal.text_30))
                                .h(px(28.0))
                                .w(px(28.0))
                                .p_0()
                                .rounded_full()
                                .on_click(cx.listener(|now, _, _, cx| now.close_lyrics_panel(cx))),
                        ),
                )
                .child(div().flex_1().min_h_0().px(px(space::SCALE[4])).child(body))
                .into_any_element(),
        )
    }

    /// As letras de uma superfície (aba ou painel), ocupando o pai: os
    /// estados de busca, instrumental, sem sincronia ou sincronizadas.
    fn lyrics_body(
        &mut self,
        surface: LyricsSurface,
        tidal: &Palette,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = surface.prefix();
        let note = |id: String, text: SharedString| {
            with_text_style(
                div().id(id).test_support().child(text),
                typography::PARAGRAPH_10,
            )
            .text_color(tidal.text_30)
            .into_any_element()
        };
        let body: AnyElement = match &self.lyrics {
            DataState::Loading => note(
                format!("{prefix}-loading"),
                messages::LOADING_LYRICS.text().into(),
            ),
            DataState::Failed(notice) => note(format!("{prefix}-failed"), notice.clone().into()),
            DataState::Ready(None) => {
                note(format!("{prefix}-empty"), messages::NO_LYRICS.text().into())
            }
            DataState::Ready(Some(lyrics)) => {
                if lyrics.instrumental {
                    with_text_style(
                        div()
                            .id(format!("{prefix}-instrumental"))
                            .test_support()
                            .child(messages::INSTRUMENTAL.text()),
                        LYRIC_LINE,
                    )
                    .text_color(tidal.text_10)
                    .into_any_element()
                } else if lyrics.synced {
                    return self.synced_lyrics(surface, lyrics.clone(), tidal, height, window, cx);
                } else {
                    self.plain_lyrics(surface, lyrics.clone(), tidal, cx)
                }
            }
        };
        div()
            .id(surface.content_id())
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(v_flex().flex_none().w_full().child(body))
            .into_any_element()
    }

    /// As letras sem sincronia: os versos na ordem, seguidos pelo relógio
    /// (a fração ouvida da faixa); sem clique, sem seguidor.
    fn plain_lyrics(
        &self,
        surface: LyricsSurface,
        lyrics: model::Lyrics,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = surface.prefix();
        let position_secs = self.player.read(cx).position_secs();
        let duration_secs = match self.player.read(cx).state() {
            PlayerState::Playing { duration_secs, .. } => *duration_secs as f64,
            _ => 0.0,
        };
        let fraction: f32 = if duration_secs > 0.0 {
            (position_secs as f32 / duration_secs as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut column = v_flex()
            .id(surface.column_id())
            .test_support()
            .w_full()
            .max_w(px(760.0))
            .mx_auto()
            .gap(px(space::SCALE[2]))
            .pb(px(32.0))
            .pt(px(LYRIC_TOP_PAD));
        for (index, line) in lyrics.lines.iter().enumerate() {
            let text = if line.text.is_empty() {
                "♪".to_string()
            } else {
                line.text.clone()
            };
            let dim = 0.55
                + 0.45
                    * (1.0
                        - (index as f32 / lyrics.lines.len().max(1) as f32 - fraction).abs() * 2.0)
                        .clamp(0.0, 1.0);
            let mut row = div()
                .id(format!("{prefix}-line-{index}"))
                .test_support()
                .child(with_text_style(div().child(text), LYRIC_LINE))
                .text_color(tidal.text_10)
                .opacity(dim);
            if lyrics.rtl {
                row = row.flex().justify_end();
            }
            column = column.child(row);
        }
        column.into_any_element()
    }

    /// As letras sincronizadas com o seguidor da superfície (spring ω=11,
    /// descanso a 25% do topo, transições .46 s após 90 ms, pausa manual +
    /// Sync). A aba e o painel passam por aqui: a linha ativa vem da mesma
    /// posição do player, cada um rola com o próprio seguidor.
    fn synced_lyrics(
        &mut self,
        surface: LyricsSurface,
        lyrics: model::Lyrics,
        tidal: &Palette,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = surface.prefix();
        let track_key = self.track_id.map(|id| id.0).unwrap_or_default();
        let position_secs = self.player.read(cx).position_secs();
        let playing = self.player.read(cx).is_playing();
        let heard = crate::lyrics::heard_position((position_secs * 1000.0) as u32, 0);
        let active = crate::lyrics::active_line(&lyrics, heard);
        // O alvo da linha ativa: o topo dela a 25% da vista.
        let target = active.map(|index| {
            (LYRIC_TOP_PAD + index as f32 * LYRIC_ROW_HEIGHT - height * crate::lyrics::LINE_REST_AT)
                .max(0.0)
        });
        // O passo do spring (o relógio do quadro).
        let now = Instant::now();
        let follower = self.follower(surface);
        let dt = follower
            .last_step
            .map(|last| (now - last).as_secs_f32())
            .unwrap_or(1.0 / 60.0);
        follower.last_step = Some(now);
        let actual = -f32::from(follower.scroll.offset().y);
        if follower.follow.check_drift(actual) {
            cx.notify();
        }
        if let Some(next) = follower.follow.step(actual, target, dt) {
            follower.scroll.set_offset(point(px(0.0), px(-next)));
        }
        let animating = follower.follow.animating();
        let following = follower.follow.following;
        let scroll = follower.scroll.clone();
        if playing
            && (animating
                || crate::lyrics::until_next_line(&lyrics, heard).is_some_and(|wait| wait < 500))
        {
            // O spring desliza ou a próxima linha chega em <500 ms: o
            // quadro seguinte repinta para a linha virar na hora dela (o
            // tique de 250 ms do player cobre o resto).
            window.request_animation_frame();
        }
        let player = self.player.clone();
        let mut column = v_flex()
            .id(surface.column_id())
            .test_support()
            .w_full()
            .max_w(px(760.0))
            .mx_auto()
            .gap(px(space::SCALE[2]))
            .pb(px(height.max(60.0)))
            .pt(px(LYRIC_TOP_PAD));
        for (index, line) in lyrics.lines.iter().enumerate() {
            let is_active = active == Some(index);
            let distance = active.map(|at| index.abs_diff(at)).unwrap_or(usize::MAX);
            // O desfoque da referência como penumbra: 1.2/.7/.3 px a
            // 3+/2/1 linhas viram ×0.1 de opacidade.
            let blur_px = match distance {
                0 => 0.0,
                1 => 0.3,
                2 => 0.7,
                _ => 1.2,
            };
            let dim = 1.0 - blur_px * 0.1;
            let text = if line.text.is_empty() {
                "♪".to_string()
            } else {
                line.text.clone()
            };
            let base_color = if line.text.is_empty() {
                tidal.text_30
            } else if is_active {
                tidal.text_10
            } else {
                tidal.text_20
            };
            let line_text = with_text_style(div().child(text), LYRIC_LINE)
                .text_color(base_color)
                .with_animation(
                    format!(
                        "{prefix}-line-anim-{track_key}-{index}-{}",
                        u8::from(is_active)
                    ),
                    Animation::new(LYRIC_TRANSITION),
                    move |element, progress| {
                        // Os 90 ms de atraso e os .46 s de transição: o
                        // `transition_lit` dá o aceso, o easing a curva.
                        let lit = ease_out_cubic(crate::lyrics::transition_lit(
                            Duration::from_secs_f32(progress * 0.55),
                        ));
                        let lit = if is_active { lit } else { 1.0 - lit };
                        let style = crate::lyrics::LineStyle::at(lit);
                        element
                            .text_size(px(20.0 * style.scale))
                            .opacity(style.opacity * dim)
                    },
                );
            let mut row = div()
                .id(format!("{prefix}-line-{index}"))
                .test_support()
                .child(line_text)
                .when(is_active, |row| {
                    // A marca da linha ativa (sem tamanho): os testes
                    // conferem que a aba e o painel seguem a mesma linha.
                    row.child(div().id(format!("{prefix}-active-{index}")).test_support())
                });
            if lyrics.rtl {
                row = row.flex().justify_end();
            }
            if line.at_ms.is_some() {
                let line = line.clone();
                let player = player.clone();
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |now, _, _, cx| {
                        // O clique busca e volta a seguir (o `click_line`
                        // decide o seek; sem carimbo não há busca).
                        if let Some(secs) = now.follower(surface).follow.click_line(&line) {
                            player.update(cx, |player, cx| player.seek(secs, cx));
                            cx.notify();
                        }
                    }));
            }
            column = column.child(row);
        }
        let scrolled = div()
            .id(surface.content_id())
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .on_scroll(cx.listener(move |now, event: &ScrollEvent, _, cx| {
                let delta = f32::from(event.delta.pixel_delta(px(16.0)).y);
                if delta.abs() >= 2.0 {
                    now.follower(surface).follow.manual_scroll(delta);
                    cx.notify();
                }
            }))
            .child(v_flex().flex_none().w_full().child(column));
        let wide_enough = f32::from(window.viewport_size().width) >= 768.0;
        let sync_shown = !following && wide_enough;
        let mut stack = div().size_full().relative().child(scrolled);
        if sync_shown {
            stack = stack.child(
                div().absolute().bottom(px(32.0)).right(px(16.0)).child(
                    Button::new(SharedString::from(format!("{prefix}-sync")))
                        .rounded(px(radius::PILL))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(media::ink())
                                .foreground(media::ink_on_light())
                                .hover(media::ink().opacity(0.85))
                                .active(media::ink().opacity(0.7)),
                        )
                        .label(messages::SYNC_LYRICS.text())
                        .icon(icon("audio-lines", 16.0))
                        .on_click(cx.listener(move |now, _, _, cx| {
                            now.follower(surface).follow.resume();
                            cx.notify();
                        })),
                ),
            );
        }
        stack.into_any_element()
    }

    /// O teste chama o caminho de uma faixa já conhecida (sem passar pelo
    /// catálogo); a produção usa `load_track` → `apply_track`.
    #[cfg(test)]
    pub(crate) fn show_track_for_test(&mut self, track: model::Track, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.track_id = Some(track.id);
        // Sem álbum na faixa, como no `apply_track`: solta a tira velha;
        // com álbum, a tira fica até a resolução dele.
        if track.album.is_none() {
            self.clear_cover_loop(cx);
        }
        self.track = Some(track);
        self.track_error = None;
        self.album = None;
        self.lyrics = DataState::Loading;
        self.credits = DataState::Loading;
        self.suggested = DataState::Loading;
        self.tab = NowPlayingTab::Similar;
        self.tab_lyrics.reset();
        self.panel_lyrics.reset();
        self.load_extras(cx);
        cx.notify();
    }
}

/// `img` da capa desfocada, posicionado e dimensionado como o quadrado
/// 160vmax da referência.
fn backdrop_image(
    frame: Arc<gpui_kit::RenderImage>,
    side: f32,
    left: f32,
    top: f32,
) -> gpui_kit::Div {
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(side))
        .h(px(side))
        .child(img(frame).size_full().object_fit(ObjectFit::Cover))
}

/// O card de 134 px de "Mixes & Radio".
fn radio_card(
    id: &'static str,
    title: &'static str,
    subtitle: String,
    seed: RadioSeed,
    router: Entity<Router>,
    tidal: &Palette,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .w(px(134.0))
        .h(px(134.0))
        .rounded(px(radius::SMALL))
        .bg(linear_gradient(
            140.0,
            linear_color_stop(tidal.surface_10, 0.0),
            linear_color_stop(tidal.surface_10, 1.0),
        ))
        .border_1()
        .border_color(tidal.divider_20)
        .p(px(12.0))
        .flex()
        .flex_col()
        .justify_between()
        .cursor_pointer()
        .hover(|style| style.bg(tidal.surface_10))
        .on_click(move |_, _, cx| {
            router.update(cx, |router, cx| router.open(Route::Radio(seed.clone()), cx));
        })
        .child(icon("radio", 32.0).text_color(tidal.accent))
        .child(
            v_flex()
                .gap(px(space::SCALE[0]))
                .child(with_text_style(div().child(title), TAB_LABEL).text_color(tidal.text_10))
                .child(
                    with_text_style(div().child(subtitle), typography::PARAGRAPH_10)
                        .text_color(tidal.text_30)
                        .text_ellipsis(),
                ),
        )
        .into_any_element()
}

/// Ease-out cúbico — a curva do slide, do giro na pausa e do fade da capa.
fn ease_out_cubic(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - progress).powi(3)
}

/// O papel num id de elemento estável ("Main Artist" → "main-artist").
fn role_slug(role: &str) -> String {
    role.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// Solta as texturas de uma tira de rotação do atlas do GPUI (o
/// `ImageSource::Render` não tem cache de asset; sem isso o atlas guardaria
/// 120 quadros por faixa para sempre).
fn release_backdrop(backdrop: Option<backdrop::Backdrop>, cx: &mut Context<NowPlaying>) {
    let Some(backdrop) = backdrop else {
        return;
    };
    for frame in backdrop.frames() {
        cx.drop_image(frame.clone(), None);
    }
}

/// Solta os quadros do loop mudo do atlas do GPUI (o mesmo motivo do
/// backdrop: sem isso o atlas guardaria a tira de cada faixa).
fn release_cover_loop(loop_: video_cover::CoverLoop, cx: &mut Context<NowPlaying>) {
    for frame in loop_.frames() {
        cx.drop_image(frame.clone(), None);
    }
}

impl Render for NowPlaying {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A tela fica sobre a capa: a paleta escura nos dois temas.
        let tidal = Palette::dark();
        self.advance_motion(window, cx);
        let tabs = self.available_tabs();
        let tab = self.effective_tab(&tabs);
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let content_bottom = height - layout::PLAYER_BAR_HEIGHT;
        // As letras em tela cheia só valem com a aba à vista.
        if self.lyrics_fullscreen && tab != NowPlayingTab::Lyrics {
            self.lyrics_fullscreen = false;
        }
        let placement = if self.lyrics_fullscreen {
            Placement {
                cover: None,
                content: Some(fullscreen_lyrics_rect(width, content_bottom)),
            }
        } else {
            place(
                width,
                height,
                layout::HEADER_HEIGHT,
                content_bottom,
                !tabs.is_empty(),
            )
        };
        let scale = transition(
            "np-backdrop-scale",
            if self.playing {
                SCALE_PLAYING
            } else {
                SCALE_PAUSED
            },
            Transition::new(Duration::from_millis(200)).easing(Easing::EaseOut),
            window,
            cx,
        );
        let backdrop = self.backdrop_layer(window, &tidal, scale, self.background(cx));
        let header = self.header(&tidal, &tabs, window, cx);
        let cover = match placement.cover {
            Some(rect) => self.big_cover(&tidal, rect, cx),
            None => div().into_any_element(),
        };
        let content = match placement.content {
            Some(rect) => self.tab_panel(&tidal, rect, tab, window, cx),
            None => div().into_any_element(),
        };
        let empty = self.track.is_none() && self.track_error.is_none();
        let empty_note: AnyElement = if empty {
            v_flex()
                .id("np-empty")
                .test_support()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap(px(space::SCALE[2]))
                .child(
                    with_text_style(div().child(messages::NOTHING_PLAYING.text()), SECTION_TITLE)
                        .text_color(tidal.text_10),
                )
                .child(
                    with_text_style(
                        div().child(messages::PICK_SOMETHING.text()),
                        typography::PARAGRAPH_10,
                    )
                    .text_color(tidal.text_30),
                )
                .into_any_element()
        } else if let Some(notice) = &self.track_error {
            with_text_style(
                div()
                    .id("np-track-failed")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(notice.clone()),
                typography::PARAGRAPH_10,
            )
            .text_color(tidal.text_30)
            .into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .id("now-playing")
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(tidal.window_bg)
            .text_color(tidal.text_10)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .with_animation(
                "np-slide",
                Animation::new(Duration::from_millis(400)).with_easing(ease_out_cubic),
                |element, progress| {
                    element
                        .top(px((1.0 - progress) * layout::PLAYER_BAR_HEIGHT))
                        .opacity(progress)
                },
            )
            .child(backdrop)
            .child(empty_note)
            .child(header)
            .child(cover)
            .child(content)
    }
}
