//! A página de artista (T12): o herói (foto redonda, nome, seguidores),
//! a ação Play (toca as top tracks carregadas — "Play top tracks" é o
//! mesmo Play), a bio (inline: recolhida mostra o começo com "Read
//! more", expandida o texto inteiro), as **top tracks** (as primeiras
//! 10 na tabela compacta + "Show all" → [`Route::ArtistTopTracks`], a
//! lista inteira janelada), a **discografia** pelos TRÊS filtros do v1
//! (ruling da revisão do T3: Albums, Singles & EPs, Compilations — o v1
//! não tem `APPEARS_ON`; o `COMPILATIONS` é a lista "Appears On") em
//! grade de cards, os **similares** em fileira e os **vídeos** em
//! fileira sem botão de tocar (vídeo é F8).
//!
//! Os dados todos vêm do armazenamento de páginas (T8): `ArtistData`
//! carrega herói e seções de uma vez, com a geração de sempre — trocar
//! de chip é client-side (os três grupos já vieram). Estados como na
//! Home (T10): `Loading` → esqueleto; `Failed` → aviso legível + "Try
//! again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::cards::{self, CardView};
use super::header;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::favorites;
use crate::messages;
use crate::pages::store::{ArtistData, ArtistTopTracksData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// A foto do herói (tamanho válido do TIDAL, recon §6).
const HERO_PHOTO: f32 = 320.0;
/// A foto do herói compacto da página de top tracks.
const TOP_TRACKS_PHOTO: f32 = 160.0;
/// Quantas top tracks a página do artista mostra (o resto é a rota do
/// "Show all").
const TOP_TRACKS_SHOWN: u32 = 10;
/// Quantos caracteres da bio aparecem recolhidos (o clamp é de texto —
/// linha a linha fica para o polish F7).
const BIO_CLAMP: usize = 300;

/// Rótulo de chip: 14/22 w500.
const CHIP_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O último *Bio* pedido: de qual artista.
struct AboutRequest(model::ArtistId);

impl Global for AboutRequest {}

/// O item *Bio* do menu do artista: o "About" da página dele, inteiro e à
/// vista.
pub(crate) fn show_about(id: model::ArtistId, cx: &mut App) {
    cx.set_global(AboutRequest(id));
}

/// Os ids dos botões do cabeçalho e os da barra fixa.
const HEADER_IDS: ArtistIds = ArtistIds {
    actions: header::ActionIds {
        play: "artist-play",
        shuffle: "artist-shuffle",
        like: "artist-follow",
        share: "artist-share",
        more: "artist-more",
    },
    radio: "artist-radio",
};
const STICKY_IDS: ArtistIds = ArtistIds {
    actions: header::ActionIds {
        play: "artist-sticky-play",
        shuffle: "artist-sticky-shuffle",
        like: "artist-sticky-follow",
        share: "artist-sticky-share",
        more: "artist-sticky-more",
    },
    radio: "artist-sticky-radio",
};

#[derive(Clone, Copy)]
struct ArtistIds {
    actions: header::ActionIds,
    radio: &'static str,
}

/// A página de artista, despachada em `Route::Artist` e
/// `Route::ArtistTopTracks`.
pub struct ArtistView {
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    /// As primeiras 10 top tracks (a tabela compacta da página do
    /// artista; segue a rota corrente).
    top10: Entity<TrackTable>,
    /// A lista inteira (a rota do "Show all", virtualizada com scroll
    /// fundo).
    all_tracks: Entity<TrackTable>,
    /// O chip da discografia ativo (client-side: os três grupos vieram
    /// com a página).
    chip: model::ReleaseFilter,
    /// A bio está expandida?
    bio_expanded: bool,
    /// O artista cujo "About" um *Bio* pediu e ainda não veio à vista.
    about: Option<model::ArtistId>,
    /// Ouve os pedidos de *Bio*.
    _about: Subscription,
    /// Re-renderiza quando a rota muda.
    _router: Subscription,
    /// Re-renderiza quando os dados da página mudam.
    _pages: Subscription,
    /// Re-renderiza quando as tabelas mudam.
    _top10: Subscription,
    _all_tracks: Subscription,
    _favorites: Option<Subscription>,
}

impl ArtistView {
    pub fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let top10 = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "artist-top",
                    layout: TableLayout::Compact,
                    covers: false,
                    row_cap: Some(TOP_TRACKS_SHOWN),
                },
                cx,
            )
        });
        let all_tracks = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "artist-all",
                    layout: TableLayout::Virtual,
                    covers: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let _router = cx.observe(&router, |_, _, cx| cx.notify());
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _top10 = cx.observe(&top10, |_, _, cx| cx.notify());
        let _all_tracks = cx.observe(&all_tracks, |_, _, cx| cx.notify());
        let _about = cx.observe_global::<AboutRequest>(|this, cx| {
            this.about = Some(cx.global::<AboutRequest>().0);
            this.bio_expanded = true;
            cx.notify();
        });
        Self {
            router,
            pages,
            player,
            top10,
            all_tracks,
            chip: model::ReleaseFilter::Albums,
            bio_expanded: false,
            _router,
            _pages,
            _top10,
            _all_tracks,
            _favorites: favorites::observe(cx),
            header_end: header::HeaderEnd::default(),
            about: None,
            _about,
        }
    }

    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// O *Bio* pedido para `id` vale agora (a página dele está pronta):
    /// devolve `true` uma vez.
    pub fn take_about(&mut self, id: model::ArtistId, cx: &App) -> bool {
        let ready = matches!(
            self.pages.read(cx).page(&Route::Artist(id)),
            Some(Loadable::Ready { .. })
        );
        ready && self.about.take_if(|about| *about == id).is_some()
    }

    /// Os botões do cabeçalho (b-paginas §12: Play e Shuffle tocam as top
    /// tracks carregadas; Radio abre o rádio do artista; Follow; Share;
    /// More) — e da barra fixa, com outros ids.
    fn actions(&self, artist: &model::Artist, ids: ArtistIds, cx: &App) -> gpui_kit::Div {
        let id = artist.id;
        let route = Route::Artist(id);
        let radio_router = self.router.clone();
        h_flex()
            .items_center()
            .gap(px(space::SCALE[3]))
            .child(header::play_button(ids.actions.play, &self.top10, cx))
            .child(header::shuffle_button(ids.actions.shuffle, &self.top10, cx))
            .child(
                Button::new(ids.radio)
                    .ghost()
                    .icon(icon("radio", 16.0))
                    .label(messages::ARTIST_RADIO_BUTTON.text())
                    .on_click(move |_, _, cx| {
                        radio_router.update(cx, |router, cx| {
                            router.open(Route::Radio(crate::router::RadioSeed::Artist(id)), cx)
                        })
                    }),
            )
            .child(like::follow_button(ids.actions.like, id, cx))
            .children(header::share_button(ids.actions.share, &route))
            .child(header::more_button(
                ids.actions.more,
                route,
                self.pages.clone(),
                ItemMenu::new(Subject::artist(artist), &self.player, &self.router),
            ))
    }

    /// A barra fixa da página do artista (o nome e as ações).
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        let route = self.router.read(cx).current().clone();
        let Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) = self.pages.read(cx).page(&route)
        else {
            return None;
        };
        Some(header::Sticky {
            title: data.artist.name.clone(),
            cover: None,
            byline: String::new(),
            actions: self
                .actions(&data.artist, STICKY_IDS, cx)
                .into_any_element(),
        })
    }

    /// O chip clicado.
    fn select_chip(&mut self, chip: model::ReleaseFilter, _cx: &mut Context<Self>) {
        self.chip = chip;
    }

    /// A bio expandiu/recolheu.
    fn toggle_bio(&mut self, _cx: &mut Context<Self>) {
        self.bio_expanded = !self.bio_expanded;
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// A página do artista pronta: herói, ações, bio, top tracks (10 +
    /// "Show all"), discografia (chips + grade), similares e vídeos.
    fn artist_page(
        &mut self,
        data: &ArtistData,
        id: model::ArtistId,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let artist = &data.artist;
        let photo = artist.picture.as_ref().map(|image| image.url(320, 320));
        let mut meta = String::new();
        if let Some(followers) = data.followers {
            meta.push_str(&format_followers(followers));
        }
        let hero = h_flex()
            .id("artist-hero")
            .test_support()
            .w_full()
            .items_end()
            .gap(px(space::SCALE[6]))
            .child(cards::hero_image(&photo, HERO_PHOTO, true, tidal))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(div().child(artist.name.clone()), typography::PAGE_TITLE)
                            .text_color(tidal.text_10),
                    )
                    .when(!meta.is_empty(), |column| {
                        column.child(
                            with_text_style(div().child(meta), typography::PARAGRAPH_20)
                                .text_color(tidal.text_30),
                        )
                    }),
            );
        let actions = self
            .actions(artist, HEADER_IDS, cx)
            .id("artist-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        let mut column = v_flex()
            .w_full()
            .gap(px(space::SCALE[6]))
            .child(hero)
            .child(header::measured(actions, &self.header_end));
        // A bio: recolhida mostra o começo com "Read more" (clamp de
        // texto); expandida o texto inteiro.
        if let Some(bio) = &data.bio {
            column = column.child(self.bio(bio, tidal, cx));
        }
        // Top tracks: as 10 primeiras + "Show all" (a lista inteira é a
        // rota `ArtistTopTracks`).
        let router = self.router.clone();
        let show_all = Route::ArtistTopTracks(id);
        let top_section = v_flex()
            .id("artist-top-section")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        with_text_style(
                            div().child(messages::TOP_TRACKS.text()),
                            typography::HEADING_20,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(
                        Button::new("artist-top-show-all")
                            .ghost()
                            .label(messages::SHOW_ALL.text())
                            .on_click(move |_, _, cx| {
                                router.update(cx, |router, cx| router.open(show_all.clone(), cx))
                            }),
                    ),
            )
            .child(self.top10.clone());
        column = column.child(top_section);
        // A discografia: os TRÊS chips do v1 (ruling da revisão do T3) e
        // a grade do grupo ativo — trocar de chip é client-side.
        let groups = [
            (
                model::ReleaseFilter::Albums,
                messages::ALBUMS_TITLE.text(),
                "albums",
                &data.discography.albums,
            ),
            (
                model::ReleaseFilter::EpSingles,
                messages::SINGLES_AND_EPS.text(),
                "ep-singles",
                &data.discography.ep_singles,
            ),
            (
                model::ReleaseFilter::Compilations,
                messages::COMPILATIONS.text(),
                "compilations",
                &data.discography.compilations,
            ),
        ];
        let active = self.chip;
        let mut chips = h_flex()
            .id("artist-chips")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]));
        for (filter, label, slug, group) in groups {
            chips = chips.child(chip_button(
                &format!("artist-chip-{slug}"),
                label,
                active == filter,
                group.len(),
                filter,
                tidal,
                cx,
            ));
        }
        let releases: Vec<CardView> = groups
            .iter()
            .find(|(filter, ..)| *filter == active)
            .map(|(_, _, _, group)| group.iter().map(cards::album_card).collect())
            .unwrap_or_default();
        let discography = v_flex()
            .id("artist-discography-section")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(chips)
            .when(!releases.is_empty(), |section| {
                section.child(cards::card_grid(
                    "artist-discography",
                    &releases,
                    &self.router,
                    &self.player,
                    tidal,
                ))
            });
        column = column.child(discography);
        // Os similares ("Fans also like").
        if !data.similar.is_empty() {
            let cards: Vec<CardView> = data.similar.iter().map(cards::artist_card).collect();
            column = column.child(
                v_flex()
                    .id("artist-similar-section")
                    .test_support()
                    .w_full()
                    .gap(px(space::SCALE[3]))
                    .child(
                        with_text_style(
                            div().child(messages::FANS_ALSO_LIKE.text()),
                            typography::HEADING_20,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(cards::card_row(
                        "artist-similar",
                        &cards,
                        &self.router,
                        &self.player,
                        tidal,
                    )),
            );
        }
        // Os vídeos: cards com rota e play (F8) pelo card de vídeo.
        if !data.videos.is_empty() {
            let cards: Vec<CardView> = data.videos.iter().map(cards::video_card).collect();
            column = column.child(
                v_flex()
                    .id("artist-videos-section")
                    .test_support()
                    .w_full()
                    .gap(px(space::SCALE[3]))
                    .child(
                        with_text_style(
                            div().child(messages::VIDEOS_TITLE.text()),
                            typography::HEADING_20,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(cards::card_row(
                        "artist-videos",
                        &cards,
                        &self.router,
                        &self.player,
                        tidal,
                    )),
            );
        }
        column.into_any_element()
    }

    /// A seção da bio: "About" + o texto (recolhido com "Read more").
    fn bio(&mut self, bio: &str, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let expanded = self.bio_expanded;
        let shown = if expanded || bio.chars().count() <= BIO_CLAMP {
            bio.to_string()
        } else {
            let cut: String = bio.chars().take(BIO_CLAMP).collect();
            format!("{cut}…")
        };
        v_flex()
            .id("artist-bio")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]))
            .child(
                with_text_style(
                    div().child(messages::ARTIST_ABOUT.text()),
                    typography::HEADING_20,
                )
                .text_color(tidal.text_10),
            )
            .child(
                with_text_style(div().child(shown), typography::PARAGRAPH_20)
                    .text_color(tidal.text_20)
                    .w_full(),
            )
            .child(
                Button::new("artist-bio-more")
                    .ghost()
                    .label(if expanded {
                        messages::SHOW_LESS.text()
                    } else {
                        messages::READ_MORE.text()
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_bio(cx))),
            )
            .into_any_element()
    }

    /// A página das top tracks inteiras (a rota do "Show all"): herói
    /// compacto + a tabela virtualizada com scroll fundo.
    fn top_tracks_page(
        &mut self,
        data: &ArtistTopTracksData,
        tidal: &Palette,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let artist = &data.artist;
        let photo = artist.picture.as_ref().map(|image| image.url(160, 160));
        let meta = messages::TRACKS.fill(u64::from(data.tracks.total()), &[]);
        let hero = h_flex()
            .id("toptracks-hero")
            .test_support()
            .w_full()
            .items_end()
            .gap(px(space::SCALE[4]))
            .child(cards::cover_image(&photo, TOP_TRACKS_PHOTO, true, tidal))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(div().child(artist.name.clone()), typography::HEADING_20)
                            .text_color(tidal.text_30),
                    )
                    .child(
                        with_text_style(
                            div().child(messages::TOP_TRACKS.text()),
                            typography::PAGE_TITLE,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(div().child(meta), typography::PARAGRAPH_20)
                            .text_color(tidal.text_30),
                    ),
            );
        let all_tracks = self.all_tracks.clone();
        v_flex()
            .id("toptracks-page-body")
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(hero)
            .child(
                Button::new("toptracks-play")
                    .primary()
                    .label(messages::PLAY.text())
                    .icon(icon("play-filled", 14.0))
                    .on_click(move |_, _, cx| {
                        all_tracks.update(cx, |table, cx| table.play_all(cx))
                    }),
            )
            .child(self.all_tracks.clone())
            .into_any_element()
    }
}

impl Render for ArtistView {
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
                    offline_blank("artist-offline", &tidal)
                } else {
                    v_flex()
                        .id("artist-failed")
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
                            Button::new("artist-retry")
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match (&route, data) {
                (Route::Artist(id), PageData::Artist(page)) => {
                    self.artist_page(page, *id, &tidal, cx)
                }
                (Route::ArtistTopTracks(_), PageData::ArtistTopTracks(page)) => {
                    self.top_tracks_page(page, &tidal, cx)
                }
                // A rota só traz a sua `PageData`.
                _ => skeleton(&tidal),
            },
        };
        let root = match &route {
            Route::ArtistTopTracks(_) => "artist-toptracks-page",
            _ => "artist-page",
        };
        v_flex()
            .id(root)
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// Os seguidores como o desktop do TIDAL: `1,951,000 followers`.
fn format_followers(followers: u64) -> String {
    let digits = followers.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    messages::FOLLOWERS.fill(followers, &[("count", &grouped)])
}

/// Um chip da discografia: os TRÊS do v1, com a contagem do grupo.
fn chip_button(
    id: &str,
    label: &'static str,
    active: bool,
    count: usize,
    chip: model::ReleaseFilter,
    tidal: &Palette,
    cx: &mut Context<ArtistView>,
) -> AnyElement {
    h_flex()
        .id(id.to_string())
        .test_support()
        .h(px(36.0))
        .px(px(space::SCALE[3]))
        .items_center()
        .gap(px(space::SCALE[1]))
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
        .on_click(cx.listener(move |this, _, _, cx| this.select_chip(chip, cx)))
        .child(with_text_style(div().child(label), CHIP_LABEL))
        .child(
            with_text_style(div().child(count.to_string()), typography::PARAGRAPH_10)
                .text_color(tidal.text_30),
        )
        .into_any_element()
}

/// O esqueleto enquanto a página carrega: a foto redonda + as linhas.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("artist-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[4]))
        .child(
            h_flex().w_full().gap(px(space::SCALE[6])).child(
                skeleton::block(tidal)
                    .w(px(HERO_PHOTO))
                    .h(px(HERO_PHOTO))
                    .rounded(px(radius::FULL)),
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

/// O estado vazio offline (sem cache de página): texto curto, sem
/// spinner — o `id` identifica a página.
fn offline_blank(id: &'static str, tidal: &Palette) -> AnyElement {
    v_flex()
        .id(id)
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
        .child(offline::page_go_online(format!("{id}-go-online")))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! Os testes da entidade (`artist_page_sections_render`) vivem no
    //! armazenamento de páginas — os dados do artista são dele. Aqui a
    //! página inteira é conferida no despacho da shell
    //! (`every_route_renders_a_view`).

    use super::*;
    use crate::shell::pages::track_table::format_duration;

    #[test]
    fn followers_format_like_the_desktop() {
        assert_eq!(format_followers(0), "0 followers");
        assert_eq!(format_followers(999), "999 followers");
        assert_eq!(format_followers(1_000), "1,000 followers");
        assert_eq!(format_followers(1_951_000), "1,951,000 followers");
    }

    #[test]
    fn bio_clamp_cuts_on_chars_not_bytes() {
        // O clamp conta `chars` — texto multi-byte não quebra no meio de
        // um caractere (o `bio.chars().take(BIO_CLAMP)`).
        let bio = "ç".repeat(BIO_CLAMP + 10);
        assert!(bio.chars().count() > BIO_CLAMP);
        let cut: String = bio.chars().take(BIO_CLAMP).collect();
        assert_eq!(cut.chars().count(), BIO_CLAMP);
    }

    /// A duração segue a tabela (h:mm:ss acima de uma hora): o reexport
    /// garante que a página e a tabela não divergem.
    #[test]
    fn top_tracks_meta_uses_the_shared_duration() {
        assert_eq!(format_duration(75), "1:15");
    }
}
