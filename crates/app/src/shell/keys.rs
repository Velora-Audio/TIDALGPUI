//! Os atalhos globais do TIDAL desktop e o cartão que os lista.
//!
//! As teclas que um campo de texto usa (Space, letras, `/`, `?`, setas com
//! Ctrl ou Shift, Escape) só valem no contexto `Shell && !Input && !Dialog`:
//! com um campo focado elas são dele, e com um diálogo aberto, dele. As combinações que não escrevem nada (Ctrl+F,
//! Ctrl+Q…) valem sempre; onde o campo liga a mesma tecla, o contexto dele,
//! mais fundo, vence.
//!
//! Os handlers moram na raiz da shell, que segura o foco quando nada mais o
//! segura — sem isso a tecla não passaria por ela.

use gpui_kit::base::TestSupportExt;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, BoxShadow, Context, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, StatefulInteractiveElement, Styled, Window, actions,
    div, point, px,
};
use tidalgpui_model as model;

use crate::messages;
use crate::router::Route;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::radius;
use crate::theme::tracked_caps;

use super::Shell;

#[cfg(test)]
mod tests;

/// O contexto de teclado da raiz da shell (principal e compacta).
pub(super) const CONTEXT: &str = "Shell";
/// Onde valem as teclas que um campo de texto também usa.
const OUTSIDE_TEXT: &str = "Shell && !Input && !Dialog";

/// O passo do volume, em pontos percentuais, e o do seek, em segundos.
const VOLUME_STEP: i8 = 5;
const SEEK_STEP_SECS: f64 = 10.0;

actions!(
    shortcuts,
    [
        TogglePlay,
        PreviousTrack,
        NextTrack,
        VolumeUp,
        VolumeDown,
        SeekBack,
        SeekForward,
        ToggleMute,
        ToggleLike,
        ToggleShuffle,
        CycleRepeat,
        ToggleQueue,
        ToggleLyrics,
        FocusSearch,
        GoHome,
        GoLikedSongs,
        ShowShortcuts,
        OpenSettings,
        Dismiss,
        CloseWindow,
        Quit
    ]
);

/// A tecla com Ctrl no Linux e no Windows, Cmd no macOS.
macro_rules! command {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

pub(super) fn init(cx: &mut App) {
    let outside = Some(OUTSIDE_TEXT);
    // O macOS já usa Cmd+H para esconder o app.
    let home = if cfg!(target_os = "macos") {
        "cmd-shift-h"
    } else {
        "ctrl-h"
    };
    cx.bind_keys([
        KeyBinding::new("space", TogglePlay, outside),
        KeyBinding::new(command!("left"), PreviousTrack, outside),
        KeyBinding::new(command!("right"), NextTrack, outside),
        KeyBinding::new(command!("up"), VolumeUp, outside),
        KeyBinding::new(command!("down"), VolumeDown, outside),
        KeyBinding::new("shift-left", SeekBack, outside),
        KeyBinding::new("shift-right", SeekForward, outside),
        KeyBinding::new("m", ToggleMute, outside),
        KeyBinding::new("b", ToggleLike, outside),
        KeyBinding::new("s", ToggleShuffle, outside),
        KeyBinding::new("r", CycleRepeat, outside),
        KeyBinding::new("q", ToggleQueue, outside),
        KeyBinding::new("l", ToggleLyrics, outside),
        KeyBinding::new("/", FocusSearch, outside),
        // O `?` chega com ou sem o Shift, conforme a plataforma e o layout.
        KeyBinding::new("?", ShowShortcuts, outside),
        KeyBinding::new("shift-?", ShowShortcuts, outside),
        KeyBinding::new("shift-/", ShowShortcuts, outside),
        KeyBinding::new("escape", Dismiss, outside),
        KeyBinding::new(command!("f"), FocusSearch, None),
        KeyBinding::new(command!("/"), ShowShortcuts, None),
        KeyBinding::new(home, GoHome, None),
        KeyBinding::new(command!("l"), GoLikedSongs, None),
        KeyBinding::new(command!(","), OpenSettings, None),
        KeyBinding::new(command!("w"), CloseWindow, None),
        KeyBinding::new(command!("q"), Quit, None),
    ]);
}

impl Shell {
    /// Os atalhos que valem nas duas janelas: player, fechar e sair.
    pub(super) fn player_shortcuts<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &TogglePlay, _, cx| {
            this.player.update(cx, |player, cx| player.toggle(cx));
        }))
        .on_action(cx.listener(|this, _: &PreviousTrack, _, cx| {
            this.player.update(cx, |player, cx| {
                if player.current_track().is_some() {
                    player.prev(cx);
                }
            });
        }))
        .on_action(cx.listener(|this, _: &NextTrack, _, cx| {
            this.player.update(cx, |player, cx| {
                if player.current_track().is_some() {
                    player.next(cx);
                }
            });
        }))
        .on_action(cx.listener(|this, _: &VolumeUp, _, cx| {
            this.player
                .update(cx, |player, cx| player.volume_by(VOLUME_STEP, cx));
        }))
        .on_action(cx.listener(|this, _: &VolumeDown, _, cx| {
            this.player
                .update(cx, |player, cx| player.volume_by(-VOLUME_STEP, cx));
        }))
        .on_action(cx.listener(|this, _: &SeekBack, _, cx| {
            this.player
                .update(cx, |player, cx| player.seek_by(-SEEK_STEP_SECS, cx));
        }))
        .on_action(cx.listener(|this, _: &SeekForward, _, cx| {
            this.player
                .update(cx, |player, cx| player.seek_by(SEEK_STEP_SECS, cx));
        }))
        .on_action(cx.listener(|this, _: &ToggleMute, _, cx| {
            this.player.update(cx, |player, cx| player.toggle_mute(cx));
            // Igual ao botão da barra: o mudo persiste para reabrir mutado.
            let before = this.player.read(cx).volume_before_mute();
            let dirs = this.dirs.clone();
            this.settings.update(cx, |settings, _| {
                let _ = settings.set_volume_before_mute(before, dirs.as_ref());
            });
        }))
        .on_action(cx.listener(|this, _: &ToggleLike, _, cx| {
            if let Some(id) = this.player.read(cx).current_track() {
                super::like::toggle(model::FavoriteItem::Track(id), cx);
            }
        }))
        .on_action(cx.listener(|this, _: &ToggleShuffle, _, cx| {
            this.player.update(cx, |player, cx| {
                let on = !player.shuffle();
                player.set_shuffle(on, cx);
            });
        }))
        .on_action(cx.listener(|this, _: &CycleRepeat, _, cx| {
            this.player.update(cx, |player, cx| player.cycle_repeat(cx));
        }))
        .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
            this.request_close(window, cx);
        }))
        .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
    }

    /// Os atalhos da janela principal: painéis, páginas, busca e o cartão.
    pub(super) fn main_shortcuts<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &ToggleQueue, _, cx| {
            this.queue_panel.update(cx, |panel, cx| panel.toggle(cx));
        }))
        .on_action(cx.listener(|this, _: &ToggleLyrics, _, cx| {
            this.now_playing.update(cx, |now, cx| now.toggle_lyrics(cx));
        }))
        .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
            // A busca fica atrás do diálogo aberto: o foco é dele.
            if this.dialogs.read(cx).is_open() {
                return;
            }
            this.close_now_playing(window, cx);
            this.search
                .update(cx, |search, cx| search.focus(window, cx));
        }))
        .on_action(cx.listener(|this, _: &GoHome, window, cx| this.go_to(Route::Home, window, cx)))
        .on_action(cx.listener(|this, _: &GoLikedSongs, window, cx| {
            this.go_to(Route::LikedSongs, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| this.show_shortcuts(true, cx)))
        .on_action(
            cx.listener(|this, _: &OpenSettings, window, cx| {
                this.go_to(Route::Settings, window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
    }

    /// O Esc, uma camada por vez (a1 §22): o cartão de atalhos (o
    /// diálogo, quando aberto, fica com o Esc dele: este atalho não vale
    /// nesse contexto); as letras em tela cheia; a tela cheia da janela;
    /// por fim o now playing.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now_playing_open = self.player.read(cx).now_playing_open();
        if self.shortcuts_open {
            self.show_shortcuts(false, cx);
        } else if self.whats_new_open {
            self.show_whats_new(false, cx);
        } else if now_playing_open && self.now_playing.read(cx).lyrics_fullscreen() {
            self.now_playing
                .update(cx, |now, cx| now.set_lyrics_fullscreen(false, cx));
        } else if now_playing_open && window.is_fullscreen() {
            window.toggle_fullscreen();
            cx.notify();
        } else if now_playing_open {
            self.close_now_playing(window, cx);
        } else if self.now_playing.read(cx).lyrics_panel_open() {
            self.now_playing
                .update(cx, |now, cx| now.close_lyrics_panel(cx));
        } else {
            cx.propagate();
        }
    }

    fn close_now_playing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.read(cx).now_playing_open() {
            self.now_playing.update(cx, |now, cx| now.close(window, cx));
        }
    }

    /// Abre a página pelo atalho: o now playing sai da frente.
    fn go_to(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.close_now_playing(window, cx);
        self.router.update(cx, |router, cx| router.open(route, cx));
    }

    fn show_shortcuts(&mut self, open: bool, cx: &mut Context<Self>) {
        self.shortcuts_open = open;
        cx.notify();
    }
}

/// Medidas do cartão de atalhos do TIDAL desktop.
const CARD_MAX_WIDTH: f32 = 972.0;
const CARD_MIN_WIDTH: f32 = 280.0;
const CARD_SIDE_ROOM: f32 = 128.0;
const CARD_HEIGHT_ROOM: f32 = 220.0;
const CARD_PADDING: f32 = 24.0;
const CARD_RADIUS: f32 = 16.0;
const COLUMN_GAP: f32 = 30.0;
const ROW_HEIGHT: f32 = 55.0;
const KEYCAP_HEIGHT: f32 = 26.0;
const KEYCAP_MIN_WIDTH: f32 = 24.0;
const FADE: std::time::Duration = std::time::Duration::from_millis(200);

/// As linhas do cartão: as teclas e o que elas fazem.
fn rows() -> [(&'static str, &'static str); 23] {
    let mac = cfg!(target_os = "macos");
    let on = |ctrl: &'static str, cmd: &'static str| if mac { cmd } else { ctrl };
    [
        (
            messages::KEY_SPACE.text(),
            messages::SHORTCUT_PLAY_PAUSE.text(),
        ),
        (
            on("Ctrl+←  /  Ctrl+→", "Cmd+←  /  Cmd+→"),
            messages::SHORTCUT_PREVIOUS_NEXT.text(),
        ),
        ("Shift+←  /  Shift+→", messages::SHORTCUT_SEEK.text()),
        (
            on("Ctrl+↑  /  Ctrl+↓", "Cmd+↑  /  Cmd+↓"),
            messages::SHORTCUT_VOLUME.text(),
        ),
        ("M", messages::SHORTCUT_MUTE.text()),
        ("B", messages::SHORTCUT_LIKE.text()),
        ("S", messages::SHORTCUT_SHUFFLE.text()),
        ("R", messages::SHORTCUT_REPEAT.text()),
        ("Q", messages::SHORTCUT_QUEUE.text()),
        ("L", messages::SHORTCUT_LYRICS.text()),
        ("Esc", messages::SHORTCUT_LEAVE_LYRICS.text()),
        ("Shift+↑  /  Shift+↓", messages::SHORTCUT_EXTEND.text()),
        ("Delete", messages::SHORTCUT_REMOVE.text()),
        (on("Ctrl+A", "Cmd+A"), messages::SHORTCUT_SELECT_ALL.text()),
        (on("Ctrl+F  or  /", "Cmd+F  or  /"), messages::SEARCH.text()),
        (on("Ctrl+B", "Cmd+B"), messages::SHORTCUT_SIDEBAR.text()),
        ("Alt+←  /  Alt+→", messages::SHORTCUT_BACK_FORWARD.text()),
        (on("Ctrl+H", "Cmd+Shift+H"), messages::HOME.text()),
        (on("Ctrl+L", "Cmd+L"), messages::TRACKS_TITLE.text()),
        (
            on("Ctrl+/ or ?", "Cmd+/ or ?"),
            messages::KEYBOARD_SHORTCUTS.text(),
        ),
        (on("Ctrl+,", "Cmd+,"), messages::SETTINGS.text()),
        (
            on("Ctrl+W", "Cmd+W"),
            messages::SHORTCUT_CLOSE_WINDOW.text(),
        ),
        (on("Ctrl+Q", "Cmd+Q"), messages::QUIT.text()),
    ]
}

#[derive(Debug, PartialEq)]
enum KeyPart {
    /// Uma tecla, desenhada como tecla.
    Key(String),
    /// A palavra ou a barra entre dois jeitos de apertar.
    Between(&'static str),
}

/// `Ctrl+←  /  Ctrl+→` em teclas: cada tecla de cada combinação, com o que
/// separa as alternativas como texto. A barra é tecla quando vem depois de
/// "or".
fn key_parts(keys: &str) -> Vec<KeyPart> {
    let mut parts = Vec::new();
    let mut previous = None;
    let mut tokens = keys.split_whitespace().peekable();
    while let Some(token) = tokens.next() {
        let separates = token == "/"
            && previous.is_some_and(|previous| previous != "or")
            && tokens.peek().is_some_and(|next| *next != "or");
        if token == "or" {
            parts.push(KeyPart::Between("or"));
        } else if separates {
            parts.push(KeyPart::Between("/"));
        } else {
            parts.extend(token.split('+').map(|key| KeyPart::Key(tracked_caps(key))));
        }
        previous = Some(token);
    }
    parts
}

fn keycap(key: &str, tidal: &Palette) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .h(px(KEYCAP_HEIGHT))
        .min_w(px(KEYCAP_MIN_WIDTH))
        .px(px(8.0))
        .items_center()
        .justify_center()
        .rounded(px(2.0))
        .bg(tidal.keycap)
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tidal.text_10)
        .child(key.to_owned())
}

fn shortcut_row(keys: &str, what: &'static str, tidal: &Palette) -> impl IntoElement {
    h_flex()
        .h(px(ROW_HEIGHT))
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tidal.card_description)
                .child(what),
        )
        .children(key_parts(keys).into_iter().map(|part| {
            match part {
                KeyPart::Key(key) => keycap(&key, tidal).into_any_element(),
                KeyPart::Between(text) => div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tidal.card_description)
                    .child(match text {
                        "or" => messages::KEY_OR.text(),
                        other => other,
                    })
                    .into_any_element(),
            }
        }))
}

impl Shell {
    /// O cartão de atalhos sobre a janela: o título com a tecla `?` e o X,
    /// depois duas colunas. Clicar fora dele fecha.
    pub(super) fn shortcuts_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tidal = cx.tidal().clone();
        let viewport = window.viewport_size();
        let width =
            (f32::from(viewport.width) - CARD_SIDE_ROOM).clamp(CARD_MIN_WIDTH, CARD_MAX_WIDTH);
        let height = (f32::from(viewport.height) - CARD_HEIGHT_ROOM).max(120.0);
        let rows = rows();
        let columns = rows.chunks(rows.len().div_ceil(2)).map(|half| {
            v_flex().flex_1().min_w_0().children(
                half.iter()
                    .map(|(keys, what)| shortcut_row(keys, what, &tidal)),
            )
        });
        let card = v_flex()
            .id("shortcuts-card")
            .test_support()
            .occlude()
            .w(px(width))
            .p(px(CARD_PADDING))
            .gap(px(CARD_PADDING))
            .rounded(px(CARD_RADIUS))
            .bg(tidal.overlay)
            .shadow(vec![BoxShadow {
                color: tidal.shadow,
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(tidal.text_10)
            .child(
                h_flex()
                    .min_h(px(32.0))
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .child(messages::KEYBOARD_SHORTCUTS.text()),
                    )
                    .child(keycap("?", &tidal))
                    .child(div().flex_1())
                    .child(
                        Button::new("shortcuts-close")
                            .rounded(px(radius::PILL))
                            .ghost()
                            .tooltip(messages::CLOSE.text())
                            .icon(Icon::new(IconName::Close).with_size(px(18.0)))
                            .on_click(cx.listener(|this, _, _, cx| this.show_shortcuts(false, cx))),
                    ),
            )
            .child(
                h_flex()
                    .id("shortcuts-rows")
                    .max_h(px(height))
                    .overflow_y_scroll()
                    .items_start()
                    .gap(px(COLUMN_GAP))
                    .children(columns),
            );
        let card = if cx.reduce_motion() {
            card.into_any_element()
        } else {
            card.with_animation(
                "shortcuts-fade",
                Animation::new(FADE).with_easing(cubic_bezier(0.65, 0.0, 0.35, 1.0)),
                |card, progress| card.opacity(progress),
            )
            .into_any_element()
        };
        div()
            .id("shortcuts-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| this.show_shortcuts(false, cx)))
            .child(card)
            .into_any_element()
    }
}
