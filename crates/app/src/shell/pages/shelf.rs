//! A página da shelf (T12): o "View all" de uma shelf da Home (e de
//! outras páginas) — o título da rota e as shelves da página de dados
//! (`page_shelves`, T2) como fileiras de cards, o MESMO código das
//! shelves da Home ([`super::cards`]).
//!
//! Estados como na Home: `Loading` → esqueleto; `Failed` → aviso +
//! "Try again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};

use super::cards;
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages, ShelfData};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// Fileiras esqueleto enquanto a página carrega.
const SKELETON_ROWS: usize = 3;

/// A página da shelf, despachada em `Route::Shelf`.
pub struct ShelfView {
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    _router: Subscription,
    _pages: Subscription,
}

impl ShelfView {
    pub fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _router = cx.observe(&router, |_, _, cx| cx.notify());
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        Self {
            router,
            pages,
            player,
            _router,
            _pages,
        }
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// A página pronta: o título da rota e as shelves como fileiras de
    /// cards (o mesmo código das shelves da Home).
    fn page(&mut self, title: &str, data: &ShelfData, tidal: &Palette) -> AnyElement {
        let mut column = v_flex()
            .id("shelf-page-body")
            .w_full()
            .gap(px(space::SCALE[8]))
            .child(
                with_text_style(div().child(title.to_string()), typography::PAGE_TITLE)
                    .text_color(tidal.text_10),
            );
        for (index, shelf) in data.shelves.iter().enumerate() {
            if let Some(row) = cards::shelf_section(
                "shelf-page",
                index,
                shelf,
                &self.router,
                &self.player,
                tidal,
            ) {
                column = column.child(row);
            }
        }
        if data.shelves.is_empty() {
            column = column.child(
                with_text_style(
                    div().child(messages::NOTHING_HERE.text()),
                    typography::PARAGRAPH_20,
                )
                .text_color(tidal.text_30),
            );
        }
        column.into_any_element()
    }
}

impl Render for ShelfView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        let state = self.pages.read(cx).page(&route).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank(&tidal)
                } else {
                    v_flex()
                        .id("shelf-failed")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("shelf-retry")
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match (&route, data) {
                (Route::Shelf { title, .. }, PageData::Shelf(page)) => {
                    self.page(title, page, &tidal)
                }
                // A rota só traz `PageData::Shelf`.
                _ => skeleton(&tidal),
            },
        };
        v_flex()
            .id("shelf-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// As fileiras esqueleto enquanto a página carrega.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("shelf-skeleton")
        .w_full()
        .gap(px(space::SCALE[8]))
        .children(
            (0..SKELETON_ROWS)
                .map(|index| cards::skeleton_row("shelf-page", &index.to_string(), tidal)),
        )
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("shelf-offline")
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon("wifi-off", 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(
                div().child(messages::OFFLINE_TITLE.text()),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div().child(messages::PAGE_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .into_any_element()
}
