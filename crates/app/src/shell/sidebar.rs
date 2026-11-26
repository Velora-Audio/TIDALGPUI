//! Sidebar de navegação do TIDAL (placeholders estáticos, spec §3).

use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px,
};

use crate::theme::hsla;
use crate::theme::tokens::{color, layout, radius, space, typography};

use super::{icon, with_text_style};

/// Rótulo de item de navegação: 14/22 w600 (spec §3).
const NAV_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Altura do item de navegação (spec §3).
const NAV_ITEM_HEIGHT: f32 = 40.0;

/// A sidebar da janela: logo-texto e os itens de navegação.
#[derive(IntoElement)]
pub struct Sidebar;

impl RenderOnce for Sidebar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        v_flex()
            .w(px(layout::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(hsla(color::WINDOW_BG))
            .px(px(space::SCALE[4]))
            .pt(px(space::SCALE[3]))
            .pb(px(space::SCALE[3]))
            .child(with_text_style(
                div()
                    .h(px(space::SCALE[6]))
                    .flex()
                    .items_center()
                    .child("TIDAL"),
                typography::HEADING_20,
            ))
            .child(
                v_flex()
                    .mt(px(space::SCALE[4]))
                    .child(
                        NavItem::new("nav-home", icon("icons/house.svg", 24.0), "Home")
                            .selected(true),
                    )
                    .child(NavItem::new(
                        "nav-explore",
                        icon("icons/compass.svg", 24.0),
                        "Explore",
                    ))
                    .child(NavItem::new(
                        "nav-feed",
                        icon("icons/bell.svg", 24.0),
                        "Feed",
                    ))
                    .child(
                        with_text_style(
                            div()
                                .mt(px(space::SCALE[2]))
                                .mb(px(space::SCALE[1]))
                                .child("My Collection".to_uppercase()),
                            typography::HEADING_5,
                        )
                        .text_color(hsla(color::TEXT_30)),
                    )
                    .child(NavItem::new(
                        "nav-playlists",
                        icon("icons/list-music.svg", 24.0),
                        "Playlists",
                    ))
                    .child(NavItem::new(
                        "nav-albums",
                        icon("icons/disc-3.svg", 24.0),
                        "Albums",
                    ))
                    .child(NavItem::new(
                        "nav-tracks",
                        icon("icons/music.svg", 24.0),
                        "Tracks",
                    ))
                    .child(NavItem::new(
                        "nav-videos",
                        icon("icons/videos.svg", 24.0),
                        "Videos",
                    ))
                    .child(NavItem::new(
                        "nav-artists",
                        Icon::new(IconName::User).with_size(px(24.0)),
                        "Artists",
                    ))
                    .child(NavItem::new(
                        "nav-mixes-radio",
                        icon("icons/radio.svg", 24.0),
                        "Mixes & Radio",
                    )),
            )
    }
}

/// Item de navegação da sidebar: ícone 24x24 + rótulo, 40px de altura,
/// raio 12, hover em `SURFACE_10` e selecionado em `FILL_30` (spec §3).
#[derive(IntoElement)]
struct NavItem {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    selected: bool,
}

impl NavItem {
    fn new(id: &'static str, icon: Icon, label: &'static str) -> Self {
        Self {
            id,
            icon,
            label,
            selected: false,
        }
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let selected = self.selected;

        h_flex()
            .id(self.id)
            .w_full()
            .h(px(NAV_ITEM_HEIGHT))
            .items_center()
            .gap(px(space::SCALE[2]))
            .px(px(space::SCALE[2]))
            .rounded(px(radius::NAV_ITEM))
            .bg(hsla(if selected {
                color::FILL_30
            } else {
                color::WINDOW_BG
            }))
            .text_color(hsla(if selected {
                color::TEXT_10
            } else {
                color::TEXT_20
            }))
            .when(!selected, |this| {
                this.hover(|style| {
                    style
                        .bg(hsla(color::SURFACE_10))
                        .text_color(hsla(color::TEXT_10))
                })
            })
            .child(self.icon)
            .child(with_text_style(div().child(self.label), NAV_LABEL))
    }
}
