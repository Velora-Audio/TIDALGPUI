//! Sidebar do app desktop do TIDAL (placeholders estáticos, spec §3 + §15).

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce, Styled, Window,
    div, px,
};

use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{layout, radius, space, typography};

use super::{icon, with_text_style};

/// Rótulo de item de navegação: 14/22 w600 (spec §3).
const NAV_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Rótulo da linha "All playlists": 14/22 w500 (spec §3).
const SECTION_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Altura do item de navegação (spec §3).
const NAV_ITEM_HEIGHT: f32 = 40.0;

/// A sidebar da janela: marca, botão recolher, navegação e "All playlists".
#[derive(IntoElement)]
pub struct Sidebar;

impl RenderOnce for Sidebar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        v_flex()
            .w(px(layout::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(tidal.window_bg)
            .border_r_1()
            .border_color(tidal.divider_20)
            // Topo: marca à esquerda centrada na linha de 56 e, à direita, o
            // botão recolher. No macOS os semáforos ficam sobre a sidebar e a
            // marca começa em x=80 para não ficar sob eles. A linha inteira
            // arrasta a janela em todas as plataformas.
            .child(
                h_flex()
                    .id("sidebar-header")
                    .h(px(layout::HEADER_HEIGHT))
                    .items_center()
                    .justify_between()
                    .px(px(space::SCALE[4]))
                    .when(cfg!(target_os = "macos"), |row| row.pl(px(80.0)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        // Um controle que prevent_default (o botão recolher)
                        // continua tratando o próprio clique.
                        if !window.default_prevented() {
                            window.start_window_move();
                        }
                    })
                    .child(with_text_style(
                        div().child("TIDAL"),
                        typography::SMALL_HEADER_TITLE,
                    ))
                    .child(
                        Button::new("collapse-sidebar")
                            .ghost()
                            .tooltip("Collapse sidebar")
                            .icon(icon("arrow-left-to-line", 16.0).text_color(tidal.text_30))
                            .h(px(32.0))
                            .w(px(32.0))
                            .p_0()
                            .rounded_full(),
                    ),
            )
            // Grupo de navegação: x16, largura 208, itens de 40 (passo 40).
            .child(
                v_flex()
                    .px(px(space::SCALE[4]))
                    .child(NavItem::new("nav-music", icon("music", 24.0), "Music").selected(true))
                    .child(NavItem::new(
                        "nav-explore",
                        icon("compass", 24.0),
                        "Explore",
                    ))
                    .child(NavItem::new("nav-feed", icon("bell", 24.0), "Feed"))
                    .child(NavItem::new(
                        "nav-upload",
                        icon("arrow-up-from-line", 24.0),
                        "Upload",
                    ))
                    .child(
                        NavItem::new("nav-collection", icon("library", 24.0), "Collection")
                            .trailing(icon("arrow-right", 16.0).text_color(tidal.text_30)),
                    ),
            )
            // 24 de espaço e a linha "All playlists".
            .child(
                h_flex()
                    .mt(px(space::SCALE[6]))
                    .h(px(32.0))
                    .px(px(space::SCALE[4]))
                    .items_center()
                    .justify_between()
                    .child(
                        with_text_style(div().child("All playlists"), SECTION_LABEL)
                            .text_color(tidal.text_30),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(space::SCALE[2]))
                            .child(icon("circle-plus", 16.0).text_color(tidal.text_30))
                            .child(icon("arrow-up-down", 16.0).text_color(tidal.text_30)),
                    ),
            )
    }
}

/// Item de navegação da sidebar: ícone 24 + rótulo 14/22 w600, 40px de
/// altura, gap 8, padding 8, raio 12; selecionado em `FILL_30`, hover em
/// `SURFACE_10` (spec §3).
#[derive(IntoElement)]
struct NavItem {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    trailing: Option<Icon>,
    selected: bool,
}

impl NavItem {
    fn new(id: &'static str, icon: Icon, label: &'static str) -> Self {
        Self {
            id,
            icon,
            label,
            trailing: None,
            selected: false,
        }
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn trailing(mut self, trailing: Icon) -> Self {
        self.trailing = Some(trailing);
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let selected = self.selected;

        h_flex()
            .id(self.id)
            .w_full()
            .h(px(NAV_ITEM_HEIGHT))
            .items_center()
            .gap(px(space::SCALE[2]))
            .px(px(space::SCALE[2]))
            .rounded(px(radius::REGULAR))
            .bg(if selected {
                tidal.fill_30
            } else {
                tidal.window_bg
            })
            .text_color(if selected {
                tidal.text_10
            } else {
                tidal.text_20
            })
            .when(!selected, |this| {
                this.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
            })
            .child(self.icon)
            .child(with_text_style(div().child(self.label), NAV_LABEL))
            .when_some(self.trailing, |this, trailing| {
                this.child(div().flex_1()).child(trailing)
            })
    }
}
