//! Os cards compartilhados: o card de uma shelf da Home é o
//! mesmo dos carrosséis do artista, das seções de resultados da busca e
//! da página da shelf. A fileira de cards (com "View all") serve a Home,
//! a shelf e o artista; a grade cheia e virtualizada de cada seção do
//! artista mora na página dela. Os grids da Coleção têm o card de 232 deles
//! ([`collection_card`]), e o de perfis o redondo de 212, com o play no
//! hover ([`ContextPlay`], o mesmo das linhas da sidebar).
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
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, StyledImage, div, linear_color_stop,
    linear_gradient, px, size,
};
use tidalgpui_library::CollectionRef;
use tidalgpui_model as model;

use super::explore;
use super::grid::page_grid;
use crate::downloads;
use crate::messages;
use crate::shell::skeleton;
use crate::shell::track_menu::{self, TrackMenu};

use crate::player::{PlayContext, Player, StartAt};
use crate::router::{self, Route, Router};
use crate::shell::item_menu::{self, ItemMenu, Subject};
use crate::shell::{icon, with_text_style};
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use crate::theme::tracked_caps;

pub(crate) const CARD_WIDTH: f32 = 204.0;
pub(crate) const CARD_GAP: f32 = 16.0;
pub(crate) const CARD_MIN_WIDTH: f32 = 170.0;

pub(crate) const COMPACT_ROW_HEIGHT: f32 = 72.0;
pub(crate) const COMPACT_COVER: f32 = 56.0;
/// As fileiras da grade compacta: 3, seja qual for a largura — o estreito
/// mostra menos colunas, não mais linhas.
pub(crate) const COMPACT_ROWS: usize = 3;
/// O máximo de colunas da grade compacta: 3→2→1 conforme a largura.
pub(crate) const COMPACT_MAX_COLUMNS: usize = 3;
/// A coluna mais estreita da grade compacta: com a sidebar e os respiros
/// da Home, 500 px de janela dão 1 coluna e 1085 px de fileira dão 3.
pub(crate) const COMPACT_COLUMN_MIN: f32 = 260.0;
pub(crate) const COMPACT_GAP: f32 = 32.0;

/// Quantas colunas cabem em `width` e a largura de cada card: tantas
/// quantas couberem com 170 de mínimo e 16 de vão (8 de 173.5 em 1500, 5
/// de 204.2 em 1085, 5 de 187.2 em 1000, 1 de 330 em 330 e 1 de 200 em
/// 200). A fileira mede a largura no layout e ajusta os cards (a
/// primeira pintura ainda cai em `CARD_WIDTH`).
pub(crate) fn card_columns(width: f32) -> (usize, f32) {
    let columns = (((width + CARD_GAP) / (CARD_MIN_WIDTH + CARD_GAP)).floor() as usize).max(1);
    let card =
        ((width - CARD_GAP * (columns - 1) as f32) / columns as f32).max(CARD_MIN_WIDTH.min(width));
    (columns, card)
}

/// Quantas colunas a grade compacta tem numa fileira `width` larga:
/// 3→2→1, sempre com 3 fileiras.
pub(crate) fn compact_columns(width: f32) -> usize {
    (((width + COMPACT_GAP) / (COMPACT_COLUMN_MIN + COMPACT_GAP)).floor() as usize)
        .clamp(1, COMPACT_MAX_COLUMNS)
}

/// A imagem de um destaque: o TIDAL só serve promoção em 550x400.
pub(crate) const PROMO_ASPECT: f32 = 400.0 / 550.0;
/// A coluna de um destaque: ~300 (a fileira do feed tem de 1 a 8 cards
/// de 300 com 16 de vão).
pub(crate) const PROMO_COLUMN_MIN: f32 = 300.0;
pub(crate) const PROMO_GAP: f32 = 16.0;
pub(crate) const PROMO_MAX_COLUMNS: usize = 8;

/// Quantas colunas de destaques cabem em `width`: tantos cards de 300
/// quantos couberem, de 1 a 8.
pub(crate) fn promo_columns(width: f32) -> usize {
    ((width / PROMO_COLUMN_MIN).floor() as usize).clamp(1, PROMO_MAX_COLUMNS)
}

/// A altura da imagem de um destaque `width` largo: sempre 550:400.
pub(crate) fn promo_image_height(width: f32) -> f32 {
    (width * PROMO_ASPECT).round()
}

/// A largura de um destaque na fileira `width` larga: as colunas que
/// [`promo_columns`] manda, enchendo a fileira.
fn promo_card_width(width: f32) -> (usize, f32) {
    let columns = promo_columns(width).max(1);
    let card = (width - PROMO_GAP * (columns - 1) as f32) / columns as f32;
    (columns, card)
}

/// O título de um destaque.
const PROMO_TITLE: typography::TextStyle = typography::TextStyle {
    size: 18.0,
    line_height: 24.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O que um destaque mostra: o kicker em maiúsculas, o título (≤2 linhas)
/// e a linha de texto (≤2 linhas, ausente quando vazia).
pub(crate) struct PromoView {
    pub cover: Option<String>,
    pub kicker: Option<String>,
    pub title: String,
    pub text: Option<String>,
    pub route: Option<Route>,
}

/// Um item de promoção como destaque, ou `None` (não é promoção).
pub(crate) fn promo_view(item: &model::ShelfItem) -> Option<PromoView> {
    match item {
        model::ShelfItem::Promo {
            title,
            kicker,
            text,
            image,
            path,
        } => Some(PromoView {
            // Promo só serve 550x400 (único tamanho válido).
            cover: image.as_ref().map(|image| image.url(550, 400)),
            kicker: kicker.clone(),
            title: title.clone().unwrap_or_default(),
            text: text.clone(),
            route: path.as_deref().and_then(promo_route),
        }),
        _ => None,
    }
}

/// Um destaque: a imagem 550:400 e, 16 abaixo, o kicker em maiúsculas, 8
/// abaixo o título (≤2 linhas) e 4 abaixo o texto (≤2 linhas). O clique
/// abre a rota; sem destino, sem clique.
pub(crate) fn promo_element(
    id: &str,
    promo: &PromoView,
    router: &Entity<Router>,
    tidal: &Palette,
    width: f32,
) -> AnyElement {
    let image_h = promo_image_height(width);
    let art = match &promo.cover {
        Some(url) => crate::image_cache::cover_img(url)
            .w_full()
            .h(px(image_h))
            .rounded(px(radius::EXTRA_SMALL))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .w_full()
            .h(px(image_h))
            .rounded(px(radius::EXTRA_SMALL))
            .bg(tidal.image_placeholder)
            .into_any_element(),
    };
    let mut el = v_flex()
        .id(id.to_string())
        .test_support()
        .w(px(width))
        .flex_shrink_0()
        .child(
            div()
                .id(format!("{id}-image"))
                .test_support()
                .w_full()
                .h(px(image_h))
                .child(art),
        );
    let mut gap = 16.0;
    if let Some(kicker) = promo.kicker.as_deref().filter(|kicker| !kicker.is_empty()) {
        el = el.child(
            with_text_style(div().child(tracked_caps(kicker)), COLLECTION_META)
                .id(format!("{id}-kicker"))
                .aria_label(kicker.to_string())
                .test_support()
                .mt(px(gap))
                .text_color(tidal.accent),
        );
        gap = 8.0;
    }
    el = el.child(
        with_text_style(div().child(promo.title.clone()), PROMO_TITLE)
            .id(format!("{id}-title"))
            .aria_label(promo.title.clone())
            .test_support()
            .mt(px(gap))
            .line_clamp(2)
            .text_ellipsis()
            .text_color(tidal.text_10),
    );
    if let Some(text) = promo.text.as_deref().filter(|text| !text.is_empty()) {
        el = el.child(
            with_text_style(div().child(text.to_string()), typography::PARAGRAPH_20)
                .id(format!("{id}-text"))
                .aria_label(text.to_string())
                .test_support()
                .mt(px(4.0))
                .line_clamp(2)
                .text_ellipsis()
                .text_color(tidal.text_30),
        );
    }
    if let Some(route) = &promo.route {
        let router = router.clone();
        let route = route.clone();
        el = el.cursor_pointer().on_click(move |_, _, cx| {
            router.update(cx, |router, cx| router.open(route.clone(), cx))
        });
    }
    el.into_any_element()
}

/// A capa do tile "Minhas músicas": o degradê roxo→verde (`liked_cover`)
/// com o coração branco.
pub(crate) fn liked_cover(size: f32) -> AnyElement {
    let (top, bottom) = media::liked_cover();
    div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::EXTRA_SMALL))
        // Só duas paradas no `linear_gradient`: o roxo do canto de cima
        // com o verde do de baixo (o meio vira azul).
        .bg(linear_gradient(
            135.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        ))
        .child(icon("heart-filled", size * 0.45).text_color(media::ink()))
        .into_any_element()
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

/// A largura mínima do card de perfil: o grid de artistas deriva as
/// colunas dela, com o mesmo vão dos cards.
pub(crate) const PROFILE_CARD_MIN: f32 = 212.0;

/// A largura mínima do card de vídeo: o grid de vídeos deriva as colunas
/// dela, como as shelves de vídeo — o thumb 16:9 pede coluna mais larga.
pub(crate) const VIDEO_CARD_MIN: f32 = 260.0;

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
    letter_spacing: 1.5,
};

/// Um card da Coleção.
pub(crate) struct CollectionCard {
    pub cover: Option<String>,
    /// Retrato redondo, com o nome centrado (artistas).
    pub round: bool,
    /// O thumb largo 16:9 (só o card de vídeo liga).
    pub wide: bool,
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
    /// Um vídeo: o clique toca e abre a rota dele, e o play do card
    /// toca e abre (o `PlayContext` não tem vídeo).
    Video(model::Video),
}

/// O botão de play de um card de vídeo da Coleção: toca o vídeo e abre a
/// rota dele, como o Play do menu do card de fileira.
fn video_play_button(
    id: String,
    group: &str,
    left: f32,
    top: f32,
    video: &model::Video,
    router: &Entity<Router>,
    player: &Entity<Player>,
) -> AnyElement {
    let video = video.clone();
    let router = router.clone();
    let player = player.clone();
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
        .left(px(left))
        .top(px(top))
        .child(icon("play-filled", 16.0))
        .on_click(move |event, _, cx| {
            cx.stop_propagation();
            // O segundo clique de um duplo não toca de novo.
            if event.click_count() > 1 {
                return;
            }
            player.update(cx, |player, cx| player.play_video(&video, cx));
            router.update(cx, |router, cx| router.open(Route::Video(video.id), cx));
        })
        .into_any_element()
}

/// O card da Coleção com `width` de largura: a capa que escurece e
/// mostra o play com o ponteiro no card e as linhas sob ela; o clique
/// abre a rota. Com `round`, a capa é redonda e o título é centralizado.
/// Com `wide` (vídeos), a capa é o thumb 16:9 em vez do quadrado.
pub(crate) fn collection_card(
    id: &str,
    card: &CollectionCard,
    width: f32,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let track = match &card.extra {
        Some(CardExtra::Track(track)) => Some(track.as_ref()),
        _ => None,
    };
    let video = match &card.extra {
        Some(CardExtra::Video(video)) => Some(video),
        _ => None,
    };
    let play = match track {
        Some(track) => ContextPlay::track(player, track.id, card.title.clone(), cx),
        None => ContextPlay::new(player, card.play.clone(), card.title.clone(), cx),
    };
    let greyed = track.is_some_and(|track| player.read(cx).row_greyed(track, cx));
    let on_card = track.is_some().then(|| play.clone());
    let corner = if card.round { width / 2.0 } else { 3.0 };
    // O vídeo mostra o thumb 16:9; o resto, o quadrado.
    let thumb = if card.wide {
        video_thumb_height(width)
    } else {
        width
    };
    let cover = if card.wide {
        wide_cover_image(&card.cover, width, tidal)
    } else {
        match &card.cover {
            Some(url) => crate::image_cache::cover_img(url)
                .size(px(width))
                .rounded(px(corner))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(px(width))
                .rounded(px(corner))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        }
    };
    let secondary = tidal.text_secondary;
    let title_id = format!("{id}-title");
    let item = card
        .subject
        .clone()
        .map(|subject| ItemMenu::new(subject, player, router));
    let router = router.clone();
    let route = card.route.clone();
    let player = player.clone();
    let video = video.cloned();
    // No canto de baixo da capa; no retrato redondo, no centro.
    let (left, top) = if card.round {
        ((width - 40.0) / 2.0, (width - 40.0) / 2.0)
    } else {
        (16.0, thumb - 16.0 - 40.0)
    };
    let play_button = match &video {
        Some(video) => {
            video_play_button(format!("{id}-play"), id, left, top, video, &router, &player)
        }
        None => play
            .button(format!("{id}-play"), id)
            .left(px(left))
            .top(px(top))
            .into_any_element(),
    };
    let line = |text: String| with_text_style(div().w_full().child(text), COLLECTION_LINE);
    v_flex()
        .id(id.to_string())
        .group(id.to_string())
        .w(px(width))
        .h(px(thumb + card.text_height))
        .flex_shrink_0()
        .cursor_pointer()
        .when(card.round, |el| el.text_center())
        .when(greyed, |el| el.opacity(0.5))
        // Sem faixa (o clique toca por ela), o card de vídeo toca e abre;
        // o resto só abre a rota.
        .on_click(move |event, _, cx| match &on_card {
            Some(play) => play.pressed(event, cx),
            None => match &video {
                Some(video) => {
                    player.update(cx, |player, cx| player.play_video(video, cx));
                    router.update(cx, |router, cx| router.open(route.clone(), cx));
                }
                None => router.update(cx, |router, cx| router.open(route.clone(), cx)),
            },
        })
        .child(
            div()
                .relative()
                .w(px(width))
                .h(px(thumb))
                .id(format!("{id}-cover"))
                .test_support()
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
                .child(play_button)
                .children(item.map(|menu| {
                    // No canto de baixo à direita da capa; no retrato
                    // redondo, sob o play.
                    let (left, top) = if card.round {
                        ((width - 28.0) / 2.0, (width - 40.0) / 2.0 + 48.0)
                    } else {
                        (width - 12.0 - 28.0, thumb - 16.0 - 34.0)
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
                with_text_style(div().child(tracked_caps(&card.meta)), COLLECTION_META)
                    .mt(px(2.0))
                    .text_color(secondary),
            )
        })
        .test_support()
}

/// Os cards da Coleção em grid que quebra linha e monta só o que está à
/// vista: os ids são `{id}-card-{i}`. Cada card tem `card_width` de
/// largura, e as colunas saem dela com o vão dos cards (os perfis usam
/// [`PROFILE_CARD_MIN`], os vídeos usam [`VIDEO_CARD_MIN`]). A célula
/// soma a capa — o thumb 16:9 nos vídeos — mais o texto.
pub(crate) fn collection_grid(
    id: &str,
    cards: Vec<CollectionCard>,
    card_width: f32,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let cover = cards
        .iter()
        .map(|card| {
            if card.wide {
                video_thumb_height(card_width)
            } else {
                card_width
            }
        })
        .fold(0.0, f32::max);
    let height = cards
        .iter()
        .map(|card| card.text_height)
        .fold(0.0, f32::max)
        + cover;
    let count = cards.len();
    // Aquece o cache com as capas do grid (o `img` de cada célula já
    // sai do disco no quente): só baixa o que falta.
    crate::image_cache::prefetch(cards.iter().filter_map(|card| card.cover.clone()).collect());
    let (prefix, router, player, tidal) = (
        id.to_string(),
        router.clone(),
        player.clone(),
        tidal.clone(),
    );
    let grid = page_grid(
        format!("{id}-grid"),
        count,
        size(px(card_width), px(height)),
        px(CARD_GAP),
        move |index, cell, _, cx| {
            let card_id = format!("{prefix}-card-{index}");
            grid_card(
                &card_id,
                &cards[index],
                f32::from(cell),
                &router,
                &player,
                &tidal,
                cx,
            )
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
    width: f32,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> AnyElement {
    let element = collection_card(id, card, width, router, player, tidal, cx);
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
        // O vídeo não tem menu na Coleção: o clique e o play tocam e
        // abrem a rota dele.
        (Some(CardExtra::Video(_)), _) | (None, None) => element.into_any_element(),
    }
}

/// O que um card mostra e para onde leva.
pub(crate) struct CardView {
    pub cover: Option<String>,
    pub round: bool,
    /// O thumb largo 16:9 (só o card de vídeo liga).
    pub wide: bool,
    pub title: String,
    pub subtitle: String,
    pub route: Option<Route>,
    pub play: Option<model::TrackId>,
    /// O vídeo que o play do card toca: `Some` só no card de vídeo.
    pub video: Option<model::Video>,
    /// O menu do item (álbum, playlist, artista, mix).
    pub subject: Option<Subject>,
}

/// O card de um álbum (capa 320, clique → a rota do álbum).
pub(crate) fn album_card(album: &model::Album) -> CardView {
    CardView {
        cover: album.cover.as_ref().map(cover_url),
        round: false,
        wide: false,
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
        wide: false,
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
        wide: false,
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
        wide: false,
        title: mix.title.clone(),
        subtitle: mix.subtitle.clone().unwrap_or_default(),
        route: Some(Route::Mix(mix.id.clone())),
        play: None,
        video: None,
        subject: Some(Subject::mix(mix)),
    }
}

/// O card de um vídeo: abre a tela de vídeo e toca por ela — o
/// play marca o vídeo corrente no player (streaming, sem offline).
pub(crate) fn video_card(video: &model::Video) -> CardView {
    CardView {
        cover: video.cover.as_ref().map(cover_url),
        round: false,
        wide: true,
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
            wide: false,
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
        model::ShelfItem::Promo {
            title, image, path, ..
        } => Some(CardView {
            // Promo só serve 550x400 (único tamanho válido).
            cover: image.as_ref().map(|image| image.url(550, 400)),
            round: false,
            wide: false,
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
            wide: false,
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

/// A altura do thumb de um vídeo `width` largo: sempre 16:9.
pub(crate) fn video_thumb_height(width: f32) -> f32 {
    (width * 9.0 / 16.0).round()
}

/// O elemento da capa larga de um vídeo: a URL em 16:9, ou o placeholder.
pub(crate) fn wide_cover_image(cover: &Option<String>, width: f32, tidal: &Palette) -> AnyElement {
    let height = video_thumb_height(width);
    match cover {
        Some(url) => crate::image_cache::cover_img(url)
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .rounded(px(radius::EXTRA_SMALL))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .rounded(px(radius::EXTRA_SMALL))
            .bg(tidal.image_placeholder)
            .into_any_element(),
    }
}

/// O elemento da capa: o arquivo local no cache quente (pinta no 1.º
/// quadro, sem flash) ou o `img()` com a URL (que o cliente HTTP guarda
/// ao baixar); sem capa, o placeholder.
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
        Some(url) => crate::image_cache::cover_img(url)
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

/// Um card: capa, título, subtítulo e o menu `…` (Play para faixa e
/// vídeo, Go to para o que tem rota — sem nenhum dos dois, sem menu). O
/// clique abre a rota. A `width` vem da fileira ([`fitted_card_width`]).
/// O thumb do vídeo é largo 16:9; os outros, quadrados.
pub(crate) fn card_element(
    id: &str,
    card: &CardView,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    width: f32,
) -> AnyElement {
    // Aquece o cache com a capa visível: só baixa o que falta, sem
    // travar a tela (o `img` abaixo já sai do disco no quente).
    if let Some(url) = &card.cover {
        crate::image_cache::prefetch(vec![url.clone()]);
    }
    let has_menu = card.play.is_some() || card.route.is_some() || card.video.is_some();
    let item = card
        .subject
        .clone()
        .map(|subject| ItemMenu::new(subject, player, router));
    let mut el = v_flex()
        .id(id.to_string())
        .test_support()
        .w(px(width))
        .flex_shrink_0()
        .gap(px(space::SCALE[1]))
        .child(if card.wide {
            wide_cover_image(&card.cover, width, tidal)
        } else {
            cover_image(&card.cover, width, card.round, tidal)
        })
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
    // O clique no card de vídeo toca e abre (como o play do card e o
    // menu); nos outros, só abre a rota.
    if let Some(video) = card.video.clone() {
        let player = player.clone();
        let router = router.clone();
        let route = card.route.clone();
        el = el.cursor_pointer().on_click(move |_, _, cx| {
            player.update(cx, |player, cx| player.play_video(&video, cx));
            if let Some(route) = &route {
                router.update(cx, |router, cx| router.open(route.clone(), cx));
            }
        });
    } else if let Some(route) = &card.route {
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
                    .rounded(px(radius::PILL))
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
                    .rounded(px(radius::PILL))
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
                    .rounded(px(radius::PILL))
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

/// Uma shelf como seção de cards com o "View all" dado: o mesmo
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
    // Só promoções: a fileira larga 550:400, não os cards.
    if data
        .items
        .iter()
        .all(|card| matches!(card.item, model::ShelfItem::Promo { .. }))
    {
        // Os destaques medem o que `promo_columns` manda para a largura
        // medida da fileira (a primeira pintura ainda cai na coluna mínima).
        let row = shelf_row_id(prefix, index, &slug);
        let width = fitted_promo_width(&row);
        let cards: Vec<AnyElement> = data
            .items
            .iter()
            .filter_map(|card| promo_view(&card.item))
            .enumerate()
            .map(|(pos, promo)| {
                promo_element(
                    &format!("{prefix}-promo-{index}-{pos}"),
                    &promo,
                    router,
                    tidal,
                    width,
                )
            })
            .collect();
        if cards.is_empty() {
            return None;
        }
        return Some(self::shelf(
            prefix,
            index,
            &slug,
            data.title.clone().unwrap_or_default(),
            None,
            None,
            cards,
            view_all,
            router,
            tidal,
            commit_promo_width,
        ));
    }
    // Os cards medem o que `card_columns` manda para a largura medida da
    // fileira (a primeira pintura ainda cai em `CARD_WIDTH`).
    let row = shelf_row_id(prefix, index, &slug);
    let width = fitted_card_width(&row);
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
                    width,
                )
            })
        })
        .collect();
    Some(self::shelf(
        prefix,
        index,
        &slug,
        data.title.clone().unwrap_or_default(),
        data.header_title.clone(),
        data.header_cover.as_ref().map(cover_url),
        cards,
        view_all,
        router,
        tidal,
        commit_card_width,
    ))
}

/// Uma shelf: o cabeçalho com o título — ou, com `header_title`,
/// o "Porque você ouviu/gostou" em duas linhas (o kicker pequeno + o
/// disco grande) com a capa de 32 —, as setas `‹`/`›` e o "Ver tudo";
/// abaixo, a fileira rolada de lado (a roda vertical passa direto para a
/// página). As setas sempre aparecem — desligadas sem para onde rolar — e
/// o "Ver tudo" só quando a fileira passa da coluna (`max_offset > 1.0`,
/// medido depois do layout): sem o véu antigo sobre os cards. Os ids
/// saem de `prefix`, `index` e `slug` como na
/// [`shelf_section`] (o cabeçalho `{prefix}-shelf-{index}-{slug}`, a
/// fileira `{prefix}-shelf-cards-{index}-{slug}` e o "Ver tudo"
/// `view-all-{index}-{slug}`); os cards chegam prontos, com os ids
/// `card-{slug}-{i}` de quem chama — os destaques, com
/// `{prefix}-promo-{index}-{pos}`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn shelf(
    prefix: &str,
    index: usize,
    slug: &str,
    title: String,
    header_title: Option<String>,
    header_cover: Option<String>,
    cards: Vec<AnyElement>,
    view_all: Option<Route>,
    router: &Entity<Router>,
    tidal: &Palette,
    commit: fn(&str, &ScrollHandle) -> bool,
) -> AnyElement {
    let row_id = shelf_row_id(prefix, index, slug);
    let handle = ROWS.with(|rows| rows.borrow_mut().entry(row_id.clone()).or_default().clone());
    let shown = explore::arrows(&handle);
    let overflow = f32::from(handle.max_offset().x) > 1.0;
    let watched = handle.clone();
    // À direita do título: sempre as duas setas (desligadas sem para onde
    // rolar) e o "Ver tudo" — só quando a fileira passa da coluna.
    let mut trailing = h_flex().items_center().gap(px(space::SCALE[2]));
    for (back, visible) in [(true, shown.0), (false, shown.1)] {
        trailing = trailing.child(header_arrow(
            &row_id,
            back,
            visible && overflow,
            &handle,
            tidal,
        ));
    }
    if let Some(route) = overflow.then_some(view_all).flatten() {
        trailing = trailing.child(view_all_button(index, slug, route, router));
    }
    let header = shelf_header(
        prefix,
        index,
        slug,
        &title,
        header_title.as_deref(),
        header_cover,
        trailing.into_any_element(),
        tidal,
    );
    let measured = row_id.clone();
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
        // que o cabeçalho mostra — ou a largura ajustada dos cards —, a
        // tela se redesenha.
        .on_children_prepainted(move |_, window, cx| {
            let now = explore::arrows(&watched);
            let now_overflow = f32::from(watched.max_offset().x) > 1.0;
            let resized = commit(&measured, &watched);
            if now != shown || now_overflow != overflow || resized {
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

/// O botão "Ver tudo" de um cabeçalho de shelf: o id é
/// `view-all-{index}-{slug}`, o destino é a página de dados do `more`.
fn view_all_button(index: usize, slug: &str, route: Route, router: &Entity<Router>) -> AnyElement {
    let router = router.clone();
    Button::new(format!("view-all-{index}-{slug}"))
        .rounded(px(radius::PILL))
        .ghost()
        .label(messages::VIEW_ALL.text())
        .on_click(move |_, _, cx| router.update(cx, |router, cx| router.open(route.clone(), cx)))
        .into_any_element()
}

/// O cabeçalho de uma shelf (o da fileira e o da grade compacta): à
/// esquerda o título — ou, com `header_title`, o "Porque você
/// ouviu/gostou" em duas linhas (o kicker pequeno com o `title` + o disco
/// grande) com a capa de 32 —, à direita o `trailing` (setas + "Ver
/// tudo" na fileira, só "Ver tudo" na grade). O id é
/// `{prefix}-shelf-{index}-{slug}`; no modo de duas linhas o kicker é
/// `{id}-kicker`, o título `{id}-title` e a capa `{id}-cover`.
#[allow(clippy::too_many_arguments)]
fn shelf_header(
    prefix: &str,
    index: usize,
    slug: &str,
    title: &str,
    header_title: Option<&str>,
    header_cover: Option<String>,
    trailing: AnyElement,
    tidal: &Palette,
) -> AnyElement {
    let id = format!("{prefix}-shelf-{index}-{slug}");
    let mut left = h_flex().items_center().gap(px(space::SCALE[2]));
    if let Some(cover) = &header_cover {
        left = left.child(
            div()
                .id(format!("{id}-cover"))
                .test_support()
                .child(cover_image(&Some(cover.clone()), 32.0, false, tidal)),
        );
    }
    left = match header_title.filter(|header| !header.is_empty()) {
        Some(header) if !title.is_empty() => left.child(
            v_flex()
                .child(
                    with_text_style(div().child(title.to_string()), COLLECTION_META)
                        .id(format!("{id}-kicker"))
                        .aria_label(title.to_string())
                        .test_support()
                        .text_color(tidal.text_30),
                )
                .child(
                    with_text_style(div().child(header.to_string()), typography::HEADING_20)
                        .id(format!("{id}-title"))
                        .aria_label(header.to_string())
                        .test_support()
                        .text_color(tidal.text_10),
                ),
        ),
        _ => left.child(
            with_text_style(div().child(title.to_string()), typography::HEADING_20)
                .text_color(tidal.text_10),
        ),
    };
    h_flex()
        .id(id)
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .child(left)
        .child(trailing)
        .into_any_element()
}

/// A seta do cabeçalho de uma shelf: o botão redondo de 24 que pagina
/// a fileira `id`; o id é `{id}-previous` ou `{id}-next`. Botão de
/// verdade: Tab alcança, Enter/Espaço pagina e o foco desenha o anel.
/// Desligada sem para onde rolar, em vez de sumir.
fn header_arrow(
    id: &str,
    back: bool,
    enabled: bool,
    handle: &ScrollHandle,
    tidal: &Palette,
) -> AnyElement {
    let (name, label, glyph) = if back {
        ("previous", messages::PREVIOUS.text(), IconName::ChevronLeft)
    } else {
        ("next", messages::NEXT.text(), IconName::ChevronRight)
    };
    let handle = handle.clone();
    Button::new(format!("{id}-{name}"))
        .ghost()
        .disabled(!enabled)
        .icon(
            Icon::new(glyph)
                .with_size(px(16.0))
                .text_color(tidal.text_10),
        )
        .accessibility_label(label)
        .tooltip(label)
        .h(px(24.0))
        .w(px(24.0))
        .p_0()
        .rounded_full()
        .cursor_pointer()
        // O clique na seta não chega ao card debaixo dela.
        .occlude()
        .on_click(move |_, window, _| explore::page_row(&handle, back, window))
        .into_any_element()
}

/// Uma linha rolável de cards (a fileira de similares do artista, as
/// seções da busca): os ids dos cards saem de `id` dado. Os cards medem
/// o que `card_columns` manda para a largura medida da fileira.
pub(crate) fn card_row(
    id: &str,
    cards: &[CardView],
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
) -> AnyElement {
    let width = fitted_card_width(id);
    paged_row(
        id,
        cards_row_elements(id, cards, router, player, tidal, width),
        tidal,
        false,
    )
}

/// Uma shelf de grade compacta: as listas compactas da Home
/// ("Tocadas recentemente", "Novas e recomendadas" — `COMPACT_GRID_CARD`)
/// como grade em vez de carrossel: fileira de 72 com capa de 56, título,
/// artista e o `…` da faixa, preenchida por coluna (desce e depois anda,
/// como o TIDAL) e 3→2→1 colunas conforme a largura medida
/// ([`compact_columns`]). O cabeçalho é o da [`shelf`] — o "Ver tudo"
/// sempre que há `more`, sem setas (a grade não rola). Os ids: o cabeçalho
/// `{prefix}-shelf-{index}-{slug}`, a grade
/// `{prefix}-compact-{index}-{slug}` e as faixas
/// `{prefix}-compact-song-{index}-{pos}` na ordem por coluna.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compact_section(
    prefix: &str,
    index: usize,
    shelf: &model::Shelf,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> Option<AnyElement> {
    let slug = slugify(shelf.title.as_deref().unwrap_or("untitled"));
    let tracks: Vec<&model::Track> = shelf
        .items
        .iter()
        .filter_map(|card| match &card.item {
            model::ShelfItem::Track(track) => Some(track),
            _ => None,
        })
        .collect();
    if tracks.is_empty() {
        // Sem faixa: como a fileira — preguiçosa com `more`, senão some.
        return shelf
            .more
            .is_some()
            .then(|| skeleton_row(prefix, &format!("lazy-{index}-{slug}"), tidal));
    }
    let title = shelf.title.clone().unwrap_or_default();
    let mut trailing = h_flex().items_center().gap(px(space::SCALE[2]));
    if let Some(path) = &shelf.more {
        trailing = trailing.child(view_all_button(
            index,
            &slug,
            Route::Shelf {
                title: title.clone(),
                path: path.clone(),
            },
            router,
        ));
    }
    let header = shelf_header(
        prefix,
        index,
        &slug,
        &title,
        shelf.header_title.as_deref(),
        shelf.header_cover.as_ref().map(cover_url),
        trailing.into_any_element(),
        tidal,
    );
    // As colunas vêm da largura medida (a primeira pintura cai em 1, a
    // medida corrige uma vez).
    let grid_id = format!("{prefix}-compact-{index}-{slug}");
    let columns = fitted_compact_columns(&grid_id);
    let shown = tracks.len().min(columns * COMPACT_ROWS);
    let rows = shown.clamp(1, COMPACT_ROWS);
    let mut grid = h_flex()
        .id(grid_id.clone())
        .test_support()
        .w_full()
        .gap(px(COMPACT_GAP));
    for column in 0..columns {
        let mut stack = v_flex().flex_1().min_w_0();
        for position in 0..shown {
            // O TIDAL preenche a grade por coluna: a posição desce e a
            // coluna anda (`col = pos/fileiras`).
            if position / rows == column {
                stack = stack.child(compact_row(
                    &format!("{prefix}-compact-song-{index}-{position}"),
                    CompactPlay {
                        tracks: &tracks,
                        position,
                        name: &title,
                    },
                    router,
                    player,
                    tidal,
                    cx,
                ));
            }
        }
        grid = grid.child(stack);
    }
    let measured = grid_id.clone();
    Some(
        div()
            // A largura só existe depois do layout: se muda as colunas, a
            // tela se redesenha uma vez para aplicar.
            .on_children_prepainted(move |bounds, window, cx| {
                let width = bounds
                    .first()
                    .map(|bounds| f32::from(bounds.size.width))
                    .unwrap_or(0.0);
                if commit_compact_width(&measured, width) {
                    window.defer(cx, |window, _| window.refresh());
                }
            })
            .relative()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .gap(px(space::SCALE[6]))
                    .child(header)
                    .child(grid),
            )
            .into_any_element(),
    )
}

/// O que o clique de uma faixa da grade compacta toca: a shelf com o
/// índice clicado e o nome dela (o contexto do play).
struct CompactPlay<'a> {
    tracks: &'a [&'a model::Track],
    position: usize,
    name: &'a str,
}

/// Uma faixa da grade compacta: fileira de 72 com a capa de 56, título e
/// artista truncados, o `E` de explícito e o `…` com o menu da faixa; o
/// clique toca a shelf inteira a partir da linha (o contexto da shelf),
/// a filtrada sai cinza. O id é o dado por quem chama.
fn compact_row(
    id: &str,
    play: CompactPlay<'_>,
    router: &Entity<Router>,
    player: &Entity<Player>,
    tidal: &Palette,
    cx: &App,
) -> AnyElement {
    let tracks = play.tracks;
    let position = play.position;
    let name = play.name;
    let track = tracks[position];
    let greyed = player.read(cx).row_greyed(track, cx);
    let current = player.read(cx).current_track() == Some(track.id);
    let menu = TrackMenu {
        track: track.clone(),
        queue_row: None,
        player: player.clone(),
        router: router.clone(),
        offer_block: false,
        playlist_row: None,
    };
    let cover = track
        .album
        .as_ref()
        .and_then(|album| album.cover.as_ref())
        .map(cover_url);
    let ids: Vec<model::TrackId> = tracks.iter().map(|track| track.id).collect();
    let name = name.to_string();
    let player = player.clone();
    let row = h_flex()
        .id(id.to_string())
        .test_support()
        .w_full()
        .h(px(COMPACT_ROW_HEIGHT))
        .items_center()
        .gap(px(space::SCALE[3]))
        .cursor_pointer()
        .when(greyed, |row| row.opacity(0.5))
        .on_click(move |_, _, cx| {
            player.update(cx, |player, cx| {
                player.play_context_from(
                    PlayContext::List,
                    Some(name.clone()),
                    &ids,
                    StartAt::Index(position),
                    None,
                    cx,
                );
            });
        })
        .child(cover_image(&cover, COMPACT_COVER, false, tidal))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(px(space::SCALE[2]))
                        .child(
                            with_text_style(div().child(track.title.clone()), CARD_TITLE)
                                .flex_1()
                                .min_w_0()
                                .text_color(if current { tidal.accent } else { tidal.text_10 })
                                .overflow_hidden()
                                .text_ellipsis(),
                        )
                        .when(track.explicit, |row| {
                            row.child(icon("square-e", 12.0).text_color(tidal.text_30))
                        }),
                )
                .child(
                    with_text_style(div().child(artists_names(&track.artists)), CARD_SUBTITLE)
                        .text_color(tidal.text_30)
                        .overflow_hidden()
                        .text_ellipsis(),
                ),
        )
        .child(track_menu::more_button(
            track_menu::row_trigger(format!("{id}-menu-button"), tidal, 16.0),
            menu.clone(),
            |_, _| {},
        ));
    track_menu::on_right_click(row, menu).into_any_element()
}

thread_local! {
    /// A rolagem de cada fileira, pelo id: sobrevive aos redesenhos para as
    /// setas saberem onde a fileira está.
    static ROWS: RefCell<HashMap<String, ScrollHandle>> = RefCell::default();

    /// A largura de cada card por fileira: o último layout medido manda
    /// (a primeira pintura ainda usa `CARD_WIDTH`).
    static CARD_WIDTHS: RefCell<HashMap<String, f32>> = RefCell::default();

    /// A largura de cada grade compacta: o último layout medido manda (a
    /// primeira pintura cai em 1 coluna, a medida corrige uma vez).
    static COMPACT_WIDTHS: RefCell<HashMap<String, f32>> = RefCell::default();

    /// A largura de cada fileira de destaques: o último layout medido
    /// manda (a primeira pintura cai na coluna mínima, a medida corrige).
    static PROMO_WIDTHS: RefCell<HashMap<String, f32>> = RefCell::default();
}

/// O id da fileira de cards de uma shelf (`{prefix}-shelf-cards-…`),
/// o mesmo no layout e nos testes.
pub(crate) fn shelf_row_id(prefix: &str, index: usize, slug: &str) -> String {
    format!("{prefix}-shelf-cards-{index}-{slug}")
}

/// A largura do card na fileira `row_id`: o que o último layout mediu.
fn fitted_card_width(row_id: &str) -> f32 {
    CARD_WIDTHS.with(|widths| widths.borrow().get(row_id).copied().unwrap_or(CARD_WIDTH))
}

/// As colunas da grade compacta `grid_id`: o que o último layout mediu
/// (a primeira pintura cai em 1 coluna).
fn fitted_compact_columns(grid_id: &str) -> usize {
    COMPACT_WIDTHS.with(|widths| {
        compact_columns(
            widths
                .borrow()
                .get(grid_id)
                .copied()
                .unwrap_or(COMPACT_COLUMN_MIN),
        )
    })
}

/// Mede a grade e guarda as colunas que [`compact_columns`] manda; `true`
/// se mudou (a tela se redesenha uma vez para aplicar).
fn commit_compact_width(grid_id: &str, measured: f32) -> bool {
    if measured <= 1.0 {
        return false;
    }
    let columns = compact_columns(measured);
    COMPACT_WIDTHS.with(|widths| {
        let mut widths = widths.borrow_mut();
        let old = compact_columns(widths.get(grid_id).copied().unwrap_or(COMPACT_COLUMN_MIN));
        if old == columns {
            return false;
        }
        widths.insert(grid_id.to_string(), measured);
        true
    })
}

/// A largura do destaque na fileira `row_id`: o que o último layout
/// mediu (a primeira pintura cai na coluna mínima).
fn fitted_promo_width(row_id: &str) -> f32 {
    PROMO_WIDTHS.with(|widths| {
        widths
            .borrow()
            .get(row_id)
            .copied()
            .unwrap_or(PROMO_COLUMN_MIN)
    })
}

/// Mede a fileira e guarda a largura que `promo_columns` manda; `true`
/// se mudou (a tela se redesenha uma vez para aplicar). Guarda a largura
/// do card como `commit_card_width` — comparar medida com card nunca
/// estabiliza e a tela repinta sem fim.
fn commit_promo_width(row_id: &str, handle: &ScrollHandle) -> bool {
    let measured = f32::from(handle.bounds().size.width);
    if measured <= 1.0 {
        return false;
    }
    let (_, width) = promo_card_width(measured);
    PROMO_WIDTHS.with(|widths| {
        let mut widths = widths.borrow_mut();
        let old = widths.get(row_id).copied().unwrap_or(PROMO_COLUMN_MIN);
        if (old - width).abs() < 0.5 {
            return false;
        }
        widths.insert(row_id.to_string(), width);
        true
    })
}

/// Mede a fileira e guarda a largura que `card_columns` manda; `true`
/// se mudou (a tela se redesenha uma vez para aplicar).
fn commit_card_width(row_id: &str, handle: &ScrollHandle) -> bool {
    let measured = f32::from(handle.bounds().size.width);
    if measured <= 1.0 {
        return false;
    }
    let (_, width) = card_columns(measured);
    CARD_WIDTHS.with(|widths| {
        let mut widths = widths.borrow_mut();
        let old = widths.get(row_id).copied().unwrap_or(CARD_WIDTH);
        if (old - width).abs() < 0.5 {
            return false;
        }
        widths.insert(row_id.to_string(), width);
        true
    })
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
    let measured = id.to_string();
    let mut row = div()
        // As medidas da rolagem só existem depois do layout: se mudam as
        // setas — ou a largura ajustada dos cards —, a tela se redesenha.
        .on_children_prepainted(move |_, window, cx| {
            let resized = commit_card_width(&measured, &watched);
            if explore::arrows(&watched) != shown || resized {
                window.defer(cx, |window, _| window.refresh());
            }
        })
        .relative()
        .w_full()
        .child(cards);
    for (back, visible) in [(true, shown.0), (false, shown.1)] {
        row = row.child(explore::arrow(id, back, &handle, tidal, visible));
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
    width: f32,
) -> Vec<AnyElement> {
    cards
        .iter()
        .enumerate()
        .map(|(index, card)| {
            card_element(
                &format!("{id}-card-{index}"),
                card,
                router,
                player,
                tidal,
                width,
            )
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_video() -> model::Video {
        model::Video {
            id: model::VideoId(7),
            title: "Video".to_string(),
            artists: Vec::new(),
            cover: None,
            duration_secs: 60,
            release_date: None,
        }
    }

    #[test]
    fn video_card_renders_16_by_9() {
        // O thumb do vídeo é largo 16:9, não quadrado como os outros cards.
        let card = video_card(&test_video());
        assert!(card.wide);
        assert_eq!(video_thumb_height(320.0), 180.0);
    }
}
