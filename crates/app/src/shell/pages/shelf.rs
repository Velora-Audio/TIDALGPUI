//! A página da shelf: o "View all" de uma shelf da Home (e de
//! outras páginas) — o título da rota e as shelves da página de dados
//! (`page_shelves`, T2) como fileiras de cards, o MESMO código das
//! shelves da Home ([`super::cards`]).
//!
//! O Explore e as páginas de módulos que ele abre ([`super::explore`])
//! usam a mesma tela, com as pílulas, as grades de links e as tabelas de
//! cinco faixas.
//!
//! Estados como na Home: `Loading` → esqueleto; `Failed` → aviso +
//! "Try again" (falha de rede → estado vazio offline).

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::cards;
use super::explore;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages, ShelfData};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::offline;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// Fileiras esqueleto enquanto a página carrega.
const SKELETON_ROWS: usize = 3;
/// Os prefixos das tabelas de faixas de uma página de módulos, na ordem
/// delas; um módulo além deles vira fileira de cards.
const TABLES: [&str; 8] = [
    "explore-tracks-0",
    "explore-tracks-1",
    "explore-tracks-2",
    "explore-tracks-3",
    "explore-tracks-4",
    "explore-tracks-5",
    "explore-tracks-6",
    "explore-tracks-7",
];

/// A página da shelf, despachada em `Route::Shelf`.
pub struct ShelfView {
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    /// As tabelas dos módulos de faixas da página de módulos mostrada.
    tables: Vec<Entity<TrackTable>>,
    /// A rota e a geração que as tabelas mostram.
    synced: Option<(Route, u64)>,
    /// A rolagem de cada fileira de pílulas, pelo índice do módulo.
    pills: HashMap<usize, ScrollHandle>,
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
        let _router = cx.observe(&router, |this, _, cx| {
            this.sync(cx);
            cx.notify();
        });
        let _pages = cx.observe(&pages, |this, _, cx| {
            this.sync(cx);
            cx.notify();
        });
        Self {
            router,
            pages,
            player,
            tables: Vec::new(),
            synced: None,
            pills: HashMap::new(),
            _router,
            _pages,
        }
    }

    /// Entrega às tabelas as faixas da página de módulos corrente, uma vez
    /// por geração dela; outra rota zera a rolagem das pílulas.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        if !explore::is_explore(&route) {
            return;
        }
        let (generation, lists) = match self.pages.read(cx).page(&route) {
            Some(Loadable::Ready {
                data: PageData::Shelf(page),
                generation,
            }) => (
                *generation,
                page.shelves
                    .iter()
                    .filter_map(tracks_of)
                    .collect::<Vec<_>>(),
            ),
            _ => return,
        };
        let key = (route, generation);
        if self.synced.as_ref() == Some(&key) {
            return;
        }
        if self.synced.as_ref().map(|(route, _)| route) != Some(&key.0) {
            self.pills.clear();
        }
        for (at, tracks) in lists.into_iter().take(TABLES.len()).enumerate() {
            if self.tables.len() == at {
                let (pages, player, router) =
                    (self.pages.clone(), self.player.clone(), self.router.clone());
                self.tables.push(cx.new(|cx| {
                    TrackTable::new(
                        pages,
                        player,
                        router,
                        TableSource::Owned,
                        TableConfig {
                            prefix: TABLES[at],
                            layout: TableLayout::Compact,
                            covers: true,
                            number_with_cover: false,
                            row_cap: Some(explore::TABLE_ROWS),
                        },
                        cx,
                    )
                }));
            }
            self.tables[at].update(cx, |table, cx| table.set_owned(tracks, cx));
        }
        self.synced = Some(key);
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// Uma página de módulos pronta: o título em 27 e cada módulo na
    /// forma dele.
    fn modules(
        &mut self,
        prefix: &'static str,
        title: &str,
        data: &ShelfData,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = if prefix == "explore" {
            "explore-title"
        } else {
            "shelf-title"
        };
        let mut column = v_flex().id("shelf-page-body").w_full().child(
            with_text_style(div().child(title.to_string()), explore::HEADLINE)
                .id(heading)
                .aria_label(title.to_string())
                .mb(px(explore::HEADING_GAP))
                .text_color(tidal.text_10)
                .test_support(),
        );
        let view = cx.entity_id();
        let mut tables = self.tables.iter();
        // Os links com ícone se afastam das pílulas acima deles.
        let mut after_pills = false;
        for (index, shelf) in data.shelves.iter().enumerate() {
            let module = match shelf.layout {
                model::ShelfLayout::Pills => {
                    after_pills = true;
                    let handle = self.pills.entry(index).or_default();
                    Some(explore::pill_module(
                        index,
                        shelf,
                        handle,
                        view,
                        &self.router,
                        tidal,
                    ))
                }
                model::ShelfLayout::Links => Some(
                    div()
                        .w_full()
                        .when(std::mem::take(&mut after_pills), |links| links.pt(px(14.0)))
                        .child(explore::link_module(index, shelf, &self.router, tidal))
                        .into_any_element(),
                ),
                _ => match tracks_of(shelf).and_then(|_| tables.next()) {
                    Some(table) => Some(
                        v_flex()
                            .w_full()
                            .gap(px(space::SCALE[4]))
                            .pb(px(explore::MODULE_GAP))
                            .child(explore::module_header(
                                format!("explore-tracks-header-{index}"),
                                shelf,
                                &self.router,
                                tidal,
                            ))
                            .child(table.clone())
                            .into_any_element(),
                    ),
                    None => cards::shelf_section(
                        prefix,
                        index,
                        shelf,
                        &self.router,
                        &self.player,
                        tidal,
                    )
                    .map(|row| {
                        div()
                            .w_full()
                            .pb(px(explore::MODULE_GAP))
                            .child(row)
                            .into_any_element()
                    }),
                },
            };
            column = column.children(module);
        }
        if data.shelves.is_empty() {
            column = column.child(nothing_here(tidal));
        }
        column.into_any_element()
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
            column = column.child(nothing_here(tidal));
        }
        column.into_any_element()
    }
}

/// A página que veio sem nada.
fn nothing_here(tidal: &Palette) -> impl IntoElement {
    with_text_style(
        div().child(messages::NOTHING_HERE.text()),
        typography::PARAGRAPH_20,
    )
    .text_color(tidal.text_30)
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
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match (&route, data) {
                (Route::Explore, PageData::Shelf(page)) => {
                    self.modules("explore", messages::NAV_EXPLORE.text(), page, &tidal, cx)
                }
                (Route::Shelf { title, path }, PageData::Shelf(page))
                    if explore::is_module_page(path) =>
                {
                    self.modules("shelf-page", title, page, &tidal, cx)
                }
                (Route::Shelf { title, .. }, PageData::Shelf(page)) => {
                    self.page(title, page, &tidal)
                }
                // A rota só traz `PageData::Shelf`.
                _ => skeleton(&tidal),
            },
        };
        let id = if route == Route::Explore {
            "explore-page"
        } else {
            "shelf-page"
        };
        v_flex()
            .id(id)
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// As faixas de um módulo que só lista faixas.
fn tracks_of(shelf: &model::Shelf) -> Option<Vec<model::Track>> {
    if shelf.items.is_empty() {
        return None;
    }
    shelf
        .items
        .iter()
        .map(|card| match &card.item {
            model::ShelfItem::Track(track) => Some(track.clone()),
            _ => None,
        })
        .collect()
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
        .child(offline::page_go_online("shelf-offline-go-online"))
        .into_any_element()
}
