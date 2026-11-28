//! Os diálogos de playlist (`dialogs.rs` do TidalFast): a pergunta de
//! duplicata e o seletor de playlists.
//!
//! Um de cada vez, sobre um fundo escurecido. Enter envia, Esc fecha e o
//! clique fora do cartão fecha. Enquanto há um aberto os atalhos da shell
//! que usam teclas de texto ficam quietos ([`super::keys`]).
//!
//! Quem abre chama [`show`]; as escritas são de [`crate::playlists`].

use gpui_kit::base::TestSupportExt;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, AppContext, BoxShadow, Context, Entity, FocusHandle,
    Focusable, Global, Hsla, InteractiveElement, IntoElement, KeyBinding, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, actions, div, hsla, point, px,
};
use tidalgpui_model as model;
use tidalgpui_model::PlaylistId;

use super::playlist_picker::{Chosen, PlaylistPicker};
use super::{like, with_text_style};
use crate::playlists::{Event, Playlists};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::typography;

#[cfg(test)]
mod tests;

actions!(dialog, [Close, Submit]);

const CONTEXT: &str = "Dialog";

/// A largura do cartão.
const WIDTH: f32 = 420.0;
/// O respiro mínimo entre o cartão e a janela.
const MARGIN: f32 = 25.0;
const BACKDROP_FADE: std::time::Duration = std::time::Duration::from_millis(350);
const CARD_FADE: std::time::Duration = std::time::Duration::from_millis(200);

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
    ]);
}

/// O diálogo pedido.
pub(super) enum Request {
    /// "Show all playlists": o seletor filtrado.
    Picker(Vec<model::Track>),
}

struct Shared(Entity<Dialogs>);

impl Global for Shared {}

/// Publica o anfitrião da shell para [`show`].
pub(super) fn install(dialogs: &Entity<Dialogs>, cx: &mut App) {
    cx.set_global(Shared(dialogs.clone()));
}

/// Abre o diálogo pedido (no lugar do que houver); sem shell, não faz nada.
pub(super) fn show(request: Request, window: &mut Window, cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
        shared.update(cx, |dialogs, cx| dialogs.show(request, window, cx));
    }
}

enum Open {
    Duplicates {
        playlist: PlaylistId,
        name: String,
        tracks: Vec<model::Track>,
        duplicates: Vec<String>,
    },
    Picker {
        picker: Entity<PlaylistPicker>,
        _chosen: Subscription,
    },
}

/// O anfitrião dos diálogos: uma entidade da shell.
pub(super) struct Dialogs {
    playlists: Entity<Playlists>,
    open: Option<Open>,
    focus: FocusHandle,
    /// Um diálogo que nasceu sem janela pega o foco ao ser desenhado.
    wants_focus: bool,
    /// Numera as aberturas (a chave das animações).
    serial: u64,
    _events: Subscription,
}

impl Dialogs {
    pub(super) fn new(playlists: Entity<Playlists>, cx: &mut Context<Self>) -> Self {
        let _events = cx.subscribe(&playlists, |this, _, event, cx| this.on_event(event, cx));
        Self {
            playlists,
            open: None,
            focus: cx.focus_handle(),
            wants_focus: false,
            serial: 0,
            _events,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.wants_focus = false;
            cx.notify();
        }
    }

    fn on_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Duplicates {
                playlist,
                name,
                tracks,
                duplicates,
            } => {
                self.replace(
                    Open::Duplicates {
                        playlist: playlist.clone(),
                        name: name.clone(),
                        tracks: tracks.clone(),
                        duplicates: duplicates.clone(),
                    },
                    cx,
                );
                self.wants_focus = true;
            }
            Event::Reset => self.close(cx),
        }
    }

    fn replace(&mut self, open: Open, cx: &mut Context<Self>) {
        self.serial += 1;
        self.open = Some(open);
        cx.notify();
    }

    fn show(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let Request::Picker(tracks) = request;
        let playlists = self.playlists.clone();
        let picker = cx.new(|cx| PlaylistPicker::new(playlists, tracks, window, cx));
        let _chosen = cx.subscribe(&picker, |this, _, _: &Chosen, cx| this.close(cx));
        // O filtro recebe o foco.
        let focus = picker.read(cx).input().read(cx).focus_handle(cx);
        let open = Open::Picker { picker, _chosen };
        self.replace(open, cx);
        self.wants_focus = false;
        window.focus(&focus, cx);
    }

    /// O botão principal e o Enter.
    fn submit(&mut self, cx: &mut Context<Self>) {
        let playlists = self.playlists.clone();
        match &mut self.open {
            None => {}
            Some(Open::Duplicates {
                playlist, tracks, ..
            }) => {
                let (id, tracks) = (playlist.clone(), std::mem::take(tracks));
                self.close(cx);
                playlists.update(cx, |playlists, cx| playlists.add_now(id, tracks, cx));
            }
            Some(Open::Picker { picker, .. }) => {
                let picker = picker.clone();
                // O seletor avisa de volta: fora deste update.
                cx.defer(move |cx| picker.update(cx, |picker, cx| picker.submit(cx)));
            }
        }
    }

    fn duplicates_body(
        &self,
        name: &str,
        tracks: usize,
        duplicates: &[String],
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = if tracks == 1 {
            "Track already in this playlist"
        } else {
            "Tracks already in this playlist"
        };
        v_flex()
            .w_full()
            .child(heading_text(heading, typography::HEADING_20).text_size(px(20.0)))
            .child(
                text_line("dialog-body", duplicate_message(name, duplicates, tracks))
                    .mt(px(8.0))
                    .mb(px(20.0))
                    .text_size(px(14.0))
                    .text_color(tidal.text_30),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(16.0))
                    .justify_end()
                    .child(pill(
                        "dialog-submit",
                        "Add anyway",
                        (tidal.text_10, tidal.window_bg),
                        cx.listener(|this, _, _, cx| this.submit(cx)),
                        cx,
                    ))
                    .child(cancel_pill(tidal, cx)),
            )
            .into_any_element()
    }

    fn picker_body(&self, picker: &Entity<PlaylistPicker>, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap(px(16.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(heading_text("Add to playlist", typography::HEADING_10))
                    .child(close_button(24.0, cx)),
            )
            .child(picker.clone())
            .into_any_element()
    }
}

impl Render for Dialogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let Some(open) = self.open.take() else {
            return gpui_kit::Empty.into_any_element();
        };
        let body = match &open {
            Open::Duplicates {
                name,
                tracks,
                duplicates,
                ..
            } => self.duplicates_body(name, tracks.len(), duplicates, &tidal, cx),
            Open::Picker { picker, .. } => self.picker_body(picker, cx),
        };
        self.open = Some(open);
        if std::mem::take(&mut self.wants_focus) {
            window.focus(&self.focus, cx);
        }
        let viewport = window.viewport_size();
        let width = WIDTH.min(f32::from(viewport.width) - 2.0 * MARGIN);
        let height = f32::from(viewport.height) - 2.0 * MARGIN;
        let card = div()
            .id("dialog-card")
            .test_support()
            .occlude()
            .w(px(width))
            .max_h(px(height))
            .overflow_y_scroll()
            .p(px(24.0))
            .rounded(px(16.0))
            .bg(tidal.overlay)
            .shadow(vec![BoxShadow {
                color: tidal.shadow,
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(tidal.text_10)
            .child(body);
        let reduced = cx.reduce_motion();
        let card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ("dialog-card-fade", self.serial),
                fade(CARD_FADE),
                |card, progress| card.opacity(progress),
            )
            .into_any_element()
        };
        let backdrop = div()
            .id("dialog-backdrop")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Close, _, cx| this.close(cx)))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit(cx)))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .test_support()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0.0, 0.0, 0.0, 0.8))
            .child(card);
        if reduced {
            backdrop.into_any_element()
        } else {
            backdrop
                .with_animation(
                    ("dialog-fade", self.serial),
                    fade(BACKDROP_FADE),
                    |backdrop, progress| backdrop.opacity(progress),
                )
                .into_any_element()
        }
    }
}

fn fade(duration: std::time::Duration) -> Animation {
    Animation::new(duration).with_easing(cubic_bezier(0.65, 0.0, 0.35, 1.0))
}

/// Uma linha de texto com o rótulo acessível dela.
fn text_line(id: &'static str, text: String) -> gpui_kit::Div {
    div().w_full().child(
        div()
            .id(id)
            .aria_label(text.clone())
            .test_support()
            .child(text),
    )
}

fn heading_text(text: &'static str, style: typography::TextStyle) -> gpui_kit::Div {
    with_text_style(
        div().child(
            div()
                .id("dialog-heading")
                .aria_label(text)
                .test_support()
                .child(text),
        ),
        style,
    )
}

fn close_button(size: f32, cx: &mut Context<Dialogs>) -> Button {
    Button::new("dialog-close")
        .ghost()
        .tooltip("Close")
        .icon(Icon::new(IconName::Close).with_size(px(18.0)))
        .h(px(size))
        .w(px(size))
        .p_0()
        .rounded_full()
        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
}

/// Um botão de 40 do rodapé; `colors` é (fundo, texto).
fn pill(
    id: &'static str,
    label: &'static str,
    colors: (Hsla, Hsla),
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut Context<Dialogs>,
) -> gpui_kit::Div {
    let button = Button::new(id)
        .custom(pill_style(colors, cx))
        .label(label)
        .h(px(40.0))
        .px(px(24.0))
        .rounded_full()
        .on_click(on_click);
    like::labelled(id, label, button)
}

fn pill_style((background, text): (Hsla, Hsla), cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(background)
        .foreground(text)
        .hover(background.opacity(0.85))
        .active(background.opacity(0.7))
}

fn cancel_pill(tidal: &Palette, cx: &mut Context<Dialogs>) -> gpui_kit::Div {
    pill(
        "dialog-cancel",
        "Cancel",
        (tidal.fill_30, tidal.text_10),
        cx.listener(|this, _, _, cx| this.close(cx)),
        cx,
    )
}

/// O texto da pergunta de duplicata: `names` são as faixas que já estão lá,
/// de `tracks` pedidas.
fn duplicate_message(playlist: &str, names: &[String], tracks: usize) -> String {
    let question = if tracks == 1 {
        "Add it again?"
    } else {
        "Add them anyway?"
    };
    let subject = match names {
        [] => "This track is".to_string(),
        [name] => format!("“{name}” is"),
        [first, second] => format!("“{first}” and “{second}” are"),
        [first, second, rest @ ..] => {
            format!("“{first}”, “{second}”, and {} more are", rest.len())
        }
    };
    format!("{subject} already in “{playlist}”. {question}")
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn duplicate_copy_has_one_two_and_many_variants() {
        assert_eq!(
            duplicate_message("Mix", &names(&["A"]), 1),
            "“A” is already in “Mix”. Add it again?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A"]), 3),
            "“A” is already in “Mix”. Add them anyway?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A", "B"]), 3),
            "“A” and “B” are already in “Mix”. Add them anyway?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A", "B", "C", "D"]), 5),
            "“A”, “B”, and 2 more are already in “Mix”. Add them anyway?"
        );
    }
}
