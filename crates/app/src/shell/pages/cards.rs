//! Os cards compartilhados (T10/T12): o card de uma shelf da Home é o
//! mesmo da discografia do artista, das seções de resultados da busca,
//! dos grids da Coleção e da página da shelf. A fileira de cards (com
//! "View all") serve a Home e a shelf; a grade (que quebra linha) serve
//! a discografia, a Coleção e os "Top artists" da Home.
//!
//! O card: capa, título, subtítulo e o menu `…` (Play para faixa, Go to
//! para o que tem rota) — o clique abre a rota. O card de vídeo não
//! tem rota nem menu (tocar vídeo é F8: sem botão).
//!
//! Capas só nos tamanhos válidos do TIDAL (recon §6): álbum/faixa/vídeo
//! 320, artista 320, playlist quadrada 320, promo 550x400 (único), mix
//! é URL pronta.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, px,
};
use tidalgpui_model as model;

use crate::player::Player;
use crate::router::{self, Route, Router};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Largura do card (TidalFast `CARD_WIDTH`).
pub(crate) const CARD_WIDTH: f32 = 204.0;
/// Gap entre os cards.
pub(crate) const CARD_GAP: f32 = 16.0;

/// Título do card: 14/22 w500.
const CARD_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Subtítulo do card: 12/18 w400.
const CARD_SUBTITLE: typography::TextStyle = typography::PARAGRAPH_10;

/// O que um card mostra e para onde leva.
pub(crate) struct CardView {
    pub cover: Option<String>,
    pub round: bool,
    pub title: String,
    pub subtitle: String,
    pub route: Option<Route>,
    pub play: Option<model::TrackId>,
}

/// O card de um álbum (capa 320, clique → a rota do álbum).
pub(crate) fn album_card(album: &model::Album) -> CardView {
    CardView {
        cover: album.cover.as_ref().map(cover_url),
        round: false,
        title: album.title.clone(),
        subtitle: artists_names(&album.artists),
        route: Some(Route::Album(album.id)),
        play: None,
    }
}

/// O card de um artista (capa redonda 320, clique → a rota do artista).
pub(crate) fn artist_card(artist: &model::Artist) -> CardView {
    CardView {
        cover: artist.picture.as_ref().map(cover_url),
        round: true,
        title: artist.name.clone(),
        subtitle: "Artist".into(),
        route: Some(Route::Artist(artist.id)),
        play: None,
    }
}

/// O card de uma playlist (capa quadrada 320, clique → a rota dela).
pub(crate) fn playlist_card(playlist: &model::Playlist) -> CardView {
    CardView {
        cover: playlist
            .square_image
            .as_ref()
            .or(playlist.image.as_ref())
            .map(cover_url),
        round: false,
        title: playlist.title.clone(),
        subtitle: playlist
            .creator_name
            .clone()
            .unwrap_or_else(|| "Playlist".into()),
        route: Some(Route::Playlist(playlist.id.clone())),
        play: None,
    }
}

/// O card de um mix (a imagem é URL pronta), clique → a rota do mix.
pub(crate) fn mix_card(mix: &model::Mix) -> CardView {
    CardView {
        cover: mix.image_url.clone(),
        round: false,
        title: mix.title.clone(),
        subtitle: mix.subtitle.clone().unwrap_or_default(),
        route: Some(Route::Mix(mix.id.clone())),
        play: None,
    }
}

/// O card de um vídeo: sem rota e sem menu — tocar vídeo é F8, sem
/// botão; o card só mostra.
pub(crate) fn video_card(video: &model::Video) -> CardView {
    CardView {
        cover: video.cover.as_ref().map(cover_url),
        round: false,
        title: video.title.clone(),
        subtitle: artists_names(&video.artists),
        route: None,
        play: None,
    }
}

/// O card de um item da shelf, ou `None` (desconhecido: some).
pub(crate) fn describe(item: &model::ShelfItem) -> Option<CardView> {
    match item {
        model::ShelfItem::Track(track) => Some(CardView {
            cover: track
                .album
                .as_ref()
                .and_then(|album| album.cover.as_ref())
                .map(cover_url),
            round: false,
            title: track.title.clone(),
            subtitle: artists_names(&track.artists),
            route: track.album.as_ref().map(|album| Route::Album(album.id)),
            play: Some(track.id),
        }),
        model::ShelfItem::Album(album) => Some(album_card(album)),
        model::ShelfItem::Artist(artist) => Some(artist_card(artist)),
        model::ShelfItem::Playlist(playlist) => Some(playlist_card(playlist)),
        model::ShelfItem::Mix(mix) => Some(mix_card(mix)),
        model::ShelfItem::Video(video) => Some(video_card(video)),
        model::ShelfItem::Promo { title, image, path } => Some(CardView {
            // Promo só serve 550x400 (único tamanho válido).
            cover: image.as_ref().map(|image| image.url(550, 400)),
            round: false,
            title: title.clone().unwrap_or_default(),
            subtitle: String::new(),
            route: path.as_deref().and_then(promo_route),
            play: None,
        }),
        model::ShelfItem::Shortcut { title, image, path } => Some(CardView {
            cover: image.as_ref().map(cover_url),
            round: path.starts_with("tidal:artist:"),
            title: title.clone(),
            subtitle: String::new(),
            route: router::parse_tidal_uri(path),
            play: None,
        }),
        model::ShelfItem::Unknown => None,
    }
}

/// Para onde uma promoção leva: uri do app → rota; caminho de página →
/// a página da shelf; URL web fica de fora (sem navegador no app).
pub(crate) fn promo_route(path: &str) -> Option<Route> {
    if path.starts_with("tidal:") {
        router::parse_tidal_uri(path)
    } else if path.starts_with("pages/") || path.starts_with("v2/") {
        Some(Route::Shelf {
            title: String::new(),
            path: path.to_string(),
        })
    } else {
        None
    }
}

/// Nomes dos artistas, separados por vírgula.
pub(crate) fn artists_names(artists: &[model::ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A URL da capa nos tamanhos válidos do TIDAL (recon §6): 320 serve
/// álbum, faixa (capa do álbum), vídeo, artista e playlist quadrada.
pub(crate) fn cover_url(image: &model::Image) -> String {
    image.url(320, 320)
}

/// O elemento da capa: `img()` com a URL, ou o placeholder.
pub(crate) fn cover_image(
    cover: &Option<String>,
    size: f32,
    round: bool,
    tidal: &Palette,
) -> AnyElement {
    let corner = if round {
        px(radius::FULL)
    } else {
        px(radius::EXTRA_SMALL)
    };
    match cover {
        Some(url) => img(url.clone())
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .rounded(corner)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .rounded(corner)
            .bg(tidal.image_placeholder)
            .into_any_element(),
    }
}

/// Um card: capa, título, subtítulo e o menu `…` (Play para faixa, Go
/// to para o que tem rota — sem nenhum dos dois, sem menu). O clique
/// abre a rota.
pub(crate) fn card_element(
    id: &str,
    card: &CardView,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let has_menu = card.play.is_some() || card.route.is_some();
    let mut el = v_flex()
        .id(id.to_string())
        .test_support()
        .w(px(CARD_WIDTH))
        .flex_shrink_0()
        .gap(px(space::SCALE[1]))
        .child(cover_image(&card.cover, CARD_WIDTH, card.round, tidal))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    with_text_style(div().child(card.title.clone()), CARD_TITLE)
                        .text_color(tidal.text_10)
                        .overflow_hidden()
                        .text_ellipsis(),
                )
                .when(has_menu, |row| {
                    row.child(card_menu(id, card, router, player, tidal))
                }),
        )
        .child(
            with_text_style(div().child(card.subtitle.clone()), CARD_SUBTITLE)
                .text_color(tidal.text_30)
                .overflow_hidden()
                .text_ellipsis(),
        );
    if let Some(route) = &card.route {
        let router = router.clone();
        let route = route.clone();
        el = el
            .cursor_pointer()
            .on_click(move |_, _, cx| router.update(cx, |r, cx| r.open(route.clone(), cx)));
    }
    el.into_any_element()
}

/// O menu `…` do card: Play (faixa) e/ou Go to (rota).
fn card_menu(
    id: &str,
    card: &CardView,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let mut menu = Popover::new(format!("{id}-menu")).trigger(
        Button::new(format!("{id}-menu-button"))
            .ghost()
            .icon(
                Icon::new(IconName::Ellipsis)
                    .with_size(px(16.0))
                    .text_color(tidal.text_30),
            )
            .h(px(28.0))
            .w(px(28.0))
            .p_0()
            .rounded_full(),
    );
    let player = player.clone();
    let router = router.clone();
    let play = card.play;
    let go_to = card.route.clone();
    let menu_id = id.to_string();
    menu = menu.content(move |_, _, _| {
        let mut column = v_flex().w(px(160.0));
        if let Some(track_id) = play {
            let player = player.clone();
            column = column.child(
                Button::new(format!("{menu_id}-play"))
                    .ghost()
                    .label("Play")
                    .w_full()
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| player.play_ids(&[track_id], cx))
                    }),
            );
        }
        if let Some(route) = &go_to {
            let router = router.clone();
            let route = route.clone();
            column = column.child(
                Button::new(format!("{menu_id}-go-to"))
                    .ghost()
                    .label("Go to")
                    .w_full()
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(route.clone(), cx))
                    }),
            );
        }
        column
    });
    menu.into_any_element()
}

/// Uma shelf como seção de cards: cabeçalho (título + "View all") e a
/// linha rolável de cards. Shelf vazia com `more` (preguiçosa) vira
/// esqueleto; vazia sem `more` não aparece. O `prefix` identifica a
/// página nos ids (a Home usa `"home"`, a shelf `"shelf-page"`).
pub(crate) fn shelf_section(
    prefix: &str,
    index: usize,
    shelf: &model::Shelf,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> Option<AnyElement> {
    let slug = slugify(shelf.title.as_deref().unwrap_or("untitled"));
    if shelf.items.is_empty() {
        return shelf
            .more
            .is_some()
            .then(|| skeleton_row(prefix, &format!("lazy-{index}-{slug}"), tidal));
    }
    let mut header = h_flex()
        .id(format!("{prefix}-shelf-{index}-{slug}"))
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            with_text_style(
                div().child(shelf.title.clone().unwrap_or_default()),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        );
    if let Some(more) = &shelf.more {
        let router = router.clone();
        let title = shelf.title.clone().unwrap_or_default();
        let path = more.clone();
        header = header.child(
            Button::new(format!("view-all-{index}-{slug}"))
                .ghost()
                .label("View all")
                .on_click(move |_, _, cx| {
                    router.update(cx, |router, cx| {
                        router.open(
                            Route::Shelf {
                                title: title.clone(),
                                path: path.clone(),
                            },
                            cx,
                        )
                    })
                }),
        );
    }
    let cards: Vec<AnyElement> = shelf
        .items
        .iter()
        .enumerate()
        .filter_map(|(card_index, card)| {
            describe(&card.item).map(|info| {
                card_element(
                    &format!("card-{slug}-{card_index}"),
                    &info,
                    router,
                    player,
                    tidal,
                )
            })
        })
        .collect();
    let row = h_flex()
        .id(format!("{prefix}-shelf-cards-{index}-{slug}"))
        .w_full()
        .gap(px(CARD_GAP))
        .overflow_x_scrollbar()
        .children(cards);
    Some(
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(header)
            .child(row)
            .into_any_element(),
    )
}

/// Uma linha rolável de cards (a fileira de similares do artista, as
/// seções da busca): os ids dos cards saem de `id` dado.
pub(crate) fn card_row(
    id: &str,
    cards: &[CardView],
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    h_flex()
        .id(id.to_string())
        .test_support()
        .w_full()
        .gap(px(CARD_GAP))
        .overflow_x_scrollbar()
        .children(cards_row_elements(id, cards, router, player, tidal))
        .into_any_element()
}

/// Uma grade de cards que quebra linha (a discografia do artista, os
/// grids da Coleção, os "Top artists" da Home).
pub(crate) fn card_grid(
    id: &str,
    cards: &[CardView],
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    h_flex()
        .id(id.to_string())
        .test_support()
        .w_full()
        .flex_wrap()
        .gap(px(CARD_GAP))
        .children(cards_row_elements(id, cards, router, player, tidal))
        .into_any_element()
}

/// Os cards de `id` dado, numerados — o corpo da fileira e da grade.
fn cards_row_elements(
    id: &str,
    cards: &[CardView],
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> Vec<AnyElement> {
    cards
        .iter()
        .enumerate()
        .map(|(index, card)| {
            card_element(&format!("{id}-card-{index}"), card, router, player, tidal)
        })
        .collect()
}

/// Uma fileira esqueleto (título + cards) com o id da página dado —
/// `{prefix}-skeleton-{id}`.
pub(crate) fn skeleton_row(prefix: &str, id: &str, tidal: &Palette) -> AnyElement {
    v_flex()
        .id(format!("{prefix}-skeleton-{id}"))
        .test_support()
        .w_full()
        .gap(px(space::SCALE[3]))
        .child(
            div()
                .w(px(220.0))
                .h(px(20.0))
                .rounded_full()
                .bg(tidal.surface_10),
        )
        .child(
            h_flex()
                .w_full()
                .gap(px(CARD_GAP))
                .children((0..5).map(|_| {
                    div()
                        .w(px(CARD_WIDTH))
                        .h(px(CARD_WIDTH))
                        .flex_shrink_0()
                        .rounded(px(radius::EXTRA_SMALL))
                        .bg(tidal.surface_10)
                })),
        )
        .into_any_element()
}

/// O id de uma shelf no teste: índice + slug do título.
pub(crate) fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "untitled".into()
    } else {
        slug
    }
}
