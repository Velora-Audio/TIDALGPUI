//! A página de mix (T31): fundo `Blurred` + `hero()` como no TidalFast
//! (`radio.rs:mix`) — o título na cor do mix, a descrição = subtítulo ou o
//! "Com…" (no máximo 4 nomes), sem contagem de faixa — com o pill Play, o
//! Recarregar e a tabela de faixas janelada ([`TrackTable`]). O cabeçalho
//! é esforço melhor: se só ele falhar, a página segue com as faixas (o
//! `mix` vem `Option` do armazenamento, que já degrada).
//!
//! **Tocar da página**: o pill Play e o duplo clique numa linha chamam
//! `Player::play_ids` com as faixas carregadas (da linha clicada ao fim
//! do carregado) — uma faixa morta pula com aviso no player (Review
//! Focus 1) e a página segue viva.
//!
//! Estados como na Home (T10): `Loading` → esqueleto; `Failed` → aviso
//! legível + "Try again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::cover_backdrop;
use super::header;
use super::hero::{HERO_COVER, Hero, hero};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::favorites;
use crate::messages;
use crate::pages::store::{Loadable, MixData, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{content_width, icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;

const HEADER_IDS: header::ActionIds = header::ActionIds {
    play: "mix-play",
    shuffle: "mix-shuffle",
    like: "mix-like",
    share: "mix-share",
    more: "mix-more",
    edit: "mix-edit",
    download: "mix-download",
};
const STICKY_IDS: header::ActionIds = header::ActionIds {
    play: "mix-sticky-play",
    shuffle: "mix-sticky-shuffle",
    like: "mix-sticky-like",
    share: "mix-sticky-share",
    more: "mix-sticky-more",
    edit: "mix-sticky-edit",
    download: "mix-sticky-download",
};
/// O Recarregar do cabeçalho e o da barra fixa (fora do `ActionIds`: só
/// o mix recarrega).
const MIX_RELOAD: &str = "mix-reload";
const MIX_STICKY_RELOAD: &str = "mix-sticky-reload";

/// O "Com…" do cabeçalho do mix e da rádio (o `featuring` do TidalFast,
/// `radio.rs:353`): os primeiros artistas distintos, no máximo 4 — o
/// quinto em diante vira "and more". `None` sem artista.
pub(super) fn featuring<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut unique: Vec<&str> = Vec::new();
    for name in names {
        if !name.is_empty() && !unique.contains(&name) {
            unique.push(name);
        }
        if unique.len() == 4 {
            break;
        }
    }
    match unique.as_slice() {
        [] => None,
        [first] => Some(messages::WITH_ONE.fill(&[("first", first)])),
        [first, second] => Some(messages::WITH_TWO.fill(&[("first", first), ("second", second)])),
        [first, second, third] => Some(messages::WITH_THREE.fill(&[
            ("first", first),
            ("second", second),
            ("third", third),
        ])),
        [first, second, third, ..] => Some(messages::WITH_MORE.fill(&[
            ("first", first),
            ("second", second),
            ("third", third),
        ])),
    }
}

/// O herói do mix (o `hero` do TidalFast em `radio.rs:mix`): o título na
/// cor do mix, a descrição = subtítulo ou o "Com…", sem metas nem
/// contagem (o cabeçalho do TIDAL não conta faixa).
fn mix_hero(mix: Option<&model::Mix>, tracks: &model::WindowedList<model::Track>) -> Hero {
    let (title, subtitle, image, color) = match mix {
        Some(mix) => (
            mix.title.clone(),
            mix.subtitle.clone(),
            mix.image_url.clone(),
            mix.title_color.clone(),
        ),
        // O cabeçalho é esforço melhor: sem ele, só o título genérico.
        None => (messages::MIX.text().into(), None, None, None),
    };
    let artists = tracks
        .windows()
        .values()
        .flatten()
        .flat_map(|track| track.artists.iter().map(|artist| artist.name.as_str()));
    Hero {
        cover: image,
        title,
        kind: Some(messages::MIX.text().into()),
        description: subtitle
            .filter(|text| !text.is_empty())
            .or_else(|| featuring(artists)),
        byline: Vec::new(),
        avatar: None,
        meta: Vec::new(),
        badge: None,
        title_color: color,
    }
}

/// O Recarregar do mix: busca o mix de novo no TIDAL (o `refresh`
/// re-emite mesmo com a página pronta — o `ensure_loaded` do "tentar de
/// novo" não chega).
fn reload_button(id: &'static str, pages: &Entity<Pages>, route: Route) -> Button {
    let pages = pages.clone();
    Button::new(id)
        .ghost()
        .label(messages::RELOAD.text())
        .icon(icon("refresh", 14.0))
        .on_click(move |_, _, cx| {
            pages.update(cx, |pages, cx| pages.refresh(&route, None, cx));
        })
}

/// A página de mix, despachada em `Route::Mix`.
pub struct MixView {
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    router: Entity<Router>,
    pages: Entity<Pages>,
    /// A tabela de faixas do mix (janelada; ela guarda o player para o
    /// play da página).
    table: Entity<TrackTable>,
    _table: Subscription,
    _router: Subscription,
    _pages: Subscription,
    _favorites: Option<Subscription>,
}

impl MixView {
    pub fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "mix",
                    layout: TableLayout::Virtual,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        table.update(cx, |table, _| {
            table.enable_sorting();
            table.enable_filter(messages::FILTER_TRACKS);
        });
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        let _router = cx.observe(&router, |_, _, cx| cx.notify());
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        Self {
            router,
            pages,
            table,
            _table,
            _router,
            _pages,
            _favorites: favorites::observe(cx),
            header_end: header::HeaderEnd::default(),
        }
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// Os botões do cabeçalho — e da barra fixa, com outros ids. O
    /// Recarregar busca o mix de novo (`refresh`, mesmo pronto).
    fn actions(
        &self,
        data: &MixData,
        title: &str,
        ids: header::ActionIds,
        reload: &'static str,
        cx: &App,
    ) -> gpui_kit::Div {
        let route = self.router.read(cx).current().clone();
        let actions = h_flex()
            .items_center()
            .gap(px(space::SCALE[3]))
            .child(header::play_button(ids.play, &self.table, cx))
            .child(header::shuffle_button(ids.shuffle, &self.table, cx))
            .child(reload_button(reload, &self.pages, route.clone()));
        let actions = match &route {
            Route::Mix(id) => {
                let item = tidalgpui_model::FavoriteItem::Mix(id.clone());
                actions.child(like::header_heart(ids.like, item, cx))
            }
            _ => actions,
        };
        let subject = match (&data.mix, &route) {
            (Some(mix), _) => Some(Subject::mix(mix)),
            (None, Route::Mix(id)) => Some(Subject::Mix {
                id: id.clone(),
                title: title.to_string(),
                subtitle: None,
            }),
            _ => None,
        };
        let menu = subject
            .map(|subject| ItemMenu::new(subject, self.table.read(cx).player(), &self.router));
        actions
            .children(header::share_button(ids.share, &route))
            .children(
                menu.map(|menu| {
                    header::more_button(ids.more, route.clone(), self.pages.clone(), menu)
                }),
            )
    }

    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// A barra fixa da página (o título e as ações), quando o mix está
    /// pronto.
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        let route = self.router.read(cx).current().clone();
        let Some(Loadable::Ready {
            data: PageData::Mix(data),
            ..
        }) = self.pages.read(cx).page(&route)
        else {
            return None;
        };
        let title = data
            .mix
            .as_ref()
            .map_or_else(|| messages::MIX.text().to_string(), |mix| mix.title.clone());
        // A capa do mix é URL pronta (como no herói, sem uuid).
        let cover = data.mix.as_ref().and_then(|mix| mix.image_url.clone());
        Some(header::Sticky {
            actions: self
                .actions(data, &title, STICKY_IDS, MIX_STICKY_RELOAD, cx)
                .into_any_element(),
            title,
            cover,
            byline: String::new(),
        })
    }

    /// A página pronta: fundo `Blurred` + o herói (título na cor do mix,
    /// sem contagem) + ações com Recarregar + a tabela.
    fn page(
        &mut self,
        data: &MixData,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = data
            .mix
            .as_ref()
            .map_or_else(|| messages::MIX.text().to_string(), |mix| mix.title.clone());
        let image = data.mix.as_ref().and_then(|mix| mix.image_url.clone());
        let width = content_width(window);
        let hero = hero(
            "mix-hero",
            mix_hero(data.mix.as_ref(), &data.tracks),
            &self.router,
            width,
            tidal,
        );
        let actions = self
            .actions(data, &title, HEADER_IDS, MIX_RELOAD, cx)
            .id("mix-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        v_flex()
            .id("mix-page-body")
            .w_full()
            .gap(px(space::SCALE[4]))
            .children(cover_backdrop::cover_backdrop_url(
                image.as_deref(),
                cover_backdrop::BackdropStyle::Blurred,
                None,
                cx,
            ))
            .child(hero)
            .child(header::measured(actions, &self.header_end))
            .child(self.table.clone())
            .into_any_element()
    }
}

impl Render for MixView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                        .id("mix-failed")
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
                            Button::new("mix-retry")
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match data {
                PageData::Mix(page) => self.page(page, &tidal, window, cx),
                // A rota Mix só traz `PageData::Mix`.
                _ => skeleton(&tidal),
            },
        };
        v_flex()
            .id("mix-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// O esqueleto enquanto a página carrega: capa + linhas de texto + as
/// linhas da tabela.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("mix-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[4]))
        .child(
            h_flex().w_full().gap(px(space::SCALE[6])).child(
                skeleton::block(tidal)
                    .w(px(HERO_COVER))
                    .h(px(HERO_COVER))
                    .rounded(px(radius::EXTRA_SMALL)),
            ),
        )
        .children((0..5).map(|_| {
            skeleton::block(tidal)
                .w_full()
                .h(px(48.0))
                .rounded(px(radius::EXTRA_SMALL))
        }))
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("mix-offline")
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
                div().child(messages::MIX_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("mix-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! O aceite da T31: o "Com…" lista no máximo 4 nomes, sem repetidos.

    use super::featuring;

    /// O "Com…" vazio: sem artista, sem texto.
    #[test]
    fn featuring_without_artists_is_none() {
        assert_eq!(featuring(Vec::<&str>::new()), None);
    }

    /// Um nome e dois nomes, na ordem em que tocam.
    #[test]
    fn featuring_lists_names_in_order() {
        assert_eq!(featuring(["Björk"]), Some("With Björk".to_string()));
        assert_eq!(
            featuring(["Björk", "Arca"]),
            Some("With Björk and Arca".to_string())
        );
    }

    /// Repetido não conta de novo; o quinto nome vira "and more".
    #[test]
    fn featuring_caps_at_four_names() {
        assert_eq!(
            featuring(["Björk", "Arca", "Björk"]),
            Some("With Björk and Arca".to_string())
        );
        assert_eq!(
            featuring(["A", "B", "C", "D", "E"]),
            Some("With A, B, C and more".to_string())
        );
    }
}
