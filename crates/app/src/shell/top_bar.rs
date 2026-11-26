//! Top bar do app desktop do TIDAL (spec §4 + referência): pílula
//! voltar/avançar à esquerda e, à direita, campo de busca e avatar. Ela é o
//! conteúdo da barra de título desenhada pelo app; os controles de janela
//! vêm depois do avatar, no fim da linha.
//!
//! No `SignedIn` o avatar mostra a foto do usuário (`Image::url(100, 100)`)
//! ou a inicial do nome sobre `IMAGE_PLACEHOLDER`, com o nome no tooltip, e
//! abre um menu com "Log out" (`Session::sign_out`).

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ObjectFit, ParentElement, RenderOnce, Styled,
    StyledImage, Window, div, img, px,
};
use tidalgpui_model as model;

use crate::session::{AuthState, Session};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, space, typography};

use super::with_text_style;

/// A top bar, conteúdo da barra de título da coluna principal.
#[derive(IntoElement)]
pub struct TopBar {
    session: Entity<Session>,
}

impl TopBar {
    pub fn new(session: Entity<Session>) -> Self {
        Self { session }
    }
}

impl RenderOnce for TopBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        h_flex()
            .h(px(layout::HEADER_HEIGHT))
            .w_full()
            .items_center()
            .pr(px(space::SCALE[3]))
            .child(nav_pill(&tidal))
            .child(div().flex_1().min_w_0())
            .child(search_field(&tidal))
            // Depois do avatar, os controles de janela (desenhados pela
            // `TitleBar` no fim da linha).
            .child(div().w(px(space::SCALE[3])).flex_shrink_0())
            .child(account(&self.session, cx))
    }
}

/// Pílula voltar/avançar: 70x36, raio `FULL`, fundo `HEADER_CHIP`, padding 2,
/// gap 2, dois botões 32x32 circulares desabilitados com ícone `TEXT_30`
/// (spec §4/§13).
fn nav_pill(tidal: &Palette) -> impl IntoElement {
    h_flex()
        .h(px(36.0))
        .p(px(space::SCALE[1]))
        .gap(px(space::SCALE[1]))
        .rounded_full()
        .bg(tidal.header_chip)
        .child(nav_button("nav-back", IconName::ChevronLeft, "Back", tidal))
        .child(nav_button(
            "nav-forward",
            IconName::ChevronRight,
            "Forward",
            tidal,
        ))
}

/// Botão circular desabilitado do pill de navegação; ícone em `TEXT_30`.
fn nav_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    tidal: &Palette,
) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .disabled(true)
        .tooltip(tooltip)
        .icon(Icon::new(icon).text_color(tidal.text_30))
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Campo de busca placeholder: 280x36, raio `FULL`, fundo `HEADER_CHIP`,
/// lupa à esquerda e placeholder "Search" 14/22 w400 `TEXT_20` (spec §4).
fn search_field(tidal: &Palette) -> impl IntoElement {
    h_flex()
        .h(px(36.0))
        .w(px(280.0))
        .items_center()
        .pl(px(space::SCALE[4]))
        .gap(px(space::SCALE[3]))
        .rounded_full()
        .bg(tidal.header_chip)
        .text_color(tidal.text_20)
        .child(Icon::new(IconName::Search).with_size(px(16.0)))
        .child(with_text_style(
            div().child("Search"),
            typography::PARAGRAPH_20,
        ))
}

/// Avatar da conta: no `SignedIn`, foto do usuário (ou a inicial do nome)
/// com o nome no tooltip, abrindo o menu com "Log out"; fora dele, o
/// placeholder circular.
fn account(session: &Entity<Session>, cx: &mut App) -> AnyElement {
    let tidal = cx.tidal().clone();
    match session.read(cx).state() {
        AuthState::SignedIn { user } => {
            let name = user.name.clone();
            let session = session.clone();
            Popover::new("account-menu")
                .trigger(
                    Button::new("account-avatar")
                        .ghost()
                        .tooltip(name)
                        .h(px(32.0))
                        .w(px(32.0))
                        .p_0()
                        .rounded_full()
                        .child(avatar_visual(user, &tidal)),
                )
                .content(move |_, _, _| {
                    v_flex().w(px(180.0)).child(
                        Button::new("log-out")
                            .ghost()
                            .label("Log out")
                            .w_full()
                            .on_click({
                                let session = session.clone();
                                move |_, _, cx| {
                                    session.update(cx, |session, cx| session.sign_out(cx))
                                }
                            }),
                    )
                })
                .into_any_element()
        }
        _ => avatar_placeholder(&tidal).into_any_element(),
    }
}

/// Avatar circular 32x32 com a foto do usuário (`Image::url(100, 100)` via
/// `img()`), ou a inicial do nome sobre `IMAGE_PLACEHOLDER` quando não há
/// foto.
fn avatar_visual(user: &model::User, tidal: &Palette) -> impl IntoElement {
    match &user.picture {
        Some(picture) => img(picture.url(100, 100))
            .w(px(32.0))
            .h(px(32.0))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .w(px(32.0))
            .h(px(32.0))
            .flex_shrink_0()
            .rounded_full()
            .bg(tidal.image_placeholder)
            .flex()
            .items_center()
            .justify_center()
            .child(
                with_text_style(div().child(initial(&user.name)), typography::BODY)
                    .text_color(tidal.text_10),
            )
            .into_any_element(),
    }
}

/// A inicial do nome do usuário (maiúscula), ou vazio se o nome é vazio.
fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

/// Avatar circular placeholder: 32x32, fundo `IMAGE_PLACEHOLDER`.
fn avatar_placeholder(tidal: &Palette) -> impl IntoElement {
    div()
        .w(px(32.0))
        .h(px(32.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(tidal.image_placeholder)
}
