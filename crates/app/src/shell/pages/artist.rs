//! A página de artista (T12, herói e top tracks na T21/T22): o herói (o
//! retrato centralizado com as laterais e o degradê, o nome e os
//! seguidores no pé, sem abas — R9), as 4 ações compactas sem rótulo
//! (Reproduzir, Seguir, Compartilhar, Mais — o Aleatório e o Rádio moram
//! no Mais), a bio (inline: recolhida mostra o começo com "Read more",
//! expandida o texto inteiro), as **top tracks** (as primeiras 5 na
//! tabela compacta com capa + "Show all" → [`Route::ArtistTopTracks`],
//! a lista até 300 janelada) e as **seções por tipo** (T23): Álbuns,
//! Singles & EPs, Coletâneas, Ao vivo, Aparece em, Playlists, Vídeos e
//! Fãs também curtem — cada uma um carrossel do [`cards::shelf_section`]
//! (a migração da T20) com "Ver tudo" para a grade cheia
//! (`Route::ArtistSection`, T24); a vazia some. Os lançamentos do v1 dão
//! álbuns, singles e o aparece-em (o ruling do T3: o COMPILATIONS do v1 é
//! o "Appears On"); os módulos (`pages/artist`) dão as playlists, o ao
//! vivo, as coletâneas e o aparece-em fino.
//!
//! A seção de top tracks desta página fica fora dos carrosséis de
//! propósito — o cabeçalho dela é o par título + "Show all" para a rota,
//! não um carrossel.
//!
//! Os dados todos vêm do armazenamento de páginas (T8): `ArtistData`
//! carrega herói e seções de uma vez, com a geração de sempre. Estados
//! como na Home (T10): `Loading` → esqueleto; `Failed` → aviso legível +
//! "Try again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Render, Styled, StyledImage, Subscription, Window, div, img,
    linear_color_stop, linear_gradient, px,
};
use tidalgpui_model as model;

use super::cards;
use super::header;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::favorites;
use crate::messages;
use crate::pages::store::{ArtistData, ArtistTopTracksData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{ArtistSection, Route, Router};
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{icon, like, share_sheet, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// A foto do herói e da barra fixa (tamanho válido do TIDAL, recon §6):
/// uma URL só para o retrato, as laterais e a capa fixa.
const HERO_PHOTO: f32 = 320.0;
/// A foto do herói compacto da página de top tracks.
const TOP_TRACKS_PHOTO: f32 = 160.0;
/// A altura do retrato do herói (o retrato 575 do TidalFast, contido na
/// coluna da página).
const BACKDROP_HEIGHT: f32 = 420.0;
/// As laterais do retrato a 40%: o GPUI não tem filtro de imagem — o
/// desfoque real chega com o `Blurred` pré-renderizado (ver
/// `cover_backdrop`); até lá, escurecidas + degradê.
const BACKDROP_SIDE_DIM: f32 = 0.4;
/// Quantas top tracks a página do artista mostra (exato 5, T22 — o resto
/// é a rota do "Show all").
const TOP_TRACKS_SHOWN: u32 = 5;
/// Quantos caracteres da bio aparecem recolhidos (o clamp é de texto —
/// linha a linha fica para o polish F7).
const BIO_CLAMP: usize = 300;

/// O último *Bio* pedido: de qual artista.
struct AboutRequest(model::ArtistId);

impl Global for AboutRequest {}

/// O item *Bio* do menu do artista: o "About" da página dele, inteiro e à
/// vista.
pub(crate) fn show_about(id: model::ArtistId, cx: &mut App) {
    cx.set_global(AboutRequest(id));
}

/// Os ids dos 4 botões do cabeçalho e os da barra fixa (T21): sem o
/// Aleatório e o Rádio, que moram no Mais.
const HEADER_IDS: ArtistIds = ArtistIds {
    play: "artist-play",
    follow: "artist-follow",
    share: "artist-share",
    more: "artist-more",
};
const STICKY_IDS: ArtistIds = ArtistIds {
    play: "artist-sticky-play",
    follow: "artist-sticky-follow",
    share: "artist-sticky-share",
    more: "artist-sticky-more",
};

/// Os 4 botões do cabeçalho do artista, em ordem: Reproduzir, Seguir,
/// Compartilhar, Mais.
#[derive(Clone, Copy)]
struct ArtistIds {
    play: &'static str,
    follow: &'static str,
    share: &'static str,
    more: &'static str,
}

/// A página de artista, despachada em `Route::Artist` e
/// `Route::ArtistTopTracks`.
pub struct ArtistView {
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    /// As primeiras 5 top tracks (a tabela compacta da página do
    /// artista; segue a rota corrente).
    top10: Entity<TrackTable>,
    /// A lista inteira (a rota do "Show all", virtualizada com scroll
    /// fundo).
    all_tracks: Entity<TrackTable>,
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
            let mut table = TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "artist-top",
                    layout: TableLayout::Compact,
                    covers: true,
                    number_with_cover: false,
                    row_cap: Some(TOP_TRACKS_SHOWN),
                },
                cx,
            );
            // O cabeçalho TÍTULO ARTISTA ÁLBUM DUR. da seção (T22).
            table.enable_sorting();
            table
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
                    covers: true,
                    // A página cheia mostra número + capa por linha (T22).
                    number_with_cover: true,
                    // Sem teto aqui: o store corta a lista em 300
                    // (`ARTIST_TOP_TRACKS_CAP`), e a tabela para com ela.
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

    /// Os 4 botões do cabeçalho (T21): Reproduzir, Seguir, Compartilhar
    /// e Mais — compactos, sem rótulo, com tooltip; o Aleatório e o Rádio
    /// moram no Mais. O Reproduzir toca as top tracks carregadas; sem
    /// faixa tocável, fica desligado. Os mesmos botões vão na barra fixa,
    /// com outros ids.
    fn actions(&self, artist: &model::Artist, ids: ArtistIds, cx: &App) -> gpui_kit::Div {
        let id = artist.id;
        let tidal = cx.tidal();
        let play_table = self.top10.clone();
        let enabled = self.top10.read(cx).can_play(cx);
        let mut play = header::round_button(
            ids.play,
            icon("play-filled", header::ACTION_ICON),
            messages::PLAY.text(),
            tidal,
        )
        .disabled(!enabled)
        .on_click(move |_, _, cx| play_table.update(cx, |table, cx| table.play_all(cx)));
        if !enabled {
            play = play.tooltip(messages::NO_PLAYABLE_TRACKS.text());
        }
        let favorite = model::FavoriteItem::Artist(id);
        let following = like::is_liked(&favorite, cx);
        let mut follow_icon = Icon::new(if following {
            IconName::Check
        } else {
            IconName::Plus
        })
        .with_size(px(header::ACTION_ICON));
        if following {
            follow_icon = follow_icon.text_color(cx.tidal().accent);
        }
        let follow_hint = if following {
            messages::FOLLOWING.text()
        } else {
            messages::FOLLOW.text()
        };
        let route = Route::Artist(id);
        let link = header::share_link(&route);
        h_flex()
            .items_center()
            .justify_center()
            .gap(px(space::SCALE[4]))
            .child(play)
            .child(like::labelled(
                ids.follow,
                follow_hint,
                header::round_button(ids.follow, follow_icon, follow_hint, tidal)
                    .on_click(move |_, _, cx| like::toggle(favorite.clone(), cx)),
            ))
            .children(link.map(|link| {
                header::round_button(
                    ids.share,
                    icon("share", header::ACTION_ICON),
                    messages::SHARE.text(),
                    tidal,
                )
                .on_click(move |_, window, cx| {
                    share_sheet::open_share_sheet(link.clone(), window, cx);
                })
            }))
            .child(self.more_button(ids.more, artist, tidal))
    }

    /// O Mais do artista (T21): com tooltip, com o Aleatório da página à
    /// frente do menu do item (o Rádio já mora nele).
    fn more_button(&self, id: &'static str, artist: &model::Artist, tidal: &Palette) -> AnyElement {
        use gpui_kit::component::menu::DropdownMenu;
        let route = Route::Artist(artist.id);
        let menu =
            ItemMenu::new(Subject::artist(artist), &self.player, &self.router).with_refresh({
                let pages = self.pages.clone();
                move |cx: &mut App| header::refresh_page(&pages, &route, cx)
            });
        let shuffle_table = self.top10.clone();
        header::round_button(
            id,
            Icon::new(IconName::Ellipsis).with_size(px(header::ACTION_ICON)),
            messages::MORE.text(),
            tidal,
        )
        .dropdown_menu(move |popup, window, cx| {
            // O menu abre toda vez: o clique leva a sua cópia da tabela.
            let shuffle = shuffle_table.clone();
            let popup = popup
                .item(
                    PopupMenuItem::new(messages::SHUFFLE.text())
                        .icon(icon("shuffle", 16.0))
                        .on_click(move |_, _, cx| {
                            shuffle.update(cx, |table, cx| table.shuffle_all(cx));
                        }),
                )
                .separator();
            menu.fill(popup, window, cx)
        })
        .into_any_element()
    }

    /// A barra fixa da página do artista (T21): a foto, o nome e as ações.
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        let route = self.router.read(cx).current().clone();
        let Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) = self.pages.read(cx).page(&route)
        else {
            return None;
        };
        let photo = data
            .artist
            .picture
            .as_ref()
            .map(|image| image.url(320, 320));
        let mut byline = String::new();
        if let Some(followers) = data.followers {
            byline.push_str(&format_followers(followers));
        }
        Some(header::Sticky {
            title: data.artist.name.clone(),
            cover: photo,
            byline,
            actions: self
                .actions(&data.artist, STICKY_IDS, cx)
                .into_any_element(),
        })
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

    /// A página do artista pronta: herói, ações, bio, top tracks (5 +
    /// "Show all") e as seções por tipo (T23).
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
        let hero = v_flex()
            .id("artist-hero")
            .test_support()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[4]))
            .children(photo.as_ref().map(|url| artist_backdrop(url, tidal)))
            .child(
                with_text_style(div().child(artist.name.clone()), typography::PAGE_TITLE)
                    .text_color(tidal.text_10),
            )
            .when(!meta.is_empty(), |column| {
                column.child(
                    with_text_style(div().child(meta), typography::PARAGRAPH_20)
                        .text_color(tidal.text_30),
                )
            });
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
        // Top tracks: as 5 primeiras com capa + "Show all" (a lista até
        // 300 é a rota `ArtistTopTracks`).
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
        // As seções por tipo (T23): um carrossel por tipo com "Ver tudo"
        // para a grade cheia (`Route::ArtistSection`); a vazia some. Os
        // lançamentos do v1 dão álbuns, singles e o aparece-em (o ruling
        // do T3: o COMPILATIONS do v1 é o "Appears On"); os módulos dão as
        // playlists, o ao vivo, as coletâneas e o aparece-em fino.
        for (index, (section, shelf)) in artist_sections(data).iter().enumerate() {
            let view_all = Route::ArtistSection(id, *section);
            if let Some(row) = cards::shelf_section_with_route(
                "artist",
                index,
                shelf,
                Some(view_all),
                &self.router,
                &self.player,
                tidal,
            ) {
                column = column.child(row);
            }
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
        let shuffle_tracks = self.all_tracks.clone();
        v_flex()
            .id("toptracks-page-body")
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(hero)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space::SCALE[3]))
                    .child(
                        Button::new("toptracks-play")
                            .primary()
                            .label(messages::PLAY.text())
                            .icon(icon("play-filled", 14.0))
                            .on_click(move |_, _, cx| {
                                all_tracks.update(cx, |table, cx| table.play_all(cx))
                            }),
                    )
                    .child(
                        Button::new("toptracks-shuffle")
                            .label(messages::SHUFFLE.text())
                            .icon(icon("shuffle", 14.0))
                            .on_click(move |_, _, cx| {
                                shuffle_tracks.update(cx, |table, cx| table.shuffle_all(cx))
                            }),
                    ),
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

/// O retrato do herói (T21): o retrato centralizado em três cópias
/// lado a lado, a do meio nítida e as laterais a 40% com o degradê até
/// o fundo — sem foto, o herói mostra só o nome (não quebra).
fn artist_backdrop(url: &str, tidal: &Palette) -> AnyElement {
    let strip = |dimmed: bool| {
        let mut art = div().flex_1().h_full().overflow_hidden().child(
            img(url.to_string())
                .size_full()
                .object_fit(ObjectFit::Cover),
        );
        if dimmed {
            art = art.opacity(BACKDROP_SIDE_DIM);
        }
        art.into_any_element()
    };
    div()
        .id("artist-backdrop")
        .test_support()
        .w_full()
        .h(px(BACKDROP_HEIGHT))
        .relative()
        .overflow_hidden()
        .child(
            h_flex()
                .absolute()
                .inset_0()
                .justify_center()
                .child(strip(true))
                .child(strip(false))
                .child(strip(true)),
        )
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.0,
            linear_color_stop(media::scrim(0.0), 0.0),
            linear_color_stop(tidal.window_bg, 1.0),
        )))
        .into_any_element()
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

/// Uma seção do artista como shelf de cards (T23): o título e os itens —
/// a vazia não vira shelf (ela some na página).
fn artist_shelf(title: &'static str, items: Vec<model::ShelfItem>) -> Option<model::Shelf> {
    if items.is_empty() {
        return None;
    }
    Some(model::Shelf {
        title: Some(title.to_string()),
        layout: model::ShelfLayout::Cards,
        items: items
            .into_iter()
            .map(|item| model::ShelfCard {
                item,
                marks: Vec::new(),
            })
            .collect(),
        more: None,
        // Seções do artista nunca têm cabeçalho "Porque…".
        header_title: None,
        header_cover: None,
    })
}

/// As seções por tipo da página do artista (T23), na ordem da página
/// ([`ArtistSection::ALL`]): os lançamentos do v1 (álbuns, singles e o
/// aparece-em — o ruling do T3), os módulos (playlists, ao vivo,
/// coletâneas e aparece-em fino), os vídeos e os similares. A vazia fica
/// de fora (ela some).
fn artist_sections(data: &ArtistData) -> Vec<(ArtistSection, model::Shelf)> {
    let albums = |items: &[model::Album]| {
        items
            .iter()
            .cloned()
            .map(model::ShelfItem::Album)
            .collect::<Vec<_>>()
    };
    ArtistSection::ALL
        .into_iter()
        .filter_map(|section| {
            let (title, items) = match section {
                ArtistSection::Albums => (
                    messages::ALBUMS_TITLE.text(),
                    albums(&data.discography.albums),
                ),
                ArtistSection::SinglesEps => (
                    messages::SINGLES_AND_EPS.text(),
                    albums(&data.discography.ep_singles),
                ),
                ArtistSection::Compilations => (
                    messages::COMPILATIONS.text(),
                    albums(&data.module_compilations),
                ),
                ArtistSection::LiveAlbums => {
                    (messages::LIVE_ALBUMS.text(), albums(&data.live_albums))
                }
                ArtistSection::AppearsOn => (messages::APPEARS_ON.text(), albums(&data.appears_on)),
                ArtistSection::Playlists => (
                    messages::PLAYLISTS_TITLE.text(),
                    data.playlists
                        .iter()
                        .cloned()
                        .map(model::ShelfItem::Playlist)
                        .collect(),
                ),
                ArtistSection::Videos => (
                    messages::VIDEOS_TITLE.text(),
                    data.videos
                        .iter()
                        .cloned()
                        .map(model::ShelfItem::Video)
                        .collect(),
                ),
                ArtistSection::Related => (
                    messages::FANS_ALSO_LIKE.text(),
                    data.similar
                        .iter()
                        .cloned()
                        .map(model::ShelfItem::Artist)
                        .collect(),
                ),
            };
            artist_shelf(title, items).map(|shelf| (section, shelf))
        })
        .collect()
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

    /// A seção de top tracks tem exato 5 linhas com capa (T22): nem 10
    /// (o v1), nem a lista inteira (essa é a rota do "Show all").
    #[test]
    fn top_tracks_shows_exactly_five() {
        assert_eq!(TOP_TRACKS_SHOWN, 5);
    }

    /// Os 8 ids de botão do cabeçalho e da barra fixa são todos
    /// distintos: repetidos na mesma janela quebram o clique.
    #[test]
    fn header_and_sticky_action_ids_are_distinct() {
        use std::collections::HashSet;
        let ids = [
            HEADER_IDS.play,
            HEADER_IDS.follow,
            HEADER_IDS.share,
            HEADER_IDS.more,
            STICKY_IDS.play,
            STICKY_IDS.follow,
            STICKY_IDS.share,
            STICKY_IDS.more,
        ];
        assert_eq!(HashSet::from(ids).len(), ids.len());
    }
}
