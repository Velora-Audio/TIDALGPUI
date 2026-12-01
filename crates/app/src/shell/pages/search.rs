//! A página de busca: os resultados da busca v2 trazidos pelo
//! armazenamento de páginas — o pill de filtro (All/Tracks/Albums/
//! Artists/Playlists/Videos) MOSTRA/ESCONDE seções **client-side**, sem
//! novo pedido; o top hit fica no topo como card hero (clique → a rota
//! dele); a linha "Did you mean" acima dos resultados abre a rota da
//! consulta corrigida (a busca nova é um `open`, com a consulta nova).
//!
//! Trocar de consulta é trocar de rota: cada `Route::Search { query }`
//! é uma página própria no armazenamento (uma busca pronta despeja as
//! de consultas velhas); abrir a MESMA consulta de novo reusa a página
//! viva (voltar/avançar), como nas outras rotas — e a consulta em
//! branco nem sai daqui (a busca v2 devolve resultados vazios sem
//! requisição).
//!
//! Estados como na Home: `Loading` → esqueleto; `Failed` → aviso + "Try
//! again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::cards::{self, CardView};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages, SearchData};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// A capa do top hit (tamanho válido do TIDAL, recon §6).
const TOP_HIT_COVER: f32 = 160.0;

/// Rótulo de pílula de filtro: 14/22 w500.
const PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O filtro ativo da busca: mostra/esconde seções client-side (o
/// pedido é um só — a resposta inteira já veio).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchFilter {
    All,
    Tracks,
    Albums,
    Artists,
    Playlists,
    Videos,
    Uploads,
}

impl SearchFilter {
    /// O id do pill (e da seção) no teste.
    fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Tracks => "tracks",
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
            Self::Videos => "videos",
            Self::Uploads => "uploads",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => messages::ALL_TAB.text(),
            Self::Tracks => messages::TRACKS_TITLE.text(),
            Self::Albums => messages::ALBUMS_TITLE.text(),
            Self::Artists => messages::ARTISTS_TITLE.text(),
            Self::Playlists => messages::PLAYLISTS_TITLE.text(),
            Self::Videos => messages::VIDEOS_TITLE.text(),
            Self::Uploads => messages::UPLOADS_TITLE.text(),
        }
    }
}

/// A página de busca, despachada em `Route::Search`.
pub struct SearchView {
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    filter: SearchFilter,
    /// A tabela de faixas dos resultados (lista própria da resposta).
    tracks: Entity<TrackTable>,
    /// O (consulta, geração) da resposta já entregue à tabela — o
    /// guarda do loop de sincronização.
    synced: Option<(String, u64)>,
    _router: Subscription,
    _pages: Subscription,
    _tracks: Subscription,
}

impl SearchView {
    pub fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tracks = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "search-tracks",
                    layout: TableLayout::Compact,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let _router = cx.observe(&router, |this, _, cx| this.sync(cx));
        let _pages = cx.observe(&pages, |this, _, cx| this.sync(cx));
        let _tracks = cx.observe(&tracks, |_, _, cx| cx.notify());
        let mut this = Self {
            router,
            pages,
            player,
            filter: SearchFilter::All,
            tracks,
            synced: None,
            _router,
            _pages,
            _tracks,
        };
        this.sync(cx);
        this
    }

    /// A resposta viva entra na tabela das faixas: só a (consulta,
    /// geração) nova — a mesma resposta não re-entrega (o observador
    /// da tabela voltaria aqui em loop).
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Route::Search { query } = self.router.read(cx).current().clone() else {
            cx.notify();
            return;
        };
        let synced = match self.pages.read(cx).page(&Route::Search {
            query: query.clone(),
        }) {
            Some(Loadable::Ready {
                data: PageData::Search(page),
                generation,
            }) => Some((
                query.clone(),
                *generation,
                page.results.tracks.items.clone(),
            )),
            _ => None,
        };
        if let Some((query, generation, tracks)) = synced {
            if self
                .synced
                .as_ref()
                .is_some_and(|(q, g)| *q == query && *g == generation)
            {
                return;
            }
            self.synced = Some((query, generation));
            self.tracks
                .update(cx, |table, cx| table.set_owned(tracks, cx));
        }
        cx.notify();
    }

    /// O pill do filtro clicado: mostra/esconde seções client-side, sem
    /// novo pedido.
    fn select_filter(&mut self, filter: SearchFilter, _cx: &mut Context<Self>) {
        self.filter = filter;
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// A página pronta: pills, "Did you mean", o top hit e as seções
    /// visíveis pelo filtro.
    fn page(
        &mut self,
        query: &str,
        data: &SearchData,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let results = &data.results;
        let mut pills = h_flex()
            .id("search-pills")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]));
        for filter in [
            SearchFilter::All,
            SearchFilter::Tracks,
            SearchFilter::Albums,
            SearchFilter::Artists,
            SearchFilter::Playlists,
            SearchFilter::Videos,
            SearchFilter::Uploads,
        ] {
            pills = pills.child(filter_pill(filter, self.filter == filter, tidal, cx));
        }
        let mut column = v_flex()
            .id("search-results")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[6]))
            .child(pills);
        // "Did you mean": a correção sugerida acima dos resultados — o
        // clique abre a rota da consulta corrigida (uma busca nova).
        if let Some(suggestion) = results.did_you_mean.as_ref().filter(|s| *s != query) {
            let router = self.router.clone();
            let corrected = suggestion.clone();
            column = column.child(
                h_flex()
                    .id("search-did-you-mean-row")
                    .w_full()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(messages::DID_YOU_MEAN.text()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    )
                    .child(
                        Button::new("search-did-you-mean")
                            .rounded(px(radius::PILL))
                            .ghost()
                            .label(corrected.clone())
                            .on_click(move |_, _, cx| {
                                router.update(cx, |router, cx| {
                                    router.open(
                                        Route::Search {
                                            query: corrected.clone(),
                                        },
                                        cx,
                                    )
                                })
                            }),
                    ),
            );
        }
        // O top hit: o primeiro do ranque, como card hero — o clique
        // abre a rota dele (vídeo não tem: tocar vídeo é F8).
        if let Some(el) = results
            .top_hits
            .as_ref()
            .and_then(|hit| self.top_hit(hit, tidal))
        {
            column = column.child(el);
        }
        // As seções, pelo filtro: `All` mostra as que têm resultados;
        // um filtro específico mostra a dele (vazia → o estado vazio).
        let filter = self.filter;
        let sections: Vec<(SearchFilter, Option<AnyElement>)> = vec![
            (SearchFilter::Tracks, self.tracks_section(results, tidal)),
            (
                SearchFilter::Albums,
                self.cards_section(
                    "search-section-albums",
                    messages::ALBUMS_TITLE.text(),
                    results.albums.items.iter().map(cards::album_card).collect(),
                    tidal,
                ),
            ),
            (
                SearchFilter::Artists,
                self.cards_section(
                    "search-section-artists",
                    messages::ARTISTS_TITLE.text(),
                    results
                        .artists
                        .items
                        .iter()
                        .map(cards::artist_card)
                        .collect(),
                    tidal,
                ),
            ),
            (
                SearchFilter::Playlists,
                self.cards_section(
                    "search-section-playlists",
                    messages::PLAYLISTS_TITLE.text(),
                    results
                        .playlists
                        .items
                        .iter()
                        .map(cards::playlist_card)
                        .collect(),
                    tidal,
                ),
            ),
            (
                SearchFilter::Videos,
                self.cards_section(
                    "search-section-videos",
                    messages::VIDEOS_TITLE.text(),
                    results.videos.items.iter().map(cards::video_card).collect(),
                    tidal,
                ),
            ),
            (SearchFilter::Uploads, uploads_section(results, tidal)),
        ];
        let mut any_visible = false;
        for (kind, section) in sections {
            let visible = filter == SearchFilter::All || filter == kind;
            if !visible {
                continue;
            }
            if let Some(section) = section {
                any_visible = true;
                column = column.child(section);
            }
        }
        if !any_visible {
            column = column.child(
                v_flex()
                    .id("search-empty")
                    .test_support()
                    .w_full()
                    .items_center()
                    .py(px(space::SCALE[10]))
                    .child(
                        with_text_style(
                            div().child(messages::NO_RESULTS.fill(&[("query", &query)])),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    ),
            );
        }
        column.into_any_element()
    }

    /// O card hero do top hit: capa, tipo, título e subtítulo; o clique
    /// abre a rota (faixa → o álbum dela; vídeo → sem rota, F8).
    fn top_hit(&mut self, hit: &model::SearchTopHit, tidal: &Palette) -> Option<AnyElement> {
        let (kind, cover, title, subtitle, route) = match hit {
            model::SearchTopHit::Track(track) => (
                messages::TRACK.text(),
                track
                    .album
                    .as_ref()
                    .and_then(|album| album.cover.as_ref())
                    .map(cards::cover_url),
                track.title.clone(),
                track
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                track.album.as_ref().map(|album| Route::Album(album.id)),
            ),
            model::SearchTopHit::Album(album) => (
                messages::ALBUM.text(),
                album.cover.as_ref().map(cards::cover_url),
                album.title.clone(),
                album
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                Some(Route::Album(album.id)),
            ),
            model::SearchTopHit::Artist(artist) => (
                messages::ARTIST.text(),
                artist.picture.as_ref().map(cards::cover_url),
                artist.name.clone(),
                messages::ARTIST.text().into(),
                Some(Route::Artist(artist.id)),
            ),
            model::SearchTopHit::Playlist(playlist) => (
                messages::PLAYLIST.text(),
                playlist
                    .square_image
                    .as_ref()
                    .or(playlist.image.as_ref())
                    .map(cards::cover_url),
                playlist.title.clone(),
                playlist.creator_name.clone().unwrap_or_default(),
                Some(Route::Playlist(playlist.id.clone())),
            ),
            // O vídeo abre a tela de vídeo: rota com o id.
            model::SearchTopHit::Video(video) => (
                messages::VIDEO.text(),
                video.cover.as_ref().map(cards::cover_url),
                video.title.clone(),
                video
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                Some(Route::Video(video.id)),
            ),
        };
        let mut el = h_flex()
            .id("search-top-hit")
            .test_support()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[4]))
            .p(px(space::SCALE[3]))
            .rounded(px(radius::REGULAR))
            .bg(tidal.surface_10)
            .child(cards::cover_image(
                &cover,
                TOP_HIT_COVER,
                matches!(hit, model::SearchTopHit::Artist(_)),
                tidal,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::SCALE[1]))
                    .child(
                        with_text_style(div().child(kind), typography::PARAGRAPH_10)
                            .text_color(tidal.text_30),
                    )
                    .child(
                        with_text_style(div().child(title), typography::HEADING_20)
                            .text_color(tidal.text_10)
                            .overflow_hidden()
                            .text_ellipsis(),
                    )
                    .child(
                        with_text_style(div().child(subtitle), typography::PARAGRAPH_10)
                            .text_color(tidal.text_30)
                            .overflow_hidden()
                            .text_ellipsis(),
                    ),
            );
        if let Some(route) = route {
            let router = self.router.clone();
            el = el
                .cursor_pointer()
                .hover(|style| style.bg(tidal.fill_30))
                .on_click(move |_, _, cx| router.update(cx, |r, cx| r.open(route.clone(), cx)));
        }
        Some(el.into_any_element())
    }

    /// A seção de faixas: título + a tabela compacta da resposta
    /// (quando há).
    fn tracks_section(
        &mut self,
        results: &model::SearchResultsV2,
        tidal: &Palette,
    ) -> Option<AnyElement> {
        if results.tracks.items.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .id("search-section-tracks")
                .test_support()
                .w_full()
                .gap(px(space::SCALE[3]))
                .child(
                    with_text_style(
                        div().child(messages::TRACKS_TITLE.text()),
                        typography::HEADING_20,
                    )
                    .text_color(tidal.text_10),
                )
                .child(self.tracks.clone())
                .into_any_element(),
        )
    }

    /// Uma seção de cards (fileira rolável): `None` quando o tipo não
    /// trouxe resultado — a seção some.
    fn cards_section(
        &mut self,
        id: &'static str,
        title: &'static str,
        cards: Vec<CardView>,
        tidal: &Palette,
    ) -> Option<AnyElement> {
        if cards.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .id(id)
                .test_support()
                .w_full()
                .gap(px(space::SCALE[3]))
                .child(
                    with_text_style(div().child(title), typography::HEADING_20)
                        .text_color(tidal.text_10),
                )
                .child(cards::card_row(
                    id,
                    &cards,
                    &self.router,
                    &self.player,
                    tidal,
                ))
                .into_any_element(),
        )
    }
}

impl Render for SearchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        let body: AnyElement = match &route {
            Route::Search { query } => {
                let state = self.pages.read(cx).page(&route).cloned();
                match &state {
                    None | Some(Loadable::Loading) => skeleton(&tidal),
                    Some(Loadable::Failed {
                        notice, offline, ..
                    }) => {
                        if *offline {
                            offline_blank(&tidal)
                        } else {
                            v_flex()
                                .id("search-failed")
                                .test_support()
                                .w_full()
                                .items_center()
                                .gap(px(space::SCALE[3]))
                                .py(px(space::SCALE[10]))
                                .child(
                                    with_text_style(
                                        div().child(notice.clone()),
                                        typography::PARAGRAPH_20,
                                    )
                                    .text_color(tidal.text_20),
                                )
                                .child(
                                    Button::new("search-retry")
                                        .rounded(px(radius::PILL))
                                        .ghost()
                                        .label(messages::TRY_AGAIN.text())
                                        .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                                )
                                .into_any_element()
                        }
                    }
                    Some(Loadable::Ready {
                        data: PageData::Search(page),
                        ..
                    }) => self.page(query, page, &tidal, cx),
                    // A rota só traz `PageData::Search`.
                    Some(Loadable::Ready { .. }) => skeleton(&tidal),
                }
            }
            // A view só renderiza na rota de busca (o despacho garante).
            _ => skeleton(&tidal),
        };
        v_flex()
            .id("search-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// O pill de filtro da busca.
fn filter_pill(
    filter: SearchFilter,
    active: bool,
    tidal: &Palette,
    cx: &mut Context<SearchView>,
) -> AnyElement {
    h_flex()
        .id(format!("search-pill-{}", filter.slug()))
        .test_support()
        .h(px(36.0))
        .px(px(space::SCALE[3]))
        .items_center()
        .cursor_pointer()
        .rounded_full()
        .bg(if active {
            tidal.fill_30
        } else {
            tidal.window_bg
        })
        .text_color(if active { tidal.text_10 } else { tidal.text_20 })
        .when(!active, |el| {
            el.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        })
        .on_click(cx.listener(move |this, _, _, cx| this.select_filter(filter, cx)))
        .child(with_text_style(div().child(filter.label()), PILL_LABEL))
        .into_any_element()
}

/// A seção dos uploads do usuário: título e artistas de cada faixa
/// enviada; `None` quando a busca não trouxe nenhuma.
fn uploads_section(results: &model::SearchResultsV2, tidal: &Palette) -> Option<AnyElement> {
    if results.uploads.items.is_empty() {
        return None;
    }
    let rows = results.uploads.items.iter().map(|track| {
        let artists = track
            .artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        v_flex()
            .w_full()
            .child(
                with_text_style(div().child(track.title.clone()), typography::PARAGRAPH_20)
                    .text_color(tidal.text_10),
            )
            .when(!artists.is_empty(), |el| {
                el.child(
                    with_text_style(div().child(artists), typography::PARAGRAPH_20)
                        .text_color(tidal.text_30),
                )
            })
    });
    Some(
        v_flex()
            .id("search-section-uploads")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(
                with_text_style(
                    div().child(messages::UPLOADS_TITLE.text()),
                    typography::HEADING_20,
                )
                .text_color(tidal.text_10),
            )
            .children(rows)
            .into_any_element(),
    )
}

/// O esqueleto enquanto a busca carrega: pills + fileiras.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("search-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[6]))
        .child(
            h_flex()
                .w_full()
                .gap(px(space::SCALE[2]))
                .children((0..7).map(|_| {
                    skeleton::block(tidal)
                        .w(px(80.0))
                        .h(px(36.0))
                        .rounded_full()
                })),
        )
        .children((0..3).map(|index| cards::skeleton_row("search", &index.to_string(), tidal)))
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("search-offline")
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
                div().child(messages::SEARCH_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("search-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `search_pills_filter_state`: os pills de filtro mostram
    //! e escondem as seções **client-side** (um pedido só), o top hit
    //! renderiza e o "Did you mean" abre a consulta corrigida (uma
    //! busca nova). Janela real, rede só contra o servidor local.

    use std::sync::Arc;
    use std::time::Duration;

    use desktop_platform::paths::AppDirs;
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
        point, px, size,
    };
    use tidalgpui_engine::{Fetch, FetchError};
    use tidalgpui_model::AudioQuality;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory};

    use super::*;
    use crate::player::Player;
    use crate::session::tests::{USER_JSON, endpoints, local_server, until};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// Os resultados da busca v2: um de cada tipo, o top hit (artista) e
    /// a correção sugerida — como a fixture `search_v2` do crate `tidal`.
    const SEARCH_V2: &str = r#"{
      "topHits": [
        {"type": "ARTISTS", "value": {"id": 8847, "name": "Daft Punk", "picture": null, "popularity": 82}}
      ],
      "artists": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
        "items": [{"id": 8847, "name": "Daft Punk", "picture": null}]},
      "albums": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
        "items": [{"id": 77646164, "title": "Random Access Memories", "cover": "7e58f111-5b1a-492a-aaf1-88fb55ce8a44", "artists": [{"id": 8847, "name": "Daft Punk", "type": "MAIN"}]}]},
      "tracks": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
        "items": [{"id": 77646168, "title": "Get Lucky", "duration": 369,
          "artists": [{"id": 8847, "name": "Daft Punk", "type": "MAIN"}],
          "album": {"id": 77646164, "title": "Random Access Memories", "cover": "7e58f111-5b1a-492a-aaf1-88fb55ce8a44"}}]},
      "playlists": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
        "items": [{"uuid": "0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a11", "title": "Pop Life", "numberOfTracks": 3, "duration": 900, "creator": {"id": 0}}]},
      "videos": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
        "items": [{"id": 113264, "title": "Around the World", "duration": 244, "imageId": "9a2b8c3d-1a2b-4c3d-8e4f-0a1b2c3d4e5f", "artists": [{"id": 8847, "name": "Daft Punk", "type": "MAIN"}], "releaseDate": "2007-05-14"}]},
      "didYouMean": "daft punk"
    }"#;

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
    }

    /// O grant no cofre, válido por uma hora: o restore não refresca.
    fn grant_json() -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
    async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json())
            .expect("grant no cofre de teste");
        let session = cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        });
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        session
    }

    /// Diretórios de teste isolados por teste.
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
    }

    /// A fábrica de saída falsa do teste (nada é tocado aqui).
    struct FakeFactory;

    impl OutputFactory for FakeFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            let (output, _stats) = audio_out::fake::FakeOutput::shared();
            Ok(output)
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    /// Um fetch que não serve nada (nada é tocado nestes testes).
    struct NoFetch;

    impl Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent("sem stream nos testes".into()))
        }
    }

    /// O player sobre a sessão, com saída e fetch falsos.
    fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
        cx.update(|cx| {
            cx.new(|cx| {
                Player::with_parts(
                    Box::new(FakeFactory),
                    Arc::new(NoFetch),
                    session.clone(),
                    AudioQuality::Lossless,
                    cx,
                )
            })
        })
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell`.
    fn open_shell(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
    ) -> (AnyWindowHandle, Entity<Shell>) {
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1200.), px(800.)),
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx))
                },
            )
        })
        .expect("janela de teste")
    }

    /// Espera o elemento com o id dado aparecer na janela.
    async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        for _ in 0..500 {
            let found = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id.clone()).is_some()
                })
                .unwrap();
            if found {
                return;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("o elemento {id} não apareceu na janela");
    }

    /// GETs de um caminho exato (a query fica de fora do casamento).
    fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
        server
            .requests()
            .into_iter()
            .filter(|request| {
                request.method == "GET" && request.path.split('?').next() == Some(path)
            })
            .map(|request| request.path)
            .collect()
    }

    /// `search_pills_filter_state`: os pills mostram/escondem as seções
    /// client-side (um único pedido de busca), e o "Did you mean" abre a
    /// consulta corrigida — a busca nova é um `open` com novo pedido.
    #[gpui_kit::test]
    async fn search_pills_filter_state(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on("GET", "/v2/search/", ScriptedResponse::json(200, SEARCH_V2));
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Navega para a busca: os resultados chegam com o top hit e as
        // cinco seções (o filtro All mostra todas).
        router.update(cx, |router, cx| {
            router.open(
                Route::Search {
                    query: "daf".into(),
                },
                cx,
            )
        });
        until_visible(cx, window, "search-page").await;
        until_visible(cx, window, "search-top-hit").await;
        until_visible(cx, window, "search-section-tracks").await;
        until_visible(cx, window, "search-section-albums").await;
        until_visible(cx, window, "search-section-artists").await;
        until_visible(cx, window, "search-section-playlists").await;
        until_visible(cx, window, "search-section-videos").await;
        let requests = gets_to(&server, "/v2/search/").len();
        assert_eq!(requests, 1, "a busca saiu uma vez só");

        // O pill Albums: esconde as faixas, mostra os álbuns — SEM novo
        // pedido (client-side).
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-pill-albums", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("search-section-tracks").is_none(),
                "o pill escondeu as faixas"
            );
            assert!(
                window.try_find("search-section-albums").is_some(),
                "o pill mostrou os álbuns"
            );
        })
        .unwrap();
        assert_eq!(
            gets_to(&server, "/v2/search/").len(),
            requests,
            "filtrar é client-side: nenhum pedido novo"
        );

        // O pill Tracks: o inverso.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-pill-tracks", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("search-section-tracks").is_some(),
                "o pill de faixas mostrou a tabela"
            );
            assert!(
                window.try_find("search-section-albums").is_none(),
                "o pill de faixas escondeu os álbuns"
            );
        })
        .unwrap();

        // De volta ao All: todas as seções.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-pill-all", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("search-section-tracks").is_some());
            assert!(window.try_find("search-section-albums").is_some());
        })
        .unwrap();

        // O "Did you mean": o clique abre a rota da consulta corrigida —
        // uma busca NOVA (um pedido a mais), com a consulta corrigida.
        until_visible(cx, window, "search-did-you-mean").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-did-you-mean", cx);
        })
        .unwrap();
        router.read_with(cx, |router, _| {
            assert_eq!(
                router.current(),
                &Route::Search {
                    query: "daft punk".into()
                },
                "o Did you mean abriu a consulta corrigida"
            );
        });
        until(cx, Duration::from_secs(3), || {
            gets_to(&server, "/v2/search/").len() == 2
        })
        .await;
        assert!(
            gets_to(&server, "/v2/search/")[1].contains("query=daft"),
            "a busca nova foi da consulta corrigida: {}",
            gets_to(&server, "/v2/search/")[1]
        );
    }

    /// `paged_row_disabled_arrow_does_not_cover_cards` (D1): a fileira de
    /// álbuns com um card cabe na largura — a seta anterior existe e segue
    /// desligada, sem esmaecido e sem segurar o clique: clicar na borda
    /// esquerda do 1.º card abre a rota do card.
    #[gpui_kit::test]
    async fn paged_row_disabled_arrow_does_not_cover_cards(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on("GET", "/v2/search/", ScriptedResponse::json(200, SEARCH_V2));
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        router.update(cx, |router, cx| {
            router.open(
                Route::Search {
                    query: "daf".into(),
                },
                cx,
            )
        });
        until_visible(cx, window, "search-section-albums-card-0").await;
        until_visible(cx, window, "search-section-albums-previous").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window
                    .try_find("search-section-albums-previous")
                    .and_then(|found| found.disabled()),
                Some(true),
                "a seta existe e está desabilitada"
            );
        })
        .unwrap();

        // A seta desligada é inerte: clicar nela não navega nem pagina.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-section-albums-previous", cx);
        })
        .unwrap();
        router.read_with(cx, |router, _| {
            assert!(
                matches!(router.current(), Route::Search { .. }),
                "a seta desligada não tem área de clique"
            );
        });

        // A borda esquerda do card abre a rota (a seta desligada saiu de
        // cima do conteúdo).
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click_at(
                "search-section-albums-card-0",
                point(px(4.0), px(100.0)),
                cx,
            );
        })
        .unwrap();
        router.read_with(cx, |router, _| {
            assert_eq!(
                *router.current(),
                Route::Album(model::AlbumId(77646164)),
                "a seta desligada não cobre o clique no card"
            );
        });
    }

    /// `uploads_pill_filters_uploads`: a busca pede `UPLOADS`, a seção
    /// de uploads aparece no All e o pill Uploads mostra só ela.
    #[gpui_kit::test]
    async fn uploads_pill_filters_uploads(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let with_uploads = SEARCH_V2.replacen(
            r#""didYouMean""#,
            r#""uploads": {"limit": 50, "offset": 0, "totalNumberOfItems": 1,
                "items": [{"id": 4, "title": "Emi", "duration": 100}]},
              "didYouMean""#,
            1,
        );
        server.on(
            "GET",
            "/v2/search/",
            ScriptedResponse::json(200, &with_uploads),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        router.update(cx, |router, cx| {
            router.open(
                Route::Search {
                    query: "emi".into(),
                },
                cx,
            )
        });
        until_visible(cx, window, "search-section-uploads").await;
        assert!(
            gets_to(&server, "/v2/search/")[0].contains("UPLOADS"),
            "a busca pede os uploads"
        );

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("search-pill-uploads", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("search-section-uploads").is_some());
            assert!(
                window.try_find("search-section-tracks").is_none(),
                "o pill Uploads escondeu as faixas"
            );
        })
        .unwrap();
    }
}
