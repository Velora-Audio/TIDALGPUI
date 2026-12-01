//! A tela de vídeo: a estrutura do now playing (`shell/now_playing`)
//! com o quadro 16:9 no lugar da capa — título, artistas, duração, os
//! créditos e o PiP. O PiP ([`VideoPip`]) nunca toca sozinho: fecha/pausa
//! com a sessão e descarta gerações velhas. Sem download offline
//! (streaming apenas).
//!
//! O vídeo à mostra é o corrente do player (marcado pelo card que tocou)
//! atrás de geração — como o now playing faz com a faixa. Na rota de um
//! vídeo que não é o corrente, os dados da rota entram com o play
//! oferecido: a tela mostra o vídeo da rota, nunca o antigo.

use std::collections::VecDeque;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, Entity, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage, Subscription,
    Task, WeakEntity, Window, WindowBounds, WindowKind, WindowOptions, div, img, px, size,
};
use tidalgpui_engine::video::{TimedFrame, VideoGate, due};
use tidalgpui_model as model;

use super::cards;
use crate::messages;
use crate::player::{Player, PlayerState};
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

// A largura medida do quadro: sobrevive aos redesenhos para a tela
// acompanhar a janela.
thread_local! {
    static SCREEN_WIDTH: std::cell::RefCell<f32> = const { std::cell::RefCell::new(0.0) };
}

/// A largura do quadro: a medida do layout, ou a largura da janela na
/// primeira pintura (antes de medir, sem estourar).
fn fitted_screen_width(window: &Window) -> f32 {
    let measured = SCREEN_WIDTH.with(|width| *width.borrow());
    if measured > 0.0 {
        return measured;
    }
    f32::from(window.bounds().size.width).clamp(0.0, 960.0)
}

/// Guarda a largura medida do quadro; devolve se mudou (e a tela se
/// redesenha uma vez para aplicar).
fn commit_screen_width(width: f32) -> bool {
    SCREEN_WIDTH.with(|known| {
        let mut known = known.borrow_mut();
        if (*known - width).abs() > 0.5 {
            *known = width;
            true
        } else {
            false
        }
    })
}
/// O PiP: 400×225, mínimo 240×135 (a referência do inventário).
const PIP_WIDTH: f32 = 400.0;
const PIP_HEIGHT: f32 = 225.0;
const PIP_MIN: f32 = 240.0;
const PIP_MIN_HEIGHT: f32 = 135.0;
/// O ritmo da bomba de quadros: 25 por segundo, como o clipe.
const FRAME_POLL: Duration = Duration::from_millis(40);
/// O teto da espera de quadros na página: com ele cheio, o canal cheio
/// faz a carga cochilar (backpressure) em vez de reter RGB sem teto.
const PENDING_TETO: usize = 12;
/// Quanto a espera pode passar do relógio do som: além disso, parar de
/// drenar (o canal cheio segura a carga, como no teto).
const PENDING_ADIANTO_MS: u32 = 500;

/// O título do vídeo: 27/32 w700 (o título da página de vídeos).
const VIDEO_TITLE: typography::TextStyle = typography::TextStyle {
    size: 27.0,
    line_height: 32.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O PiP: só liveness com guarda de geração. Abrir grava a geração do
/// dono; uma resposta atrasada (`note_generation` com outra geração) ou o
/// fim da sessão fecha — o PiP nunca toca sozinho.
pub struct VideoPip {
    generation: u64,
    open: bool,
    playing: bool,
}

impl VideoPip {
    /// O PiP fechado.
    pub fn new() -> Self {
        Self {
            generation: 0,
            open: false,
            playing: false,
        }
    }

    /// Abre o PiP na geração dada (o dono a numera por vídeo).
    pub fn open(&mut self, generation: u64) {
        self.generation = generation;
        self.open = true;
        self.playing = true;
    }

    /// Fecha o PiP.
    pub fn close(&mut self) {
        self.open = false;
        self.playing = false;
    }

    /// A geração aberta (seam de teste).
    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// O PiP está aberto?
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// O PiP está tocando (com áudio)?
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// A sessão acabou: o PiP fecha junto (nunca toca sozinho).
    pub fn on_session_ended(&mut self) {
        self.close();
    }

    /// Uma resposta de outra geração: geração velha não reabre nem mantém
    /// o PiP.
    pub fn note_generation(&mut self, generation: u64) {
        if generation != self.generation {
            self.close();
        }
    }

    /// O áudio parou: o PiP pausa junto; voltando, retoma se aberto.
    pub fn tick(&mut self, audio_playing: bool) {
        if !audio_playing {
            self.playing = false;
        } else if self.open {
            self.playing = true;
        }
    }
}

/// As opções da janela do PiP: pequena (400×225, centrada), sempre no
/// topo (`PopUp`), sem barra de título e sem foco ao abrir (a referência
/// a mantém inativa).
pub fn pip_window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        kind: WindowKind::PopUp,
        focus: false,
        is_movable: true,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(PIP_WIDTH), px(PIP_HEIGHT)),
            cx,
        ))),
        titlebar: None,
        window_min_size: Some(size(px(PIP_MIN), px(PIP_MIN_HEIGHT))),
        ..Default::default()
    }
}

/// A tela de vídeo, despachada em `Route::Video`.
pub struct VideoView {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    /// O vídeo à vista (o corrente do player, atrás de geração).
    video: Option<model::Video>,
    /// O vídeo da rota aberta, quando ele não é o corrente do player: os
    /// dados da rota com o play oferecido — nunca o vídeo antigo.
    route_video: Option<model::Video>,
    /// A rota para a qual o `route_video` foi pedido (o pedido em voo,
    /// enquanto ele é `None`).
    route_video_for: Option<model::VideoId>,
    /// A geração do vídeo: a resposta de outro vídeo é descartada.
    generation: u64,
    pip: VideoPip,
    /// A janela do PiP aberta, se há.
    pip_window: Option<AnyWindowHandle>,
    _player: Subscription,
    _session: Subscription,
    /// O receptor dos quadros do clipe (`None` fora do HLS ou antes de tomar).
    frames_rx: Option<mpsc::Receiver<TimedFrame>>,
    /// A geração do canal tomado (a do motor sobe a cada carga nova: o
    /// `tick` toma o canal novo sem esperar a thread velha morrer).
    video_slot_gen: u64,
    /// A guarda da vista do clipe (a bomba carimba enquanto drena).
    frame_gate: Option<Arc<VideoGate>>,
    /// Os quadros na espera, em ordem (os mais velhos primeiro).
    pending: VecDeque<TimedFrame>,
    /// Se algum quadro já mostrou (o primeiro vale como espera).
    shown_any: bool,
    /// O quadro à mostra, pronto para o `img`.
    image: Option<Arc<RenderImage>>,
    /// O dono da bomba de quadros: cada vídeo gera um token novo e a
    /// bomba velha sai na próxima batida.
    frames_token: u64,
    tasks: Vec<Task<()>>,
}

impl VideoView {
    /// A tela sobre a sessão, o roteador e o player.
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _player = cx.observe(&player, |this, _, cx| this.sync_player(cx));
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            router,
            player,
            video: None,
            route_video: None,
            route_video_for: None,
            generation: 0,
            pip: VideoPip::new(),
            pip_window: None,
            _player,
            _session,
            frames_rx: None,
            video_slot_gen: 0,
            frame_gate: None,
            pending: VecDeque::new(),
            shown_any: false,
            image: None,
            frames_token: 0,
            tasks: Vec::new(),
        };
        this.sync_player(cx);
        this
    }

    /// O PiP, para os testes.
    #[cfg(test)]
    pub fn pip(&self) -> &VideoPip {
        &self.pip
    }

    /// O vídeo à vista (seam de teste).
    #[cfg(test)]
    pub fn video(&self) -> Option<model::VideoId> {
        self.video.as_ref().map(|video| video.id)
    }

    /// O vídeo da rota pedido (seam de teste).
    #[cfg(test)]
    pub fn route_video(&self) -> Option<model::Video> {
        self.route_video.clone()
    }

    /// O vídeo à mostra na rota dada: o corrente, ou o da rota quando ele
    /// não é o que toca (deep link, outro vídeo tocando) — nunca o vídeo
    /// antigo.
    fn shown(&self, route: &Route) -> Option<&model::Video> {
        match route {
            Route::Video(id) => {
                if self.video.as_ref().is_some_and(|video| video.id == *id) {
                    self.video.as_ref()
                } else {
                    self.route_video.as_ref().filter(|video| video.id == *id)
                }
            }
            _ => self.video.as_ref(),
        }
    }

    /// Garante os dados do vídeo da rota aberta, quando ele não é o
    /// corrente do player: pede no runtime atrás do id da rota — a
    /// resposta de outra rota é descartada. Sem sessão, tenta no próximo
    /// render; sem resposta, a tela segue no vazio.
    fn ensure_route_video(&mut self, id: model::VideoId, cx: &mut Context<Self>) {
        if self.video.as_ref().is_some_and(|video| video.id == id)
            || self.player.read(cx).current_video() == Some(id)
            || self.route_video_for == Some(id)
        {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.route_video_for = Some(id);
        self.route_video = None;
        let load = crate::runtime::spawn(async move { api.video(id).await });
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(video)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.route_video_for == Some(id) {
                    this.route_video = Some(video);
                    cx.notify();
                }
            });
        });
        self.tasks.push(task);
    }

    /// O player marcou outro vídeo: a tela o assume (geração nova; o PiP
    /// de outro vídeo cai pela guarda).
    fn sync_player(&mut self, cx: &mut Context<Self>) {
        if self.player.read(cx).current_video() != self.video.as_ref().map(|video| video.id) {
            self.video = self.player.read(cx).current_video_full();
            self.generation = self.generation.wrapping_add(1);
            self.pip.note_generation(self.generation);
            if !self.pip.is_open() {
                self.close_pip_window(cx);
            }
            self.take_video_stream(cx);
            cx.notify();
        } else if self.drain_frames(cx) {
            // Sem trocar de vídeo, ainda drena: a posição andou e pode
            // haver quadro devido.
            cx.notify();
        }
        if self.pip.is_open() {
            let audio = self.player.read(cx).is_playing();
            let before = self.pip.is_playing();
            self.pip.tick(audio);
            if self.pip.is_playing() != before {
                cx.notify();
            }
        }
    }

    /// A sessão caiu: o PiP fecha junto (nunca toca sozinho) e o vídeo
    /// da rota sai com ela (nada de uma conta sobra na outra).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.session.read(cx).state(), AuthState::SignedIn { .. }) {
            self.pip.on_session_ended();
            self.close_pip_window(cx);
            self.route_video = None;
            self.route_video_for = None;
            cx.notify();
        }
    }

    /// Liga/desliga o PiP na geração corrente.
    fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        if self.pip.is_open() {
            self.pip.close();
            self.close_pip_window(cx);
            cx.notify();
            return;
        }
        let Some(video) = self.video.clone() else {
            return;
        };
        self.pip.open(self.generation);
        let player = self.player.clone();
        let weak = cx.entity().downgrade();
        let opened = gpui_kit::open_window(pip_window_options(cx), cx, |_, cx| {
            cx.new(|_| PipView::new(video, player, weak))
        });
        match opened {
            Ok((handle, _)) => self.pip_window = Some(handle),
            Err(error) => {
                log::warn!("o PiP não abriu: {error}");
                self.pip.close();
            }
        }
        cx.notify();
    }

    /// Fecha a janela do PiP, se há.
    fn close_pip_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.pip_window.take() {
            let _ = handle.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
    }

    /// Toma o canal do clipe novo (uso único) e liga a bomba de quadros.
    /// Só troca quando há canal novo no slot: o `tick` pode já tê-lo
    /// tomado pela geração (a leitura é atômica, como a dele).
    fn take_video_stream(&mut self, cx: &mut Context<Self>) {
        let (geracao, canal, guarda) = self.player.read(cx).video_stream();
        if let Some(rx) = canal {
            self.frames_rx = Some(rx);
            self.frame_gate = guarda;
            self.video_slot_gen = geracao;
        }
        self.pending.clear();
        self.shown_any = false;
        if let Some(velha) = self.image.take() {
            cx.drop_image(velha, None);
        }
        self.frames_token = self.frames_token.wrapping_add(1);
        let token = self.frames_token;
        // Só a bomba vigente vive: as aposentadas já saíram pelo token —
        // soltar aqui evita acumular uma `Task` morta por clipe.
        self.tasks.clear();
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME_POLL).await;
                let continua = this
                    .update(cx, |view, cx| {
                        if view.frames_token != token {
                            return false;
                        }
                        view.tick_frames(cx)
                    })
                    .unwrap_or(false);
                if !continua {
                    break;
                }
            }
        });
        self.tasks.push(task);
    }

    /// Uma batida da bomba: fora da rota do vídeo não drena (a guarda
    /// fecha e a carga poupa o vídeo); no clipe, drena e pinta o devido.
    /// Devolve `false` quando o vídeo saiu de cena (a bomba para).
    fn tick_frames(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(video) = self.video.as_ref().map(|video| video.id) else {
            return false;
        };
        let na_rota = matches!(self.router.read(cx).current(), Route::Video(id) if *id == video);
        if !na_rota {
            return true;
        }
        // Sem canal e fora de resolução (DASH, recusa, fim): a bomba para
        // em vez de girar para sempre. Em resolução (`Loading`), segue
        // tentando — o canal do HLS nasce no `adopt` do motor.
        if self.frames_rx.is_none()
            && self.frame_gate.is_none()
            && !matches!(self.player.read(cx).state(), PlayerState::Loading { .. })
        {
            return false;
        }
        // Na rota e com clipe: a vista está viva — carimba para a carga
        // seguir decodificando (sem carimbo, a guarda fecha e só o som
        // decodifica).
        if let Some(guarda) = &self.frame_gate {
            guarda.painted();
        }
        // O seek e a troca de clipe publicam um canal novo com geração
        // nova: toma sem esperar a thread velha desconectar (a leitura é
        // atômica — receptor e guarda sempre da mesma geração).
        let (geracao, canal, guarda) = self.player.read(cx).video_stream();
        if self.frames_rx.is_none() || geracao != self.video_slot_gen {
            self.video_slot_gen = geracao;
            match canal {
                Some(rx) => {
                    self.frames_rx = Some(rx);
                    self.frame_gate = guarda;
                    self.pending.clear();
                    self.shown_any = false;
                }
                None => {
                    self.frames_rx = None;
                    self.frame_gate = None;
                    return true;
                }
            }
        }
        if self.drain_frames(cx) {
            cx.notify();
        }
        true
    }

    /// Drena o canal e pinta o quadro devido no relógio do som: o último
    /// vencido mostra, os anteriores caem como atrasados. Sem nada
    /// vencido e sem nada à mostra, o primeiro vale como espera.
    ///
    /// Com teto: para de drenar quando a espera enche
    /// ([`PENDING_TETO`]) ou passa do relógio ([`PENDING_ADIANTO_MS]) —
    /// o canal cheio faz a carga cochilar (backpressure), em vez de a
    /// página reter RGB sem teto.
    fn drain_frames(&mut self, cx: &mut Context<Self>) -> bool {
        let relogio = (self.player.read(cx).position_secs() * 1000.0).max(0.0) as u32;
        if let Some(rx) = &self.frames_rx {
            loop {
                if self.pending.len() >= PENDING_TETO {
                    break;
                }
                if self.pending.back().is_some_and(|ultimo| {
                    ultimo.pts_ms.saturating_sub(relogio) > PENDING_ADIANTO_MS
                }) {
                    break;
                }
                match rx.try_recv() {
                    Ok(quadro) => self.pending.push_back(quadro),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.frames_rx = None;
                        self.frame_gate = None;
                        break;
                    }
                }
            }
        }
        let tempos: Vec<u32> = self.pending.iter().map(|quadro| quadro.pts_ms).collect();
        let vencidos = due(tempos, relogio);
        let take = if vencidos == 0 && !self.shown_any {
            usize::from(!self.pending.is_empty())
        } else {
            vencidos
        };
        let mut devido = None;
        for _ in 0..take {
            devido = self.pending.pop_front();
        }
        let Some(quadro) = devido else { return false };
        self.shown_any = true;
        let Some(imagem) = frame_image(&quadro) else {
            return false;
        };
        if let Some(guarda) = &self.frame_gate {
            guarda.painted();
        }
        if let Some(velha) = self.image.replace(imagem) {
            cx.drop_image(velha, None);
        }
        true
    }

    /// O receptor falso, para os testes: toma o canal e a guarda dados.
    #[cfg(test)]
    fn inject_frames(
        &mut self,
        rx: mpsc::Receiver<TimedFrame>,
        gate: Arc<VideoGate>,
        cx: &mut Context<Self>,
    ) {
        self.frames_rx = Some(rx);
        self.frame_gate = Some(gate);
        self.pending.clear();
        self.shown_any = false;
        self.image = None;
        cx.notify();
    }

    /// Volta (o X da referência fecha a tela cheia).
    fn close(&mut self, cx: &mut Context<Self>) {
        if self.router.read(cx).can_back() {
            self.router.update(cx, |router, cx| {
                router.back(cx);
            });
        }
        cx.notify();
    }

    /// A fileira do topo: fechar, tela cheia e o PiP.
    fn header(&self, tidal: &Palette, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let full = window.is_fullscreen();
        h_flex()
            .id("video-header")
            .test_support()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                Button::new("video-close")
                    .ghost()
                    .tooltip(messages::CLOSE.text())
                    .icon(icon("arrow-down-to-line", 20.0).text_color(tidal.text_20))
                    .h(px(30.0))
                    .w(px(30.0))
                    .p_0()
                    .rounded_full()
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .child(
                        Button::new("video-pip")
                            .ghost()
                            .tooltip(messages::PICTURE_IN_PICTURE.text())
                            .icon(icon("picture-in-picture", 16.0).text_color(tidal.text_20))
                            .h(px(30.0))
                            .w(px(30.0))
                            .p_0()
                            .rounded_full()
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_pip(cx))),
                    )
                    .child(
                        Button::new("video-fullscreen")
                            .ghost()
                            .tooltip(if full {
                                messages::LEAVE_FULL_SCREEN.text()
                            } else {
                                messages::FULL_SCREEN.text()
                            })
                            .icon(
                                icon(if full { "shrink" } else { "expand" }, 16.0)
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
                    ),
            )
            .into_any_element()
    }

    /// O quadro 16:9: o quadro decodificado do vídeo à vista, quando há;
    /// senão, a capa do vídeo à mostra (o GPUI não decodifica o quadro —
    /// o motor manda pronto). O quadro ocupa a largura disponível, com a
    /// altura da proporção e o teto da altura da janela; a imagem cabe
    /// inteira (`Contain`) sobre o preto.
    fn screen(
        &self,
        shown: Option<&model::Video>,
        tidal: &Palette,
        window: &mut Window,
    ) -> AnyElement {
        let width = fitted_screen_width(window);
        let cap = f32::from(window.bounds().size.height);
        let height = (width * 9.0 / 16.0).min(cap).max(0.0);
        let frame = |art: AnyElement| {
            div()
                .id("video-frame")
                .test_support()
                .w_full()
                .h(px(height))
                .flex()
                .justify_center()
                .bg(media::black())
                .child(art)
        };
        let art: AnyElement = match &self.image {
            Some(imagem) => img(imagem.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .id("video-image")
                .test_support()
                .into_any_element(),
            None => match shown
                .and_then(|video| video.cover.as_ref())
                .map(cards::cover_url)
            {
                Some(url) => img(url)
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .id("video-image")
                    .test_support()
                    .into_any_element(),
                None => div()
                    .size_full()
                    .bg(tidal.image_placeholder)
                    .into_any_element(),
            },
        };
        div()
            .on_children_prepainted(move |bounds, window, cx| {
                let width = bounds
                    .first()
                    .map(|bounds| f32::from(bounds.size.width))
                    .unwrap_or(0.0);
                if commit_screen_width(width) {
                    window.defer(cx, |window, _| window.refresh());
                }
            })
            .id("video-screen")
            .test_support()
            .w_full()
            .flex()
            .justify_center()
            .child(frame(art))
            .into_any_element()
    }

    /// Título, artistas e duração sob o quadro.
    fn titles(&self, shown: Option<&model::Video>, tidal: &Palette) -> AnyElement {
        let (title, subtitle, duration) = match shown {
            Some(video) => (
                video.title.clone(),
                video
                    .artists
                    .iter()
                    .map(|artist| artist.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                format_duration(video.duration_secs),
            ),
            None => (
                messages::VIDEOS_TITLE.text().into(),
                String::new(),
                String::new(),
            ),
        };
        v_flex()
            .id("video-titles")
            .test_support()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[1]))
            .child(
                with_text_style(
                    div().id("video-title").test_support().child(title),
                    VIDEO_TITLE,
                )
                .text_color(tidal.text_10),
            )
            .child(
                with_text_style(div().child(subtitle), typography::PARAGRAPH_10)
                    .text_color(tidal.text_30),
            )
            .child(
                with_text_style(div().child(duration), typography::PARAGRAPH_10)
                    .text_color(tidal.text_30),
            )
            .into_any_element()
    }

    /// Os créditos: os artistas e o lançamento (o que o `model::Video`
    /// tem — sem endpoint de similares nesta fase).
    fn credits(&self, shown: Option<&model::Video>, tidal: &Palette) -> AnyElement {
        let mut column = v_flex()
            .id("video-credits")
            .test_support()
            .w_full()
            .max_w(px(560.0))
            .mx_auto()
            .gap(px(space::SCALE[3]))
            .child(
                with_text_style(div().child(messages::CREDITS.text()), VIDEO_TITLE)
                    .text_color(tidal.text_10),
            );
        if let Some(video) = shown {
            for artist in &video.artists {
                column = column.child(
                    with_text_style(div().child(artist.name.clone()), typography::PARAGRAPH_10)
                        .text_color(tidal.text_10),
                );
            }
            if let Some(date) = video.release_date.as_deref() {
                column = column.child(
                    h_flex()
                        .gap(px(space::SCALE[2]))
                        .child(
                            with_text_style(
                                div().child(messages::RELEASED.text()),
                                typography::PARAGRAPH_10,
                            )
                            .text_color(tidal.text_30),
                        )
                        .child(
                            with_text_style(
                                div().child(date.to_string()),
                                typography::PARAGRAPH_10,
                            )
                            .text_color(tidal.text_10),
                        ),
                );
            }
        }
        column.into_any_element()
    }
}

impl Render for VideoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drena o canal a cada pintura: o quadro devido aparece sem
        // esperar a bomba (a bomba só repinta quando ele muda).
        self.drain_frames(cx);
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        // Na rota de um vídeo que não é o corrente, os dados da rota
        // entram (o título e a capa dela, com o play oferecido).
        if let Route::Video(id) = &route
            && self.video.as_ref().is_none_or(|video| video.id != *id)
            && self.player.read(cx).current_video() != Some(*id)
        {
            self.ensure_route_video(*id, cx);
        }
        let shown = self.shown(&route).cloned();
        let playing_route = match (&shown, &route) {
            (Some(video), Route::Video(id)) => {
                video.id == *id && self.player.read(cx).current_video() == Some(*id)
            }
            _ => true,
        };
        let mut column = v_flex()
            .id("video-page")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(self.header(&tidal, window, cx))
            .child(self.screen(shown.as_ref(), &tidal, window))
            .child(self.titles(shown.as_ref(), &tidal));
        // O vídeo da rota ainda não toca: o play oferecido toca e assume
        // a tela (o `sync_player` adota o corrente).
        if !playing_route && let Some(video) = shown.clone() {
            let player = self.player.clone();
            column = column.child(
                Button::new("video-play-route")
                    .rounded(px(radius::PILL))
                    .primary()
                    .label(messages::PLAY.text())
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| player.play_video(&video, cx));
                    }),
            );
        }
        column
            .child(self.credits(shown.as_ref(), &tidal))
            .into_any_element()
    }
}

/// A janela do PiP: o mínimo — a arte, o título e os controles.
struct PipView {
    video: model::Video,
    player: Entity<Player>,
    owner: WeakEntity<VideoView>,
}

impl PipView {
    fn new(video: model::Video, player: Entity<Player>, owner: WeakEntity<VideoView>) -> Self {
        Self {
            video,
            player,
            owner,
        }
    }
}

/// A janela do PiP: a arte, o título e os controles — play/pause (os
/// comandos do player), voltar ao app e fechar. Voltar e fechar
/// dispensam o PiP; o dono fecha junto pela guarda de geração.
impl Render for PipView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let playing = self.player.read(cx).is_playing();
        let (play_icon, play_tooltip) = if playing {
            ("player-pause", messages::PAUSE.text())
        } else {
            ("player-play", messages::PLAY.text())
        };
        let cover = self
            .video
            .cover
            .as_ref()
            .map(cards::cover_url)
            .map(|url| {
                img(url)
                    .w(px(PIP_WIDTH))
                    .h(px(PIP_HEIGHT))
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .w(px(PIP_WIDTH))
                    .h(px(PIP_HEIGHT))
                    .bg(tidal.image_placeholder)
                    .into_any_element()
            });
        let owner = self.owner.clone();
        let player = self.player.clone();
        let back_owner = owner.clone();
        v_flex()
            .id("video-pip")
            .test_support()
            .size_full()
            .child(cover)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .p(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(self.video.title.clone()),
                            typography::PARAGRAPH_10,
                        )
                        .text_color(tidal.text_10)
                        .text_ellipsis(),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(space::SCALE[2]))
                            .child(
                                Button::new("video-pip-play")
                                    .ghost()
                                    .tooltip(play_tooltip)
                                    .icon(icon(play_icon, 16.0).text_color(tidal.text_20))
                                    .h(px(30.0))
                                    .w(px(30.0))
                                    .p_0()
                                    .rounded_full()
                                    .on_click(move |_, _, cx| {
                                        player.update(cx, |player, cx| player.toggle(cx));
                                    }),
                            )
                            .child(
                                Button::new("video-pip-back")
                                    .ghost()
                                    .tooltip(messages::BACK_TO_APP.text())
                                    .icon(
                                        icon("arrow-left-to-line", 16.0).text_color(tidal.text_20),
                                    )
                                    .h(px(30.0))
                                    .w(px(30.0))
                                    .p_0()
                                    .rounded_full()
                                    .on_click(move |_, window, cx| {
                                        let _ = back_owner.update(cx, |view, cx| {
                                            view.pip.close();
                                            view.pip_window = None;
                                            cx.notify();
                                        });
                                        window.remove_window();
                                    }),
                            )
                            .child(
                                Button::new("video-pip-close")
                                    .ghost()
                                    .tooltip(messages::CLOSE.text())
                                    .icon(
                                        Icon::new(IconName::Close)
                                            .with_size(px(16.0))
                                            .text_color(tidal.text_20),
                                    )
                                    .h(px(30.0))
                                    .w(px(30.0))
                                    .p_0()
                                    .rounded_full()
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |view, cx| {
                                            view.pip.close();
                                            view.pip_window = None;
                                            cx.notify();
                                        });
                                        window.remove_window();
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// A duração em `m:ss`.
fn format_duration(total_secs: u32) -> String {
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

/// Vira um quadro decodificado em imagem pronta para o `img`: o RGB do
/// clipe vira BGRA opaco (o GPUI lê o [`RenderImage`] como BGRA);
/// dimensão zerada ou tamanho que não fecha cai fora (em vez de derrubar
/// a página).
fn frame_image(quadro: &TimedFrame) -> Option<Arc<RenderImage>> {
    let largura = quadro.frame.width as usize;
    let altura = quadro.frame.height as usize;
    if largura == 0 || altura == 0 {
        return None;
    }
    if quadro.frame.rgb.len() != largura * altura * 3 {
        return None;
    }
    let mut bgra = image::RgbaImage::new(quadro.frame.width, quadro.frame.height);
    let (trios, _) = quadro.frame.rgb.as_chunks::<3>();
    for (pixel, rgb) in bgra.pixels_mut().zip(trios) {
        pixel.0 = [rgb[2], rgb[1], rgb[0], 255];
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use desktop_platform::paths::AppDirs;
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, TestAppContext, WindowBounds, WindowOptions, point,
        px, size,
    };
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

    use super::*;
    use crate::player::{Player, PlayerState};
    use crate::router::Route;
    use crate::session::tests::{USER_JSON, endpoints, local_server, until};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
    }

    /// O grant no cofre, válido por uma hora: o restore não refresca.
    fn grant_json() -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
    async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json())
            .expect("grant no cofre de teste");
        let session = cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        });
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        session
    }

    /// A fábrica de saída falsa do teste (nada é tocado aqui).
    struct FakeFactory;

    impl OutputFactory for FakeFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            let (output, _stats) = audio_out::fake::FakeOutput::shared();
            Ok(output)
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    /// Um fetch que não serve nada (nada é tocado nestes testes).
    struct NoFetch;

    impl tidalgpui_engine::Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, tidalgpui_engine::FetchError> {
            Err(tidalgpui_engine::FetchError::Permanent(
                "sem stream nos testes".into(),
            ))
        }
    }

    /// O player sobre a sessão, com saída e fetch falsos.
    fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
        test_player_with(cx, session, Box::new(FakeFactory), Arc::new(NoFetch))
    }

    /// O player sobre a sessão, com a saída e o fetch dados.
    fn test_player_with(
        cx: &mut TestAppContext,
        session: &Entity<Session>,
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn tidalgpui_engine::Fetch>,
    ) -> Entity<Player> {
        cx.update(|cx| {
            cx.new(|cx| {
                Player::with_parts(
                    factory,
                    fetch,
                    session.clone(),
                    tidalgpui_model::AudioQuality::Lossless,
                    cx,
                )
            })
        })
    }

    fn test_video() -> model::Video {
        model::Video {
            id: model::VideoId(113_264),
            title: "Around the World".to_string(),
            artists: vec![model::ArtistRef {
                id: model::ArtistId(8847),
                name: "Daft Punk".to_string(),
                picture: None,
            }],
            cover: None,
            duration_secs: 244,
            release_date: Some("2007-05-14".to_string()),
        }
    }

    /// O card de vídeo da Coleção toca: o card carrega o alvo (rota +
    /// vídeo) e o player o marca como corrente (streaming, sem guardar).
    #[gpui_kit::test]
    async fn video_card_plays_from_collection(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let video = test_video();

        let card = cards::video_card(&video);
        assert_eq!(card.route, Some(Route::Video(video.id)));
        assert_eq!(card.video, Some(video.clone()));

        player.update(cx, |player, cx| player.play_video(&video, cx));
        player.read_with(cx, |player, _| {
            assert_eq!(player.current_video(), Some(video.id));
            assert_eq!(player.current_video_full(), Some(video.clone()));
        });
    }

    /// Quanto custa cada write na saída com passinho (o `frag.mp4` é
    /// curto: sem o passinho o motor o consome antes do teste olhar).
    const WRITE_PACE: Duration = Duration::from_millis(20);

    /// A saída falsa com passinho: cada write dorme, simulando o consumo
    /// do dispositivo.
    struct PacingOutput {
        inner: Box<dyn Output>,
    }

    impl Output for PacingOutput {
        fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
            self.inner.start(params)
        }
        fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
            thread::sleep(WRITE_PACE);
            self.inner.write(buf)
        }
        fn pause(&mut self) -> Result<(), OutputError> {
            self.inner.pause()
        }
        fn resume(&mut self) -> Result<(), OutputError> {
            self.inner.resume()
        }
        fn stop(&mut self) -> Result<(), OutputError> {
            self.inner.stop()
        }
        fn played_frames(&self) -> u64 {
            self.inner.played_frames()
        }
    }

    /// A fábrica do teste: entrega a ÚNICA saída com passinho.
    struct TestFactory {
        slot: Mutex<Option<Box<dyn Output>>>,
    }

    impl OutputFactory for TestFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            self.slot
                .lock()
                .expect("slot da saída de teste")
                .take()
                .ok_or_else(|| OutputError::Unavailable("a saída de teste já foi aberta".into()))
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    /// O fetch do teste: serve os bytes roteirizados por URL e conta as
    /// chamadas — o motor tem que buscar init + segmentos do vídeo.
    struct MapFetch {
        files: HashMap<String, Vec<u8>>,
        calls: AtomicUsize,
    }

    impl tidalgpui_engine::Fetch for MapFetch {
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, tidalgpui_engine::FetchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.files
                .get(url)
                .cloned()
                .ok_or_else(|| tidalgpui_engine::FetchError::Permanent("HTTP 404".into()))
        }
    }

    /// O `frag.mp4` do engine, recortado em init (até o primeiro moof) e
    /// segmentos ([moof .. próximo moof|mfra), como os testes dele fazem.
    fn dash_parts() -> (Vec<u8>, Vec<Vec<u8>>) {
        let bytes = std::fs::read(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../engine/tests/fixtures/frag.mp4"),
        )
        .expect("fixture frag.mp4");
        let mut edges = Vec::new();
        let mut at = 0usize;
        while at + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("caixa")) as usize;
            let kind = &bytes[at + 4..at + 8];
            if kind == b"moof" || kind == b"mfra" {
                edges.push(at);
            }
            let size = if size == 0 { bytes.len() - at } else { size };
            at += size;
        }
        let init = bytes[..edges[0]].to_vec();
        let mut segments = Vec::new();
        for (index, start) in edges.iter().enumerate() {
            let end = edges.get(index + 1).copied().unwrap_or(bytes.len());
            if &bytes[*start + 4..*start + 8] == b"moof" {
                segments.push(bytes[*start..end].to_vec());
            }
        }
        (init, segments)
    }

    /// O MPD de vídeo do teste: init + `repeats` segmentos de 2 s na
    /// timescale 90000, com as URLs na base dada.
    fn video_mpd(base: &str, repeats: u32) -> String {
        format!(
            r#"<MPD mediaPresentationDuration="PT60S"><Period><AdaptationSet>
<Representation id="video" codecs="avc1.640028" bandwidth="1000000" width="640" height="360">
<SegmentTemplate initialization="{base}/init.mp4" media="{base}/$Number$.m4s" startNumber="1" timescale="90000">
<SegmentTimeline><S t="0" d="180000" r="{repeats}"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
        )
    }

    /// A resposta `videos/{id}/playbackinfopostpaywall` com o manifesto
    /// DASH dado em base64, como o TIDAL manda.
    fn video_response(manifest: &str) -> String {
        format!(
            r#"{{"assetPresentation":"FULL","videoQuality":"HIGH","manifestMimeType":"application/dash+xml","manifest":"{}"}}"#,
            STANDARD.encode(manifest)
        )
    }

    /// O play do card resolve o manifesto no servidor local e o motor
    /// consome os bytes do vídeo e avança: o segundo play vence o
    /// primeiro (guarda de geração) e o que toca é o vídeo novo.
    #[gpui_kit::test]
    async fn video_card_play_resolves_and_starts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let (init, segments) = dash_parts();
        assert!(!segments.is_empty(), "o frag.mp4 tem segmentos");
        let mpd = video_mpd("https://video-teste", 24);
        let mut files = HashMap::new();
        files.insert("https://video-teste/init.mp4".to_string(), init);
        for (index, segment) in segments.iter().cycle().take(25).enumerate() {
            files.insert(
                format!("https://video-teste/{}.m4s", index + 1),
                segment.clone(),
            );
        }
        let fetch = Arc::new(MapFetch {
            files,
            calls: AtomicUsize::new(0),
        });
        let (output, _stats) = audio_out::fake::FakeOutput::shared();
        let factory = TestFactory {
            slot: Mutex::new(Some(Box::new(PacingOutput { inner: output }))),
        };
        let session = signed_in_session(cx, &server).await;
        let player = test_player_with(cx, &session, Box::new(factory), fetch.clone());

        // O playbackinfo dos dois vídeos: o MPD aponta os segmentos falsos
        // (a resposta se repete para as re-resoluções do motor).
        server.on(
            "GET",
            "/v1/videos/113264/playbackinfopostpaywall",
            ScriptedResponse::json(200, &video_response(&mpd)),
        );
        server.on(
            "GET",
            "/v1/videos/113265/playbackinfopostpaywall",
            ScriptedResponse::json(200, &video_response(&mpd)),
        );
        let video1 = test_video();
        let mut video2 = test_video();
        video2.id = model::VideoId(113_265);
        video2.title = "One More Time".to_string();

        // O segundo play sai antes de o primeiro resolver: a geração velha
        // morre e o motor recebe o vídeo novo.
        player.update(cx, |player, cx| player.play_video(&video1, cx));
        player.update(cx, |player, cx| player.play_video(&video2, cx));
        cx.condition(&player, |player, _| {
            matches!(
                player.state(),
                PlayerState::Playing { id, .. } if *id == model::TrackId(113_265)
            )
        })
        .await;
        // O motor consumiu bytes (init + segmentos) e a posição andou.
        until(cx, Duration::from_secs(10), || {
            player.read_with(cx, |player, _| player.position_secs() > 0.0)
        })
        .await;
        assert!(
            fetch.calls.load(Ordering::SeqCst) >= 2,
            "o motor buscou init + segmentos"
        );
        player.read_with(cx, |player, _| {
            assert_eq!(player.current_video(), Some(model::VideoId(113_265)));
        });
    }

    /// O PiP fecha com a sessão e descarta a geração velha: nunca toca
    /// sozinho.
    #[test]
    fn pip_closes_with_session() {
        let mut pip = VideoPip::new();
        pip.open(3);
        assert!(pip.is_open());
        assert_eq!(pip.generation(), 3);
        // A sessão caiu: fecha junto.
        pip.on_session_ended();
        assert!(!pip.is_open(), "o PiP fecha com a sessão");
        assert!(!pip.is_playing(), "fechado não toca");

        // Reabriu na geração 4; a resposta atrasada da 3 não volta.
        pip.open(4);
        pip.note_generation(3);
        assert!(!pip.is_open(), "geração velha não reabre o PiP");

        // Aberto, o áudio parou: o PiP pausa junto, nunca sozinho.
        pip.open(5);
        pip.tick(false);
        assert!(!pip.is_playing(), "sem áudio o PiP não toca");
        assert!(pip.is_open(), "pausado continua aberto");
        pip.tick(true);
        assert!(pip.is_open() && pip.is_playing());
        pip.close();
        assert!(!pip.is_open());
    }

    /// A janela do PiP é sempre no topo, pequena (400×225, centrada) e
    /// sem barra de título.
    #[gpui_kit::test]
    async fn pip_window_is_small_and_on_top(cx: &mut TestAppContext) {
        let options = cx.update(|cx| pip_window_options(cx));
        assert_eq!(options.kind, WindowKind::PopUp);
        assert!(!options.focus, "o PiP abre inativo");
        assert!(options.is_movable);
        assert!(options.titlebar.is_none(), "o PiP abre sem barra de título");
        let min = options.window_min_size.expect("mínimo do PiP");
        assert_eq!(
            (f32::from(min.width), f32::from(min.height)),
            (PIP_MIN, PIP_MIN_HEIGHT)
        );
        let bounds = match options.window_bounds {
            Some(WindowBounds::Windowed(bounds)) => bounds,
            other => panic!("o PiP abre pequeno e centralizado, veio {other:?}"),
        };
        assert_eq!(
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            (PIP_WIDTH, PIP_HEIGHT),
            "o PiP abre em 400×225"
        );
    }

    /// A faixa do catálogo e o playbackinfo BTS dela, para tocar áudio.
    fn audio_track_json(id: u64) -> String {
        format!(
            r#"{{"id":{id},"title":"Faixa {id}","duration":369,"allowStreaming":true,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
        )
    }

    /// O playbackinfo BTS com a URL de stream dada.
    fn audio_playbackinfo(id: u64, stream_url: &str) -> String {
        let manifest = format!(
            r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
        );
        let escaped = manifest.replace('"', "\\\"");
        format!(
            r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
        )
    }

    /// A resposta do vídeo com um mestre HLS (recusado: sem demux TS).
    fn hls_video_response() -> String {
        let emu = r#"{"mimeType":"video/mp4","codecs":"hls","encryptionType":"NONE","urls":["https://video-teste/master.m3u8"]}"#;
        let manifest = STANDARD.encode(emu);
        format!(
            r#"{{"assetPresentation":"FULL","manifestMimeType":"application/vnd.tidal.emu","manifest":"{manifest}"}}"#
        )
    }

    /// Tocar uma faixa limpa o vídeo: a tela esvazia e o PiP
    /// aberto fecha junto (a guarda de geração do `sync_player`).
    #[gpui_kit::test]
    async fn pip_closes_when_audio_starts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        const TRACK: u64 = 77_646_168;
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/tracks/77646168",
            ScriptedResponse::json(200, &audio_track_json(TRACK)),
        );
        server.on(
            "GET",
            "/v1/tracks/77646168/playbackinfopostpaywall",
            ScriptedResponse::json(
                200,
                &audio_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
            ),
        );
        server.on(
            "GET",
            "/v1/videos/113264/playbackinfopostpaywall",
            ScriptedResponse::json(200, &hls_video_response()),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (_window, shell) = open_shell(cx, session, player.clone(), dirs);
        let video = test_video();

        player.update(cx, |player, cx| player.play_video(&video, cx));
        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());
        cx.condition(&view, |view, _| view.video() == Some(video.id))
            .await;
        view.update(cx, |view, cx| view.toggle_pip(cx));
        view.read_with(cx, |view, _| {
            assert!(view.pip().is_open(), "o PiP abriu para o vídeo");
        });

        player.update(cx, |player, cx| {
            player.play_ids(&[model::TrackId(TRACK)], cx)
        });
        cx.condition(&view, |view, _| {
            view.video().is_none() && !view.pip().is_open()
        })
        .await;
        view.read_with(cx, |view, _| {
            assert!(
                view.pip_window.is_none(),
                "a janela do PiP fechou com o áudio"
            );
        });
    }

    /// Diretórios de teste isolados por teste.
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell`.
    fn open_shell(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
    ) -> (AnyWindowHandle, Entity<crate::shell::Shell>) {
        open_shell_sized(cx, session, player, dirs, size(px(1200.), px(800.)))
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell` no tamanho
    /// dado.
    fn open_shell_sized(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
        window_size: gpui_kit::Size<gpui_kit::Pixels>,
    ) -> (AnyWindowHandle, Entity<crate::shell::Shell>) {
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: window_size,
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        crate::shell::Shell::new(session, player, settings, Some(dirs), window, cx)
                    })
                },
            )
        })
        .expect("janela de teste")
    }

    /// Espera o elemento com o id dado aparecer na janela.
    async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        for _ in 0..500 {
            let found = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id.clone()).is_some()
                })
                .unwrap();
            if found {
                return;
            }
            cx.executor()
                .timer(std::time::Duration::from_millis(10))
                .await;
        }
        panic!("o elemento {id} não apareceu na janela");
    }

    /// A rota de vídeo abre a tela: o quadro 16:9, o título e o PiP —
    /// com o vídeo marcado pelo `open_video`.
    #[gpui_kit::test]
    async fn video_screen_opens_from_route(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let video = test_video();

        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());
        player.update(cx, |player, cx| player.play_video(&video, cx));
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Video(video.id), cx));

        until_visible(cx, window, "video-page").await;
        until_visible(cx, window, "video-title").await;
        until_visible(cx, window, "video-pip").await;
        view.read_with(cx, |view, _| {
            assert_eq!(view.video(), Some(video.id));
            assert!(!view.pip().is_open(), "o PiP nasce fechado");
        });
    }

    /// `video_screen_fits_narrow_column` (D1): numa janela estreita
    /// (coluna ~700 px), o quadro não transborda: `video-frame.width` cabe
    /// na coluna e a altura é largura × 9/16; um quadro 4:3 injetado fica
    /// inteiro (o `img` dentro do frame).
    #[gpui_kit::test]
    async fn video_screen_fits_narrow_column(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) =
            open_shell_sized(cx, session, player.clone(), dirs, size(px(960.), px(800.)));
        let video = test_video();

        player.update(cx, |player, cx| player.play_video(&video, cx));
        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());
        cx.condition(&view, |view, _| view.video() == Some(video.id))
            .await;
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Video(video.id), cx));
        until_visible(cx, window, "video-page").await;

        // Um quadro 4:3 (8×6) no canal: a página o drena e pinta.
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        tx.send(tidalgpui_engine::video::TimedFrame {
            pts_ms: 0,
            frame: tidalgpui_engine::h264::Frame {
                width: 8,
                height: 6,
                rgb: vec![0x99; 8 * 6 * 3],
            },
        })
        .expect("canal de teste");
        let gate = std::sync::Arc::new(tidalgpui_engine::video::VideoGate::primed());
        view.update(cx, |view, cx| view.inject_frames(rx, gate, cx));

        // A medida do layout converge em quadros: espera o quadro caber
        // na coluna, na proporção 16:9.
        for _ in 0..500 {
            let fits = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    let page = window.find("video-page").bounds();
                    let frame = window.find("video-frame").bounds();
                    let width = f32::from(frame.size.width);
                    let height = f32::from(frame.size.height);
                    f32::from(page.size.width) > 600.0
                        && f32::from(page.size.width) < 800.0
                        && width <= f32::from(page.size.width) + 1.0
                        && (height - width * 9.0 / 16.0).abs() <= 1.0
                })
                .unwrap();
            if fits {
                break;
            }
            cx.executor()
                .timer(std::time::Duration::from_millis(10))
                .await;
        }
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let page = window.find("video-page").bounds();
            let frame = window.find("video-frame").bounds();
            let width = f32::from(frame.size.width);
            let height = f32::from(frame.size.height);
            let column = f32::from(page.size.width);
            assert!(
                (600.0..800.0).contains(&column),
                "a coluna estreita: {column}"
            );
            assert!(
                width <= column + 1.0,
                "o quadro não transborda a coluna ({width} em {column})"
            );
            assert!(
                (height - width * 9.0 / 16.0).abs() <= 1.0,
                "a altura segue 16:9 ({width}×{height})"
            );
            let image = window.find("video-image").bounds();
            assert!(
                f32::from(image.size.width) <= width + 1.0
                    && f32::from(image.size.height) <= height + 1.0,
                "o quadro 4:3 fica inteiro dentro do frame: {image:?} em {frame:?}"
            );
        })
        .unwrap();
    }

    /// `video_route_shows_route_video` (D1): com outro vídeo tocando,
    /// abrir a rota de um vídeo diferente mostra o título da rota — nunca
    /// o vídeo antigo.
    #[gpui_kit::test]
    async fn video_route_shows_route_video(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/videos/113265",
            ScriptedResponse::json(
                200,
                r#"{"id":113265,"title":"One More Time","duration":320,
                    "artists":[{"id":8847,"name":"Daft Punk"}],
                    "releaseDate":"2000-11-13"}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Outro vídeo tocando: a tela o assume.
        let playing = test_video();
        player.update(cx, |player, cx| player.play_video(&playing, cx));
        cx.condition(&view, |view, _| view.video() == Some(playing.id))
            .await;

        // Abrir a rota de um vídeo diferente: o título na tela é o da rota.
        let route = model::VideoId(113_265);
        router.update(cx, |router, cx| router.open(Route::Video(route), cx));
        until_visible(cx, window, "video-title").await;
        cx.condition(&view, |view, _| {
            view.route_video().is_some_and(|video| video.id == route)
        })
        .await;
        view.read_with(cx, |view, _| {
            let shown = view.route_video().expect("o vídeo da rota");
            assert_eq!(shown.id, route);
            assert_eq!(shown.title, "One More Time");
            assert!(
                view.video().is_some_and(|id| id != route),
                "o antigo segue no player, não na tela"
            );
        });
    }

    /// O quadro sai em BGRA: RGB (255,0,0) vira bytes `[0,0,255,255]`,
    /// como o GPUI lê o `RenderImage`.
    #[test]
    fn frame_image_is_bgra() {
        let quadro = tidalgpui_engine::video::TimedFrame {
            pts_ms: 0,
            frame: tidalgpui_engine::h264::Frame {
                width: 1,
                height: 1,
                rgb: vec![255, 0, 0],
            },
        };
        let image = frame_image(&quadro).expect("a imagem do quadro");
        assert_eq!(
            image.as_bytes(0).expect("os bytes"),
            &[0, 0, 255, 255],
            "o vermelho foi para o canal azul"
        );
    }

    /// A página pinta o quadro que chega no canal: com o receptor falso
    /// alimentado, o `video-frame` aparece no lugar da capa.
    #[gpui_kit::test]
    async fn video_view_paints_frames(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let video = test_video();

        player.update(cx, |player, cx| player.play_video(&video, cx));
        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());
        cx.condition(&view, |view, _| view.video() == Some(video.id))
            .await;
        // Na rota do vídeo: fora dela a bomba não drena (a carga poupa
        // o vídeo).
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Video(video.id), cx));
        until_visible(cx, window, "video-page").await;

        // O canal falso com um quadro 2x2: a página o drena e pinta.
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        tx.send(tidalgpui_engine::video::TimedFrame {
            pts_ms: 0,
            frame: tidalgpui_engine::h264::Frame {
                width: 2,
                height: 2,
                rgb: vec![0x99; 2 * 2 * 3],
            },
        })
        .expect("canal de teste");
        let gate = std::sync::Arc::new(tidalgpui_engine::video::VideoGate::primed());
        view.update(cx, |view, cx| view.inject_frames(rx, gate, cx));

        until_visible(cx, window, "video-frame").await;
    }

    /// O dreno respeita o teto: com 100 quadros no canal e o relógio
    /// parado, a espera para em 12 e o resto fica no canal (o canal
    /// cheio segura a carga — backpressure, não RAM sem teto).
    #[gpui_kit::test]
    async fn drain_frames_respeita_teto(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (_window, shell) = open_shell(cx, session, player.clone(), dirs);
        let view = shell.read_with(cx, |shell, _| shell.video_view().clone());

        // 100 quadros 2x2 junto do relógio (1 ms entre eles): sem teto,
        // todos cairiam na espera.
        let (tx, rx) = std::sync::mpsc::channel();
        for pts in 0..100u32 {
            tx.send(tidalgpui_engine::video::TimedFrame {
                pts_ms: pts,
                frame: tidalgpui_engine::h264::Frame {
                    width: 2,
                    height: 2,
                    rgb: vec![0x99; 2 * 2 * 3],
                },
            })
            .expect("canal de teste");
        }
        let gate = std::sync::Arc::new(tidalgpui_engine::video::VideoGate::primed());
        view.update(cx, |view, cx| view.inject_frames(rx, gate, cx));
        view.update(cx, |view, cx| {
            view.drain_frames(cx);
        });
        view.read_with(cx, |view, _| {
            let espera = view.pending.len();
            let resto = view
                .frames_rx
                .as_ref()
                .map(|rx| rx.try_iter().count())
                .unwrap_or(0);
            assert!(
                espera <= super::PENDING_TETO,
                "a espera para no teto: {espera}"
            );
            // 12 drenados (11 na espera + 1 pintado): o resto segue no canal.
            assert_eq!(
                espera + resto,
                99,
                "só o teto saiu do canal: espera {espera}, resto {resto}"
            );
            assert!(resto > 0, "o canal ainda guarda o resto");
        });
    }
}
