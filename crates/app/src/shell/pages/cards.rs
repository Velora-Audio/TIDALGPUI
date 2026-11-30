//! Os cards compartilhados (T10/T12): o card de uma shelf da Home é o
//! mesmo dos carrosséis do artista, das seções de resultados da busca e
//! da página da shelf. A fileira de cards (com "View all") serve a Home,
//! a shelf e o artista; a grade cheia e virtualizada de cada seção do
//! artista mora na página dela. Os grids da Coleção têm o card de 232 deles
//! ([`collection_card`]), com o play no hover ([`ContextPlay`], o mesmo das
//! linhas da sidebar).
//!
//! O card: capa, título, subtítulo e o menu `…` (Play para faixa e vídeo,
//! Go to para o que tem rota — sem nenhum dos dois, sem menu). O clique
//! abre a rota.
//!
//! Capas só nos tamanhos válidos do TIDAL (recon §6): álbum/faixa/vídeo
//! 320, artista 320, playlist quadrada 320, promo 550x400 (único), mix
//! é URL pronta.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui_kit::base::{InteractiveElementExt as _, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, StyledImage, div, img, linear_color_stop,
    linear_gradient, point, px, relative, size,
};
use tidalgpui_library::CollectionRef;
use tidalgpui_model as model;

use super::explore;
use super::grid::page_grid;
use crate::downloads;
use crate::messages;
use crate::shell::skeleton;
use crate::shell::track_menu::{self, TrackMenu};

use crate::player::{PlayContext, Player};
use crate::router::{self, Route, Router};
use crate::shell::item_menu::{self, ItemMenu, Subject};
use crate::shell::{icon, with_text_style};
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Largura do card (TidalFast `CARD_WIDTH`).
pub(crate) const CARD_WIDTH: f32 = 204.0;
/// Gap entre os cards.
pub(crate) const CARD_GAP: f32 = 16.0;
/// A largura mínima de um card (TidalFast `CARD_MIN_WIDTH`).
pub(crate) const CARD_MIN_WIDTH: f32 = 170.0;

/// Quantas colunas cabem em `width` e a largura de cada card: tantas
/// quantas couberem com 170 de mínimo e 16 de vão (8 de 173.5 em 1500, 5
/// de 204.2 em 1085, 5 de 187.2 em 1000, 1 de 330 em 330 e 1 de 200 em
/// 200). A fileira fixa de hoje ainda não mede a largura (só os testes a
/// usam); o layout com a medida a consome.
#[allow(dead_code)]
pub(crate) fn card_columns(width: f32) -> (usize, f32) {
    let columns = (((width + CARD_GAP) / (CARD_MIN_WIDTH + CARD_GAP)).floor() as usize).max(1);
    let card =
        ((width - CARD_GAP * (columns - 1) as f32) / columns as f32).max(CARD_MIN_WIDTH.min(width));
    (columns, card)
}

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

/// O play de um contexto sobre uma capa (as linhas da sidebar e os cards da
/// Coleção) e no duplo clique.
#[derive(Clone)]
pub(crate) struct ContextPlay {
    player: Entity<Player>,
    context: PlayContext,
    /// Uma faixa sozinha no lugar do contexto.
    track: Option<model::TrackId>,
    name: String,
    /// O contexto da barra já é este: o botão pausa e retoma.
    pub current: bool,
    /// E está saindo som.
    pub playing: bool,
}

impl ContextPlay {
    pub fn new(player: &Entity<Player>, context: PlayContext, name: String, cx: &App) -> Self {
        let bar = player.read(cx);
        let current = match &context {
            // Uma vista das curtidas toca como lista, com o nome delas.
            PlayContext::Liked if bar.context_uri().starts_with("list:") => {
                bar.playing_from_name() == Some(name.as_str())
            }
            context => bar.context_uri() == context.uri(&[]),
        };
        Self {
            player: player.clone(),
            context,
            track: None,
            name,
            current,
            playing: current && bar.is_playing(),
        }
    }

    /// O play de uma faixa sozinha.
    pub fn track(player: &Entity<Player>, id: model::TrackId, name: String, cx: &App) -> Self {
        let bar = player.read(cx);
        let current = bar.current_track() == Some(id);
        Self {
            player: player.clone(),
            context: PlayContext::List,
            track: Some(id),
            name,
            current,
            playing: current && bar.is_playing(),
        }
    }

    /// As curtidas.
    pub fn liked(player: &Entity<Player>, cx: &App) -> Self {
        Self::new(
            player,
            PlayContext::Liked,
            messages::LIKED_SONGS.text().into(),
            cx,
        )
    }

    pub fn start(&self, cx: &mut App) {
        self.player.update(cx, |player, cx| match self.track {
            // Sem rede e sem cópia a faixa não toca.
            Some(id) if player.unplayable_offline(id, cx) => {}
            Some(id) => player.play_ids(&[id], cx),
            None => player.play_whole_context(self.context.clone(), self.name.clone(), cx),
        });
    }

    /// O véu com o play, que aparece com o ponteiro no grupo `group`.
    pub fn overlay(self, id: String, group: &str, size: f32) -> AnyElement {
        let glyph = self.glyph();
        let accent = media::accent();
        div()
            .id(id)
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(media::scrim(204.0 / 255.0))
            .text_color(media::ink())
            .hover(move |style| style.text_color(accent))
            .invisible()
            .group_hover(group.to_string(), |style| style.visible())
            .on_click(move |event, _, cx| self.pressed(event, cx))
            .child(icon(glyph, (size * 0.34).clamp(12.0, 26.0)))
            .into_any_element()
    }

    /// O botão redondo de 40 dos cards, que aparece com o ponteiro no grupo
    /// `group`; quem chama o posiciona.
    fn button(self, id: String, group: &str) -> impl IntoElement + Styled {
        div()
            .id(id)
            .test_support()
            .absolute()
            .size(px(40.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(media::ink())
            .text_color(media::black())
            .hover(|style| style.bg(media::button_hover()))
            .invisible()
            .group_hover(group.to_string(), |style| style.visible())
            .child(icon(self.glyph(), 16.0))
            .on_click(move |event, _, cx| self.pressed(event, cx))
    }

    fn glyph(&self) -> &'static str {
        if self.playing {
            "pause-filled"
        } else {
            "play-filled"
        }
    }

    /// O clique no play: pausa e retoma o que já é o contexto da barra,
    /// senão toca. Não chega a quem está por baixo.
    fn pressed(&self, event: &ClickEvent, cx: &mut App) {
        cx.stop_propagation();
        // O segundo clique de um duplo não toca de novo.
        if event.click_count() > 1 {
            return;
        }
        if self.current {
            self.player.update(cx, |player, cx| player.toggle(cx));
        } else {
            self.start(cx);
        }
    }
}

/// Largura do card da Coleção.
pub(crate) const COLLECTION_CARD_WIDTH: f32 = 232.0;

/// Título e subtítulo dos cards da Coleção: 14/20 w600.
const COLLECTION_LINE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A linha em maiúsculas: 10/16 w600.
const COLLECTION_META: typography::TextStyle = typography::TextStyle {
    size: 10.0,
    line_height: 16.0,
    weight: 600,
    uppercase: true,
    letter_spacing: 1.2,
};

/// Um card da Coleção.
pub(crate) struct CollectionCard {
    pub cover: Option<String>,
    /// Retrato redondo, com o nome centrado (artistas).
    pub round: bool,
    pub title: String,
    pub subtitle: String,
    /// Quantas linhas o subtítulo pode ocupar.
    pub subtitle_lines: usize,
    /// A linha em maiúsculas embaixo (ano, número de faixas).
    pub meta: String,
    pub explicit: bool,
    /// A altura da área de texto sob a capa.
    pub text_height: f32,
    pub route: Route,
    pub play: PlayContext,
    /// O menu do item (`…` e clique direito).
    pub subject: Option<Subject>,
    /// O que o card tem além de um item de catálogo.
    pub extra: Option<CardExtra>,
}

/// O que um card da Coleção pode ser além de um item.
#[derive(Clone)]
pub(crate) enum CardExtra {
    /// Uma faixa: o clique toca em vez de abrir, e o menu é o de faixa.
    Track(Box<model::Track>),
    /// Uma coleção baixada: o clique direito oferece "Remove download".
    Download(CollectionRef),
}

/// O card de 232 da Coleção: a capa que escurece e mostra o play com o
/// ponteiro no card e as linhas sob ela; o clique abre a rota.
pub(crate) fn collection_card(
    id: &str,
    card: &CollectionCard,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let width = COLLECTION_CARD_WIDTH;
    let track = match &card.extra {
        Some(CardExtra::Track(track)) => Some(track.as_ref()),
        _ => None,
    };
    let play = match track {
        Some(track) => ContextPlay::track(player, track.id, card.title.clone(), cx),
        None => ContextPlay::new(player, card.play.clone(), card.title.clone(), cx),
    };
    let greyed = track.is_some_and(|track| player.read(cx).row_greyed(track, cx));
    let on_card = track.is_some().then(|| play.clone());
    let corner = if card.round { width / 2.0 } else { 3.0 };
    let cover = match &card.cover {
        Some(url) => img(url.clone())
            .size(px(width))
            .rounded(px(corner))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size(px(width))
            .rounded(px(corner))
            .bg(tidal.image_placeholder)
            .into_any_element(),
    };
    let secondary = tidal.text_secondary;
    let title_id = format!("{id}-title");
    let item = card
        .subject
        .clone()
        .map(|subject| ItemMenu::new(subject, player, router));
    let router = router.clone();
    let route = card.route.clone();
    let line = |text: String| with_text_style(div().w_full().child(text), COLLECTION_LINE);
    v_flex()
        .id(id.to_string())
        .group(id.to_string())
        .w(px(width))
        .h(px(width + card.text_height))
        .flex_shrink_0()
        .cursor_pointer()
        .when(card.round, |el| el.text_center())
        .when(greyed, |el| el.opacity(0.5))
        .on_click(move |event, _, cx| match &on_card {
            Some(play) => play.pressed(event, cx),
            None => router.update(cx, |router, cx| router.open(route.clone(), cx)),
        })
        .child(
            div()
                .relative()
                .size(px(width))
                .child(cover)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(corner))
                        .invisible()
                        .group_hover(id.to_string(), |style| style.visible())
                        .map(|shade| {
                            if card.round {
                                shade.bg(media::scrim(70.0 / 255.0))
                            } else {
                                shade.bg(linear_gradient(
                                    180.0,
                                    linear_color_stop(media::scrim(0.0), 0.0),
                                    linear_color_stop(media::scrim(166.0 / 255.0), 1.0),
                                ))
                            }
                        }),
                )
                .child({
                    // No canto de baixo; no retrato redondo, no centro.
                    let (left, top) = if card.round {
                        ((width - 40.0) / 2.0, (width - 40.0) / 2.0)
                    } else {
                        (16.0, width - 16.0 - 40.0)
                    };
                    play.button(format!("{id}-play"), id)
                        .left(px(left))
                        .top(px(top))
                })
                .children(item.map(|menu| {
                    // No canto de baixo à direita; no retrato redondo, sob
                    // o play.
                    let (left, top) = if card.round {
                        ((width - 28.0) / 2.0, (width - 40.0) / 2.0 + 48.0)
                    } else {
                        (width - 12.0 - 28.0, width - 16.0 - 34.0)
                    };
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .invisible()
                        .group_hover(id.to_string(), |style| style.visible())
                        .child(item_menu::more_button(
                            more_trigger(format!("{id}-menu-button"), tidal, media::ink()),
                            menu,
                        ))
                })),
        )
        .child(
            h_flex()
                .w_full()
                .mt(px(14.0))
                .gap(px(space::SCALE[1]))
                .child(
                    line(card.title.clone())
                        .id(title_id)
                        .aria_label(card.title.clone())
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(tidal.text_10),
                )
                .when(card.explicit, |row| {
                    row.child(icon("square-e", 14.0).text_color(secondary))
                }),
        )
        .when(!card.subtitle.is_empty(), |el| {
            el.child(
                line(card.subtitle.clone())
                    .mt(px(1.0))
                    .line_clamp(card.subtitle_lines)
                    .text_ellipsis()
                    .text_color(secondary),
            )
        })
        .when(!card.meta.is_empty(), |el| {
            el.child(
                with_text_style(div().child(card.meta.to_uppercase()), COLLECTION_META)
                    .mt(px(2.0))
                    .text_color(secondary),
            )
        })
        .test_support()
}

/// Os cards da Coleção em grid que quebra linha e monta só o que está à
/// vista: os ids são `{id}-card-{i}`.
pub(crate) fn collection_grid(
    id: &str,
    cards: Vec<CollectionCard>,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let height = cards
        .iter()
        .map(|card| card.text_height)
        .fold(0.0, f32::max)
        + COLLECTION_CARD_WIDTH;
    let count = cards.len();
    let (prefix, router, player, tidal) = (
        id.to_string(),
        router.clone(),
        player.clone(),
        tidal.clone(),
    );
    let grid = page_grid(
        format!("{id}-grid"),
        count,
        size(px(COLLECTION_CARD_WIDTH), px(height)),
        px(CARD_GAP),
        move |index, _, cx| {
            let card_id = format!("{prefix}-card-{index}");
            grid_card(&card_id, &cards[index], &router, &player, &tidal, cx)
        },
    );
    div()
        .id(id.to_string())
        .test_support()
        .w_full()
        .child(grid)
        .into_any_element()
}

/// O card da Coleção com o menu do clique direito dele.
pub(crate) fn grid_card(
    id: &str,
    card: &CollectionCard,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> AnyElement {
    let element = collection_card(id, card, router, player, tidal, cx);
    match (&card.extra, &card.subject) {
        (Some(CardExtra::Track(track)), _) => track_menu::on_right_click(
            element,
            TrackMenu {
                track: (**track).clone(),
                queue_row: None,
                player: player.clone(),
                router: router.clone(),
                offer_block: false,
                playlist_row: None,
            },
        )
        .into_any_element(),
        (Some(CardExtra::Download(collection)), _) => {
            let collection = collection.clone();
            element
                .context_menu(move |menu, _, _| {
                    let collection = collection.clone();
                    menu.item(
                        PopupMenuItem::new(messages::REMOVE_DOWNLOAD.text()).on_click(
                            move |_, _, cx| {
                                if let Some(downloads) = downloads::shared(cx) {
                                    downloads.update(cx, |downloads, cx| {
                                        downloads.remove_collection(collection.clone(), cx)
                                    });
                                }
                            },
                        ),
                    )
                })
                .into_any_element()
        }
        (None, Some(subject)) => {
            item_menu::on_right_click(element, ItemMenu::new(subject.clone(), player, router))
                .into_any_element()
        }
        (None, None) => element.into_any_element(),
    }
}

/// O que um card mostra e para onde leva.
pub(crate) struct CardView {
    pub cover: Option<String>,
    pub round: bool,
    pub title: String,
    pub subtitle: String,
    pub route: Option<Route>,
    pub play: Option<model::TrackId>,
    /// O vídeo que o play do card toca (F8): `Some` só no card de vídeo.
    pub video: Option<model::Video>,
    /// O menu do item (álbum, playlist, artista, mix).
    pub subject: Option<Subject>,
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
        video: None,
        subject: Some(Subject::album(album)),
    }
}

/// O card de um artista (capa redonda 320, clique → a rota do artista).
pub(crate) fn artist_card(artist: &model::Artist) -> CardView {
    CardView {
        cover: artist.picture.as_ref().map(cover_url),
        round: true,
        title: artist.name.clone(),
        subtitle: messages::ARTIST.text().into(),
        route: Some(Route::Artist(artist.id)),
        play: None,
        video: None,
        subject: Some(Subject::artist(artist)),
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
            .unwrap_or_else(|| messages::PLAYLIST.text().into()),
        route: Some(Route::Playlist(playlist.id.clone())),
        play: None,
        video: None,
        subject: Some(Subject::playlist(playlist)),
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
        video: None,
        subject: Some(Subject::mix(mix)),
    }
}

/// O card de um vídeo (F8): abre a tela de vídeo e toca por ela — o
/// play marca o vídeo corrente no player (streaming, sem offline).
pub(crate) fn video_card(video: &model::Video) -> CardView {
    CardView {
        cover: video.cover.as_ref().map(cover_url),
        round: false,
        title: video.title.clone(),
        subtitle: artists_names(&video.artists),
        route: Some(Route::Video(video.id)),
        play: None,
        video: Some(video.clone()),
        subject: None,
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
            video: None,
            subject: None,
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
            video: None,
            subject: None,
        }),
        model::ShelfItem::Shortcut { title, image, path } => Some(CardView {
            cover: image.as_ref().map(cover_url),
            round: path.starts_with("tidal:artist:"),
            title: title.clone(),
            subtitle: String::new(),
            route: router::parse_tidal_uri(path),
            play: None,
            video: None,
            subject: None,
        }),
        // Links são pílulas e grade da página (`explore`), nunca cards.
        model::ShelfItem::PageLink { .. } | model::ShelfItem::Unknown => None,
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

/// A capa grande de um cabeçalho: `size` onde cabe, e nunca mais que 45% da
/// coluna, para o texto ao lado sobreviver a uma página estreita.
pub(crate) fn hero_image(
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
    let art = match cover {
        Some(url) => img(url.clone())
            .size_full()
            .rounded(corner)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size_full()
            .rounded(corner)
            .bg(tidal.image_placeholder)
            .into_any_element(),
    };
    div()
        .w(px(size))
        .max_w(relative(0.45))
        .aspect_square()
        .flex_shrink_0()
        .child(art)
        .into_any_element()
}

/// Um card: capa, título, subtítulo e o menu `…` (Play para faixa e
/// vídeo, Go to para o que tem rota — sem nenhum dos dois, sem menu). O
/// clique abre a rota.
pub(crate) fn card_element(
    id: &str,
    card: &CardView,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let has_menu = card.play.is_some() || card.route.is_some() || card.video.is_some();
    let item = card
        .subject
        .clone()
        .map(|subject| ItemMenu::new(subject, player, router));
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
                    row.child(match &item {
                        Some(menu) => item_menu::more_button(
                            more_trigger(format!("{id}-menu-button"), tidal, tidal.text_30),
                            menu.clone(),
                        ),
                        None => card_menu(id, card, router, player, tidal),
                    })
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
    match item {
        Some(menu) => item_menu::on_right_click(el, menu).into_any_element(),
        None => el.into_any_element(),
    }
}

/// O botão `…` dos cards: ghost 28×28, redondo.
fn more_trigger(id: String, tidal: &Palette, color: gpui_kit::Hsla) -> Button {
    let _ = tidal;
    Button::new(id)
        .ghost()
        .icon(
            Icon::new(IconName::Ellipsis)
                .with_size(px(16.0))
                .text_color(color),
        )
        .h(px(28.0))
        .w(px(28.0))
        .p_0()
        .rounded_full()
}

/// O menu `…` do card: Play (faixa ou vídeo) e/ou Go to (rota).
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
    let video = card.video.clone();
    let go_to = card.route.clone();
    let menu_id = id.to_string();
    menu = menu.content(move |_, _, _| {
        let mut column = v_flex().w(px(160.0));
        if let Some(track_id) = play {
            let player = player.clone();
            column = column.child(
                Button::new(format!("{menu_id}-play"))
                    .ghost()
                    .label(messages::PLAY.text())
                    .w_full()
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| player.play_ids(&[track_id], cx))
                    }),
            );
        }
        if let Some(video) = video.clone() {
            let player = player.clone();
            let router = router.clone();
            column = column.child(
                Button::new(format!("{menu_id}-play-video"))
                    .ghost()
                    .label(messages::PLAY.text())
                    .w_full()
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| player.play_video(&video, cx));
                        router.update(cx, |router, cx| router.open(Route::Video(video.id), cx));
                    }),
            );
        }
        if let Some(route) = &go_to {
            let router = router.clone();
            let route = route.clone();
            column = column.child(
                Button::new(format!("{menu_id}-go-to"))
                    .ghost()
                    .label(messages::GO_TO.text())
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
/// página nos ids (a Home usa `"home"`, a shelf `"shelf-page"`). O "View
/// all" abre a página de dados do `more` da shelf.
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
    let view_all = shelf.more.clone().map(|path| {
        let title = shelf.title.clone().unwrap_or_default();
        Route::Shelf { title, path }
    });
    shelf_section_with_route(prefix, index, shelf, view_all, router, player, tidal)
}

/// Uma shelf como seção de cards com o "View all" dado (T23): o mesmo
/// corpo da [`shelf_section`], mas o destino do "View all" é a rota da
/// seção (a página do artista abre as suas `Route::ArtistSection`).
/// `None` esconde o "View all"; seção vazia não aparece (sem `more`
/// preguiçoso aqui: as seções do artista já vêm preenchidas).
pub(crate) fn shelf_section_with_route(
    prefix: &str,
    index: usize,
    data: &model::Shelf,
    view_all: Option<Route>,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> Option<AnyElement> {
    // Pílulas e grades de links são das páginas de módulos (`explore`).
    if matches!(
        data.layout,
        model::ShelfLayout::Pills | model::ShelfLayout::Links
    ) {
        return None;
    }
    let slug = slugify(data.title.as_deref().unwrap_or("untitled"));
    if data.items.is_empty() {
        return None;
    }
    let cards: Vec<AnyElement> = data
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
    Some(self::shelf(
        prefix,
        index,
        &slug,
        data.title.clone().unwrap_or_default(),
        None,
        cards,
        view_all,
        router,
        tidal,
    ))
}

/// Uma shelf (T20): o cabeçalho com o título, a capa de 32 (a T26 a
/// preenche — `None` por ora), as setas `‹`/`›` e o "Ver tudo"; abaixo, a
/// fileira rolada de lado (a roda vertical passa direto para a página).
/// As setas e o "Ver tudo" só aparecem quando a fileira passa da coluna
/// (`max_offset > 1.0`, medido depois do layout): sem o véu antigo sobre
/// os cards. Os ids saem de `prefix`, `index` e `slug` como na
/// [`shelf_section`] (o cabeçalho `{prefix}-shelf-{index}-{slug}`, a
/// fileira `{prefix}-shelf-cards-{index}-{slug}` e o "Ver tudo"
/// `view-all-{index}-{slug}`); os cards chegam prontos, com os ids
/// `card-{slug}-{i}` de quem chama.
#[allow(clippy::too_many_arguments)]
pub(crate) fn shelf(
    prefix: &str,
    index: usize,
    slug: &str,
    title: String,
    header_cover: Option<String>,
    cards: Vec<AnyElement>,
    view_all: Option<Route>,
    router: &Entity<Router>,
    tidal: &Palette,
) -> AnyElement {
    let header_id = format!("{prefix}-shelf-{index}-{slug}");
    let row_id = format!("{prefix}-shelf-cards-{index}-{slug}");
    let view_all_id = format!("view-all-{index}-{slug}");
    let handle = ROWS.with(|rows| rows.borrow_mut().entry(row_id.clone()).or_default().clone());
    let shown = explore::arrows(&handle);
    let overflow = f32::from(handle.max_offset().x) > 1.0;
    let watched = handle.clone();
    // À direita do título: as setas e o "Ver tudo" — só quando a fileira
    // passa da coluna.
    let mut trailing = h_flex().items_center().gap(px(space::SCALE[2]));
    for (back, visible) in [(true, shown.0), (false, shown.1)] {
        if overflow && visible {
            trailing = trailing.child(header_arrow(&row_id, back, &handle, tidal));
        }
    }
    if let Some(route) = overflow.then_some(view_all).flatten() {
        let router = router.clone();
        trailing = trailing.child(
            Button::new(view_all_id)
                .ghost()
                .label(messages::VIEW_ALL.text())
                .on_click(move |_, _, cx| {
                    router.update(cx, |router, cx| router.open(route.clone(), cx))
                }),
        );
    }
    let header = h_flex()
        .id(header_id)
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .items_center()
                .gap(px(space::SCALE[2]))
                .when_some(header_cover, |row, cover| {
                    row.child(cover_image(&Some(cover), 32.0, false, tidal))
                })
                .child(
                    with_text_style(div().child(title), typography::HEADING_20)
                        .text_color(tidal.text_10),
                ),
        )
        .child(trailing);
    let row = h_flex()
        .id(row_id)
        .w_full()
        .gap(px(CARD_GAP))
        .overflow_x_scroll()
        .lock_scroll_axis()
        .track_scroll(&handle)
        .children(cards)
        .test_support();
    div()
        // As medidas da rolagem só existem depois do layout: se mudam o
        // que o cabeçalho mostra, a tela se redesenha.
        .on_children_prepainted(move |_, window, cx| {
            let now = explore::arrows(&watched);
            let now_overflow = f32::from(watched.max_offset().x) > 1.0;
            if now != shown || now_overflow != overflow {
                window.defer(cx, |window, _| window.refresh());
            }
        })
        .relative()
        .w_full()
        .child(
            v_flex()
                .w_full()
                .gap(px(space::SCALE[3]))
                .child(header)
                .child(row),
        )
        .into_any_element()
}

/// A seta do cabeçalho de uma shelf: o círculo de 24 que pagina a fileira
/// `id` (o mesmo passo da seta antiga sobre os cards); o id é
/// `{id}-previous` ou `{id}-next`.
fn header_arrow(id: &str, back: bool, handle: &ScrollHandle, tidal: &Palette) -> AnyElement {
    let (name, label, glyph) = if back {
        ("previous", messages::PREVIOUS.text(), IconName::ChevronLeft)
    } else {
        ("next", messages::NEXT.text(), IconName::ChevronRight)
    };
    let handle = handle.clone();
    div()
        .id(format!("{id}-{name}"))
        .aria_label(label)
        // O clique na seta não chega ao card debaixo dela.
        .occlude()
        .flex()
        .size(px(24.0))
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .text_color(tidal.text_10)
        .hover(|style| style.bg(tidal.surface_10))
        .child(Icon::new(glyph).with_size(px(16.0)))
        .on_click(move |_, window, _| {
            let page = (f32::from(handle.bounds().size.width) * 0.8).max(200.0);
            let at = -f32::from(handle.offset().x);
            let end = f32::from(handle.max_offset().x);
            let target = (at + if back { -page } else { page }).clamp(0.0, end);
            handle.set_offset(point(px(-target), handle.offset().y));
            window.refresh();
        })
        .test_support()
        .into_any_element()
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
    paged_row(
        id,
        cards_row_elements(id, cards, router, player, tidal),
        tidal,
        false,
    )
}

thread_local! {
    /// A rolagem de cada fileira, pelo id: sobrevive aos redesenhos para as
    /// setas saberem onde a fileira está.
    static ROWS: RefCell<HashMap<String, ScrollHandle>> = RefCell::default();
}

/// Uma fileira de cards rolada de lado sem barra: as setas a paginam e a
/// roda vertical passa direto para a página (`lock_scroll_axis`).
/// `marked` expõe a fileira aos testes (as seções da busca já se expõem
/// com o mesmo id).
fn paged_row(id: &str, cards: Vec<AnyElement>, tidal: &Palette, marked: bool) -> AnyElement {
    let handle = ROWS.with(|rows| rows.borrow_mut().entry(id.to_string()).or_default().clone());
    let shown = explore::arrows(&handle);
    let watched = handle.clone();
    let cards = h_flex()
        .id(id.to_string())
        .w_full()
        .gap(px(CARD_GAP))
        .overflow_x_scroll()
        .lock_scroll_axis()
        .track_scroll(&handle)
        .children(cards);
    let cards = if marked {
        cards.test_support().into_any_element()
    } else {
        cards.into_any_element()
    };
    let mut row = div()
        // As medidas da rolagem só existem depois do layout.
        .on_children_prepainted(move |_, window, cx| {
            if explore::arrows(&watched) != shown {
                window.defer(cx, |window, _| window.refresh());
            }
        })
        .relative()
        .w_full()
        .child(cards);
    for (back, visible) in [(true, shown.0), (false, shown.1)] {
        if visible {
            row = row.child(explore::arrow(id, back, &handle, tidal));
        }
    }
    row.into_any_element()
}

/// Os cards de `id` dado, numerados — o corpo da fileira.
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
            skeleton::block(tidal)
                .w(px(220.0))
                .h(px(20.0))
                .rounded_full(),
        )
        .child(
            h_flex()
                .w_full()
                .gap(px(CARD_GAP))
                .children((0..5).map(|_| {
                    skeleton::block(tidal)
                        .w(px(CARD_WIDTH))
                        .h(px(CARD_WIDTH))
                        .flex_shrink_0()
                        .rounded(px(radius::EXTRA_SMALL))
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
