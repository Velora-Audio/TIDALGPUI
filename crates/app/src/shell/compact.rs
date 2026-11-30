//! Modo compacto (mini-player): uma janela própria que toma o lugar da
//! principal (a troca mora em [`super::window`]), então continua sendo uma
//! entrada só na taskbar. Entrar guarda os bounds lógicos da principal; sair
//! abre a principal neles. Constantes medidas do CSS do TIDAL (recon §1.10);
//! toda a geometria é em px lógicos — o zoom não entra na conta.

use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    Window, WindowControlArea, div, linear_color_stop, linear_gradient, px, relative,
};

use crate::messages;
use crate::player::PlayerState;
use crate::theme::media;
use crate::theme::palette::Palette;

use super::window::swap_window;
use super::{Shell, ToggleCompact, icon, keys};

/// O tamanho padrão da janela compacta (lógico) e o mínimo que ela aceita.
const COMPACT_SIZE: f32 = 320.0;
pub(super) const COMPACT_MIN_SIZE: f32 = 200.0;
/// Um tamanho salvo acima disso é desconfiado (vem de outro monitor ou de
/// um bug) e volta ao padrão.
const SAVED_SIZE_LIMIT: f32 = 900.0;
/// Até esta largura o título encolhe para 14 pt.
const NARROW_WIDTH: f32 = 280.0;
const TITLE_SIZE: f32 = 16.0;
const TITLE_SIZE_NARROW: f32 = 14.0;
/// Os botões redondos ficam a 12 px da borda, com 8 px entre eles.
const BUTTON_SIZE: f32 = 32.0;
const BUTTON_INSET: f32 = 12.0;
const BUTTON_GAP: f32 = 8.0;
/// A barra de progresso do pé, em px.
const PROGRESS_HEIGHT: f32 = 4.0;
/// Quanto o redimensionamento precisa parar para o tamanho ir ao disco.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

/// O tamanho lógico da janela compacta para o tamanho salvo: o padrão quando
/// não há ou quando passa de [`SAVED_SIZE_LIMIT`], e nunca abaixo do mínimo.
pub(super) fn compact_size(saved: Option<[f32; 2]>) -> [f32; 2] {
    let [width, height] = match saved {
        Some([width, height]) if width <= SAVED_SIZE_LIMIT && height <= SAVED_SIZE_LIMIT => {
            [width, height]
        }
        _ => [COMPACT_SIZE, COMPACT_SIZE],
    };
    [width.max(COMPACT_MIN_SIZE), height.max(COMPACT_MIN_SIZE)]
}

/// O tamanho do título para a largura da janela.
fn title_size(width: f32) -> f32 {
    if width <= NARROW_WIDTH {
        TITLE_SIZE_NARROW
    } else {
        TITLE_SIZE
    }
}

impl Shell {
    /// Inverte o modo compacto (o atalho Ctrl+Shift+M e o botão da player bar).
    pub(super) fn toggle_compact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.settings.read(cx).compact;
        self.set_compact(on, window, cx);
    }

    /// Entra no compacto ou sai dele: grava a escolha e troca de janela no
    /// fim do ciclo (a nova desenha a própria shell, que aqui está em
    /// update). Entrar guarda os bounds da principal; sair grava o tamanho
    /// compacto atual.
    pub(super) fn set_compact(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (current, saved) = {
            let settings = self.settings.read(cx);
            (settings.compact, settings.compact_size)
        };
        if on == current {
            return;
        }
        let recorded = if on {
            self.main_bounds = Some(window.window_bounds());
            saved
        } else {
            windowed_size(window).or(saved)
        };
        self.persist_compact(on, recorded, cx);
        let shell = cx.entity();
        cx.defer(move |cx| swap_window(shell, cx));
    }

    /// Grava `compact`/`compact_size` nas configurações.
    pub(super) fn persist_compact(
        &mut self,
        compact: bool,
        size: Option<[f32; 2]>,
        cx: &mut Context<Self>,
    ) {
        let dirs = self.dirs.clone();
        if let Err(error) = self.settings.update(cx, |settings, _| {
            settings.set_compact_mode(compact, size, dirs.as_ref())
        }) {
            log::warn!("não foi possível gravar o modo compacto: {error}");
        }
        cx.notify();
    }

    /// A compacta mudou de tamanho: as configurações guardam o novo na hora e
    /// o disco, quando o arrasto sossega.
    pub(super) fn compact_resized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.settings.read(cx);
        if !settings.compact || !self.window_compact {
            return;
        }
        let Some(size) = windowed_size(window) else {
            return;
        };
        if settings.compact_size == Some(size) {
            return;
        }
        self.settings
            .update(cx, |settings, _| settings.compact_size = Some(size));
        self.compact_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.save_settings(cx));
        }));
    }

    /// Leva as configurações da memória para o arquivo.
    pub(super) fn save_settings(&self, cx: &mut Context<Self>) {
        let Some(dirs) = &self.dirs else {
            return;
        };
        if let Err(error) = self.settings.read(cx).save(dirs) {
            log::warn!("não foi possível gravar o tamanho compacto: {error}");
        }
    }

    /// O fechar desenhado pelo app (o X da barra de título e o do
    /// mini-player): a mesma regra da bandeja que o fechar do gerenciador de
    /// janelas — esconde com ela à vista ou com o "fechar continua", senão
    /// sai.
    pub(super) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.settings.read(cx).close_keeps_playing;
        #[cfg(target_os = "linux")]
        if let Some(tray) = &self.tray {
            tray.close(window, keep, cx);
            return;
        }
        if keep {
            window.minimize_window();
        } else {
            cx.quit();
        }
    }

    /// A vista compacta: a capa de fundo (o `image_placeholder` do tema, como
    /// a player bar sem capa), o véu de gradiente, o Expand no canto e, no pé,
    /// título, artista, transporte e a barra de progresso.
    pub(super) fn compact_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // O mini-player é todo texto branco sobre fundo escuro: a paleta
        // escura nos dois temas.
        let tidal = Palette::dark();
        let width = f32::from(window.bounds().size.width);
        let player = self.player.read(cx);
        let (title, artist) = player
            .now_playing()
            .map(|(title, artist)| (title.to_owned(), artist.to_owned()))
            .unwrap_or_else(|| (messages::NOTHING_PLAYING.text().to_owned(), String::new()));
        let (paused, fraction) = match player.state() {
            PlayerState::Playing {
                paused,
                position_secs,
                duration_secs,
                ..
            } => {
                let fraction = if *duration_secs > 0 {
                    (position_secs / f64::from(*duration_secs)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                (*paused, fraction)
            }
            _ => (true, 0.0),
        };
        let enabled = player.current_track().is_some();
        let play_icon = if paused {
            "player-play"
        } else {
            "player-pause"
        };

        let root = v_flex()
            .id("compact-view")
            .test_support()
            .track_focus(&self.focus)
            .key_context(keys::CONTEXT);
        Self::player_shortcuts(root, cx)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(tidal.image_placeholder)
            .on_action(
                cx.listener(|this, _: &ToggleCompact, window, cx| this.toggle_compact(window, cx)),
            )
            // O véu também é a alça: sem barra de título, arrastar o fundo
            // move a janela (os botões o ocluem).
            .child(
                div()
                    .id("compact-drag")
                    .absolute()
                    .inset_0()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(media::scrim(0.35), 0.0),
                        linear_color_stop(media::scrim(0.7), 1.0),
                    ))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(BUTTON_INSET))
                    .left(px(BUTTON_INSET))
                    .occlude()
                    .child(
                        circle_button("compact-expand", icon("expand", 24.0), false).on_click(
                            cx.listener(|this, _, window, cx| this.set_compact(false, window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(BUTTON_INSET))
                    .right(px(BUTTON_INSET))
                    .occlude()
                    .child(
                        circle_button("compact-close", Icon::new(IconName::Close), false).on_click(
                            cx.listener(|this, _, window, cx| this.request_close(window, cx)),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .absolute()
                    .left(px(BUTTON_INSET))
                    .right(px(BUTTON_INSET))
                    .bottom(px(BUTTON_INSET))
                    .gap(px(BUTTON_GAP))
                    .child(
                        div()
                            .id("compact-title")
                            .text_color(media::ink())
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(title_size(width)))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(media::ink().opacity(0.7))
                            .truncate()
                            .child(artist),
                    )
                    .child(
                        h_flex()
                            .justify_center()
                            .items_center()
                            .gap(px(BUTTON_GAP))
                            .occlude()
                            .child(
                                circle_button(
                                    "compact-previous",
                                    icon("player-previous", 24.0),
                                    !enabled,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.player.update(cx, |player, cx| player.prev(cx));
                                    },
                                )),
                            )
                            .child(
                                circle_button("compact-play", icon(play_icon, 24.0), !enabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |player, cx| player.toggle(cx));
                                    })),
                            )
                            .child(
                                circle_button("compact-next", icon("player-next", 24.0), !enabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |player, cx| player.next(cx));
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(PROGRESS_HEIGHT))
                            .rounded(px(PROGRESS_HEIGHT / 2.0))
                            .bg(media::ink().opacity(0.2))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction))
                                    .rounded(px(PROGRESS_HEIGHT / 2.0))
                                    .bg(media::ink()),
                            ),
                    ),
            )
            // A recusa de um `B` aqui também se vê.
            .child(self.toasts.clone())
    }
}

/// O tamanho lógico da janela; `None` maximizada ou em tela cheia (não é um
/// tamanho para guardar).
fn windowed_size(window: &Window) -> Option<[f32; 2]> {
    if window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let size = window.bounds().size;
    Some([f32::from(size.width), f32::from(size.height)])
}

/// Botão redondo do mini-player: 32 px, ícone branco, fundo escuro translúcido.
fn circle_button(id: &'static str, icon: Icon, disabled: bool) -> Button {
    Button::new(id)
        .ghost()
        .disabled(disabled)
        .icon(icon.text_color(media::ink()))
        .h(px(BUTTON_SIZE))
        .w(px(BUTTON_SIZE))
        .p_0()
        .rounded_full()
        .bg(media::scrim(0.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As constantes medidas do CSS do TIDAL e as regras de tamanho: o padrão
    /// 320×320, o mínimo 200×200, o tamanho salvo acima de 900 é desconfiado
    /// e a faixa estreita (≤ 280) encolhe o título para 14.
    #[test]
    fn compact_geometry_matches_constants() {
        assert_eq!(COMPACT_SIZE, 320.0);
        assert_eq!(COMPACT_MIN_SIZE, 200.0);
        assert_eq!(SAVED_SIZE_LIMIT, 900.0);
        assert_eq!(compact_size(None), [320.0, 320.0]);
        assert_eq!(compact_size(Some([400.0, 360.0])), [400.0, 360.0]);
        assert_eq!(compact_size(Some([100.0, 150.0])), [200.0, 200.0]);
        assert_eq!(
            compact_size(Some([1200.0, 300.0])),
            [320.0, 320.0],
            "acima de 900 o tamanho salvo é desconfiado"
        );
        assert_eq!(compact_size(Some([900.0, 900.0])), [900.0, 900.0]);
        assert_eq!(title_size(320.0), 16.0);
        assert_eq!(title_size(281.0), 16.0);
        assert_eq!(title_size(280.0), 14.0);
        assert_eq!(title_size(200.0), 14.0);
        assert_eq!(BUTTON_SIZE, 32.0);
        assert_eq!(BUTTON_INSET, 12.0);
        assert_eq!(BUTTON_GAP, 8.0);
        assert_eq!(PROGRESS_HEIGHT, 4.0);
    }
}
