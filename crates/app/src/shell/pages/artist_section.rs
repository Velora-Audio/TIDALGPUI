//! A grade cheia de uma seção do artista: o "Ver tudo" de um
//! carrossel da página abre a sua variante aqui — a mesma fileira de
//! cards, agora numa grade virtualizada que quebra linha e monta só o que
//! está à vista ([`super::grid::page_grid`], como a Coleção). O fim da
//! grade pede a janela seguinte ([`Pages::request_window`], como as
//! tabelas); as seções de uma vez (módulos e similares) já vêm inteiras.
//!
//! Cada variante renderiza os seus itens: lançamentos (álbuns, singles,
//! coletâneas, ao vivo, aparece-em), playlists, vídeos e similares. Seção
//! sem item mostra o vazio curto, sem spinner.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, px, size,
};
use tidalgpui_model as model;

use super::cards;
use super::grid::page_grid;
use crate::messages;
use crate::pages::store::{ArtistSectionData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{ArtistSection, Route, Router};
use crate::shell::offline;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como as demais páginas, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// A foto do herói compacto (como a das top tracks).
const HERO_PHOTO: f32 = 160.0;
/// A altura do card na grade: capa 204 + título + subtítulo (o `card_element`
/// trunca em uma linha cada, então a altura é estável).
const SECTION_CARD_HEIGHT: f32 = 260.0;
/// A janela pedida ao fim da grade (como as listas, T8).
const SECTION_WINDOW: u32 = 100;

/// O título da seção, no idioma em uso.
fn section_title(section: ArtistSection) -> &'static str {
    match section {
        ArtistSection::Albums => messages::ALBUMS_TITLE.text(),
        ArtistSection::SinglesEps => messages::SINGLES_AND_EPS.text(),
        ArtistSection::Compilations => messages::COMPILATIONS.text(),
        ArtistSection::LiveAlbums => messages::LIVE_ALBUMS.text(),
        ArtistSection::AppearsOn => messages::APPEARS_ON.text(),
        ArtistSection::Playlists => messages::PLAYLISTS_TITLE.text(),
        ArtistSection::Videos => messages::VIDEOS_TITLE.text(),
        ArtistSection::Related => messages::FANS_ALSO_LIKE.text(),
    }
}

/// A página de uma seção do artista, despachada em
/// `Route::ArtistSection`.
pub struct ArtistSectionView {
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    _router: Subscription,
    _pages: Subscription,
}

impl ArtistSectionView {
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

    /// A seção pronta: herói compacto (foto, artista, seção, contagem) e
    /// a grade virtualizada dos itens.
    fn section_page(
        &mut self,
        id: model::ArtistId,
        section: ArtistSection,
        data: &ArtistSectionData,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let photo = data
            .artist
            .picture
            .as_ref()
            .map(|image| image.url(320, 320));
        let count = match section {
            ArtistSection::Albums
            | ArtistSection::SinglesEps
            | ArtistSection::Compilations
            | ArtistSection::LiveAlbums
            | ArtistSection::AppearsOn => u64::from(data.albums.total()),
            ArtistSection::Videos => u64::from(data.videos.total()),
            ArtistSection::Playlists => data.playlists.len() as u64,
            ArtistSection::Related => data.artists.len() as u64,
        };
        let hero = h_flex()
            .id("artist-section-hero")
            .test_support()
            .w_full()
            .items_end()
            .gap(px(space::SCALE[4]))
            .child(cards::cover_image(&photo, HERO_PHOTO, true, tidal))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(data.artist.name.clone()),
                            typography::HEADING_20,
                        )
                        .text_color(tidal.text_30),
                    )
                    .child(
                        with_text_style(
                            div().child(section_title(section)),
                            typography::PAGE_TITLE,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(
                            div().child(messages::ITEMS.fill(count, &[])),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    ),
            );
        let mut column = v_flex()
            .id("artist-section-body")
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(hero);
        if let Some(grid) = self.section_grid(id, section, data, tidal, cx) {
            column = column.child(grid);
        } else {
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

    /// A grade virtualizada da seção: o fim dela pede a janela
    /// seguinte; `None` quando a seção não tem item.
    fn section_grid(
        &mut self,
        id: model::ArtistId,
        section: ArtistSection,
        data: &ArtistSectionData,
        tidal: &Palette,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let route = Route::ArtistSection(id, section);
        let cards: Vec<cards::CardView> = match section {
            ArtistSection::Albums
            | ArtistSection::SinglesEps
            | ArtistSection::Compilations
            | ArtistSection::LiveAlbums
            | ArtistSection::AppearsOn => data
                .known_albums()
                .into_iter()
                .map(cards::album_card)
                .collect(),
            ArtistSection::Videos => data
                .known_videos()
                .into_iter()
                .map(cards::video_card)
                .collect(),
            ArtistSection::Playlists => data.playlists.iter().map(cards::playlist_card).collect(),
            ArtistSection::Related => data.artists.iter().map(cards::artist_card).collect(),
        };
        let total = match section {
            ArtistSection::Albums
            | ArtistSection::SinglesEps
            | ArtistSection::Compilations
            | ArtistSection::LiveAlbums
            | ArtistSection::AppearsOn => data.albums.total() as usize,
            ArtistSection::Videos => data.videos.total() as usize,
            ArtistSection::Playlists => data.playlists.len(),
            ArtistSection::Related => data.artists.len(),
        };
        if total == 0 {
            return None;
        }
        // Só as listas janeladas pedem janela (lançamentos e vídeos); as
        // de uma vez já vêm inteiras e nunca pedem nada.
        let windowed = !matches!(section, ArtistSection::Playlists | ArtistSection::Related);
        // Até onde o conhecido vai sem buraco, a contar do zero: pintar o
        // último conhecido com total além pede a janela seguinte — é o fim
        // da grade pedindo a próxima página.
        let mut known = if windowed { 0 } else { total };
        while known < cards.len()
            && match section {
                ArtistSection::Videos => data.videos.item_at(known).is_some(),
                _ => data.albums.item_at(known).is_some(),
            }
        {
            known += 1;
        }
        let grid_id = format!("artist-section-grid-{}", section.key());
        let prefix = grid_id.clone();
        let (router, player, pages, palette) = (
            self.router.clone(),
            self.player.clone(),
            self.pages.clone(),
            tidal.clone(),
        );
        let grid = page_grid(
            grid_id,
            total,
            size(px(cards::CARD_WIDTH), px(SECTION_CARD_HEIGHT)),
            px(cards::CARD_GAP),
            move |index, cell, _, cx: &mut App| {
                if index + 1 >= known && known < total {
                    let route = route.clone();
                    let pages = pages.clone();
                    cx.update_entity(&pages, |pages, cx| {
                        pages.request_window(&route, known as u32, SECTION_WINDOW, cx);
                    });
                }
                let width = f32::from(cell);
                match cards.get(index) {
                    Some(card) => cards::card_element(
                        &format!("{prefix}-card-{index}"),
                        card,
                        &router,
                        &player,
                        &palette,
                        width,
                    ),
                    None => div()
                        .w(px(width))
                        .h(px(SECTION_CARD_HEIGHT + (width - cards::CARD_WIDTH)))
                        .rounded(px(radius::EXTRA_SMALL))
                        .bg(palette.image_placeholder)
                        .into_any_element(),
                }
            },
        );
        Some(
            div()
                .id(format!("artist-section-{}", section.key()))
                .test_support()
                .w_full()
                .child(grid)
                .into_any_element(),
        )
    }
}

impl Render for ArtistSectionView {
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
                        .id("artist-section-failed")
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
                            Button::new("artist-section-retry")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match (&route, data) {
                (Route::ArtistSection(id, section), PageData::ArtistSection(page)) => {
                    self.section_page(*id, *section, page, &tidal, cx)
                }
                // A rota só traz a sua `PageData`.
                _ => skeleton(&tidal),
            },
        };
        v_flex()
            .id("artist-section-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// O esqueleto enquanto a seção carrega: o herói + a grade.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("artist-section-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[4]))
        .children((0..8).map(|_| {
            div()
                .w(px(cards::CARD_WIDTH))
                .h(px(SECTION_CARD_HEIGHT))
                .rounded(px(radius::EXTRA_SMALL))
                .bg(tidal.image_placeholder)
        }))
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem
/// spinner — como nas demais páginas.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("artist-section-offline")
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
                div().child(messages::ARTIST_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("artist-section-offline-go-online"))
        .into_any_element()
}
