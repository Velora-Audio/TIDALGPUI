//! Os controles do cabeçalho que as páginas de álbum, playlist, mix,
//! Liked Songs e artista compartilham (b-paginas §4–§5, §12): o Play
//! (desligado numa vista sem faixa tocável), o Shuffle, o Share (abre o
//! modal de compartilhar) e o More (Refresh + o menu do item, o mesmo dos
//! cards).
//!
//! Os pills Play/Shuffle medem 160×48 e os botões da direita 80×48 com a
//! legenda sob o ícone ([`captioned_button`]); abaixo de
//! [`NARROW_ACTIONS_WIDTH`] de conteúdo, só o Reproduzir e o Mais ficam.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img,
    linear_color_stop, linear_gradient, px,
};
use tidalgpui_library::CollectionRef;
use tidalgpui_model as model;

use super::cards;
use super::track_table::TrackTable;
use crate::messages;
use crate::pages::store::Pages;
use crate::router::{Route, Router};
use crate::shell::item_menu::ItemMenu;
use crate::shell::{icon, share_sheet, with_text_style};
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Os ids dos botões de uma linha de ações: a do cabeçalho e a da barra
/// fixa moram na mesma janela e não repetem ids.
#[derive(Clone, Copy)]
pub struct ActionIds {
    pub play: &'static str,
    pub shuffle: &'static str,
    pub like: &'static str,
    pub share: &'static str,
    pub more: &'static str,
    /// O Editar da playlist própria (as outras páginas não o usam).
    pub edit: &'static str,
    /// O Baixar da playlist (as outras páginas o guardam no Mais).
    pub download: &'static str,
}

/// A altura da barra fixa.
pub const STICKY_HEIGHT: f32 = 88.0;
/// A capa da barra fixa.
pub const STICKY_COVER: f32 = 64.0;
/// O véu da capa de fundo da barra (a capa que cobre o fundo a 0.4, só no
/// tema escuro).
const STICKY_WASH: f32 = 0.4;
/// O fade sob a barra.
const STICKY_FADE: f32 = 10.0;
/// A largura e a altura dos pills Reproduzir e Aleatório.
pub const PILL_WIDTH: f32 = 160.0;
pub const PILL_HEIGHT: f32 = 48.0;
/// A largura e a altura dos botões da direita (ícone sobre a legenda).
pub const ACTION_BUTTON_WIDTH: f32 = 80.0;
pub const ACTION_BUTTON_HEIGHT: f32 = 48.0;
/// Abaixo desta largura de conteúdo, a linha de ações mostra só o
/// Reproduzir e o Mais.
pub const NARROW_ACTIONS_WIDTH: f32 = 600.0;
/// O lado do botão compacto sem rótulo do cabeçalho do artista.
pub const ROUND_BUTTON: f32 = 40.0;
/// O ícone das ações do artista: 20, centralizado no botão.
pub const ACTION_ICON: f32 = 20.0;

/// A linha de ações cabe no estreito: só o Reproduzir e o Mais.
pub fn is_narrow(content_width: f32) -> bool {
    content_width < NARROW_ACTIONS_WIDTH
}

/// O botão com legenda da linha de ações: 80×48, o ícone de 20 sobre a
/// legenda de 12 (o `ghost` do kit, sem fundo próprio).
pub fn captioned_button(id: &'static str, icon: Icon, label: impl Into<SharedString>) -> Button {
    let label: SharedString = label.into();
    Button::new(id)
        .rounded(px(radius::PILL))
        .ghost()
        .w(px(ACTION_BUTTON_WIDTH))
        .h(px(ACTION_BUTTON_HEIGHT))
        .accessibility_label(label.clone())
        .child(
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .child(icon)
                .child(
                    div()
                        .child(label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
}
/// O botão compacto sem rótulo do cabeçalho do artista: sem
/// círculo, só o ícone centralizado sobre a pastilha semitransparente —
/// o nome vai no tooltip e no rótulo acessível, nunca no botão.
pub fn round_button(
    id: &'static str,
    icon: Icon,
    label: impl Into<SharedString>,
    tidal: &Palette,
) -> Button {
    let label: SharedString = label.into();
    Button::new(id)
        .rounded(px(radius::PILL))
        .ghost()
        .w(px(ROUND_BUTTON))
        .h(px(ROUND_BUTTON))
        .bg(tidal.fill_30)
        .icon(icon)
        .accessibility_label(label.clone())
        .tooltip(label)
}
/// O que o título da barra fixa pede antes de as ações descerem.
const STICKY_TITLE_MIN: f32 = 160.0;

/// Onde a linha de ações do cabeçalho de uma página termina (o `y` na
/// janela, medido no último quadro): dali depende a barra fixa.
#[derive(Clone, Default)]
pub struct HeaderEnd(Rc<Cell<Option<f32>>>);

impl HeaderEnd {
    pub fn get(&self) -> Option<f32> {
        self.0.get()
    }
}

/// A linha de ações `actions`, com o fim dela medido em `end`.
pub fn measured(actions: impl IntoElement, end: &HeaderEnd) -> Div {
    let end = end.clone();
    div()
        .w_full()
        .on_children_prepainted(move |children, window, _| {
            let bottom = children.first().map(|bounds| f32::from(bounds.bottom()));
            if end.0.replace(bottom) != bottom {
                // A shell decide a barra com a medida nova.
                window.request_animation_frame();
            }
        })
        .child(actions)
}

/// A barra fixa de uma página de coleção: a capa, o título com a linha
/// do autor e a linha de ações (os MESMOS botões do cabeçalho, com outros
/// ids). Quem não tem capa nem byline passa `None` e vazio.
pub struct Sticky {
    pub title: String,
    pub cover: Option<String>,
    pub byline: String,
    pub actions: AnyElement,
}

/// O cabeçalho, que termina `header` pixels abaixo do topo da página, já
/// saiu da vista com `scrolled` pixels de rolagem?
pub fn sticky_visible(scrolled: f32, header: f32) -> bool {
    scrolled > header
}

/// A barra fixa, no topo da área de conteúdo, sobre a página: a capa, o
/// título com a linha do autor e as ações. 88 de altura, a capa de 64, o
/// fundo opaco com a capa a 0.4 (só no escuro) e o fade de 10 px embaixo.
/// Bloqueia o ponteiro (nada passa por ela).
pub fn sticky_bar(sticky: Sticky, inset: f32, tidal: &Palette, cx: &App) -> AnyElement {
    let title = SharedString::from(sticky.title);
    let dark = cx.theme().is_dark();
    // O fade sob a barra: preto 90 no escuro, 28 no claro, até sumir.
    let fade = if dark { 90.0 / 255.0 } else { 28.0 / 255.0 };
    let bar = h_flex()
        .id("sticky-bar")
        .test_support()
        .h(px(STICKY_HEIGHT))
        .px(px(inset))
        .gap_x(px(space::SCALE[4]))
        .items_center()
        .occlude()
        .relative()
        .overflow_hidden()
        .bg(tidal.window_bg)
        .border_b_1()
        .border_color(tidal.divider_20)
        // A capa de fundo, cobrindo a barra a 0.4 (só no tema escuro).
        .children(sticky.cover.as_ref().filter(|_| dark).map(|url| {
            div()
                .absolute()
                .inset_0()
                .child(
                    img(url.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(STICKY_WASH),
                )
                .into_any_element()
        }))
        .child(
            div()
                .id("sticky-cover")
                .test_support()
                .flex_shrink_0()
                .child(cards::cover_image(
                    &sticky.cover,
                    STICKY_COVER,
                    false,
                    tidal,
                )),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(STICKY_TITLE_MIN))
                .overflow_hidden()
                .child(
                    with_text_style(
                        div()
                            .id("sticky-title")
                            .aria_label(title.clone())
                            .test_support()
                            .truncate()
                            .child(title),
                        typography::HEADING_20,
                    )
                    .text_color(tidal.text_10),
                )
                .children((!sticky.byline.is_empty()).then(|| {
                    with_text_style(
                        div().truncate().child(sticky.byline.clone()),
                        typography::PARAGRAPH_10,
                    )
                    .text_color(tidal.text_30)
                })),
        )
        .child(sticky.actions);
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .child(bar)
        .child(div().h(px(STICKY_FADE)).w_full().bg(linear_gradient(
            180.0,
            linear_color_stop(media::scrim(fade), 0.0),
            linear_color_stop(media::scrim(0.0), 1.0),
        )))
        .into_any_element()
}

/// O pill Play: toca o começo da vista; sem faixa tocável fica desligado.
pub fn play_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .rounded(px(radius::PILL))
        .primary()
        .w(px(PILL_WIDTH))
        .h(px(PILL_HEIGHT))
        .label(messages::PLAY.text())
        .icon(icon("play-filled", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.play_all(cx)));
    if !enabled {
        button = button.tooltip(messages::NO_PLAYABLE_TRACKS.text());
    }
    button
}

/// O Editar da playlist própria: abre o diálogo dela. O ícone é o
/// lápis dos assets do app.
pub fn edit_button(id: &'static str, playlist: model::PlaylistId) -> Button {
    captioned_button(id, icon("pencil", 20.0), messages::EDIT_PLAYLIST.text())
        .tooltip(messages::EDIT_PLAYLIST.text())
        .on_click(move |_, window, cx| {
            crate::shell::dialogs::show(
                crate::shell::dialogs::Request::Edit(playlist.clone()),
                window,
                cx,
            );
        })
}

/// O Baixar da playlist: mantém a coleção baixada, ou a solta. É o
/// mesmo gesto do item "Download" do menu.
pub fn download_button(
    id: &'static str,
    collection: CollectionRef,
    title: String,
    cx: &App,
) -> Button {
    let kept =
        crate::downloads::shared(cx).is_some_and(|downloads| downloads.read(cx).keeps(&collection));
    captioned_button(
        id,
        icon("arrow-down-to-line", 20.0),
        crate::shell::like::download_label(kept),
    )
    .tooltip(crate::shell::like::download_label(kept))
    .on_click(move |_, _, cx| {
        let Some(downloads) = crate::downloads::shared(cx) else {
            return;
        };
        downloads.update(cx, |downloads, cx| {
            if kept {
                downloads.remove_collection(collection.clone(), cx);
            } else {
                downloads.download_collection(collection.clone(), title.clone(), cx);
            }
        });
    })
}

/// O botão Shuffle: liga o modo aleatório e toca o contexto.
pub fn shuffle_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .rounded(px(radius::PILL))
        .w(px(PILL_WIDTH))
        .h(px(PILL_HEIGHT))
        .label(messages::SHUFFLE.text())
        .icon(icon("shuffle", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.shuffle_all(cx)));
    if !enabled {
        button = button.tooltip(messages::NO_PLAYABLE_SONGS.text());
    }
    button
}

/// O link público da rota (`None` nas rotas sem página pública; os
/// créditos mostram o link do álbum).
pub fn share_link(route: &Route) -> Option<String> {
    let (kind, id) = match route {
        Route::Album(id) | Route::AlbumCredits(id) => ("album", id.0.to_string()),
        Route::Playlist(id) => ("playlist", id.to_string()),
        Route::Mix(id) => ("mix", id.to_string()),
        Route::Artist(id) | Route::ArtistTopTracks(id) => ("artist", id.0.to_string()),
        _ => return None,
    };
    Some(format!("https://tidal.com/browse/{kind}/{id}"))
}

/// O Share: abre o modal de compartilhar com o link da página (o mesmo
/// do artista e dos menus — nunca copia direto).
pub fn share_button(id: &'static str, route: &Route) -> Option<Button> {
    let link = share_link(route)?;
    Some(
        captioned_button(id, icon("share", 20.0), messages::SHARE.text())
            .tooltip(messages::SHARE.text())
            .on_click(move |_, window, cx| {
                share_sheet::open_share_sheet(link.clone(), window, cx);
            }),
    )
}

/// O Créditos da página do álbum: abre a `Route::AlbumCredits`.
pub fn credits_button(id: &'static str, album: model::AlbumId, router: &Entity<Router>) -> Button {
    let router = router.clone();
    captioned_button(id, icon("music", 20.0), messages::CREDITS.text()).on_click(move |_, _, cx| {
        router.update(cx, |router, cx| {
            router.open(Route::AlbumCredits(album), cx);
        });
    })
}

/// Recarrega a página da rota, uma vez por pedido: o `Pages` guarda a
/// geração da leitura, então uma resposta velha não pisa na nova. A
/// página pronta fica na tela até a nova chegar. Numa playlist o cabeçalho
/// mostrado (editado por aqui) vale sobre a releitura.
pub fn refresh_page(pages: &Entity<Pages>, route: &Route, cx: &mut App) {
    pages.update(cx, |pages, cx| {
        let header = match route {
            Route::Playlist(id) => pages.playlist_header(id).cloned(),
            _ => None,
        };
        pages.refresh(route, header, cx);
    });
}

/// O More: *Refresh* e, abaixo dele, o menu do item da página (o mesmo do
/// card: álbum, playlist, artista ou mix).
pub(crate) fn more_button(
    id: &'static str,
    route: Route,
    pages: Entity<Pages>,
    menu: ItemMenu,
) -> AnyElement {
    use gpui_kit::component::menu::DropdownMenu;
    let menu = menu.with_refresh(move |cx| refresh_page(&pages, &route, cx));
    captioned_button(
        id,
        Icon::new(IconName::Ellipsis).with_size(px(20.0)),
        messages::MORE.text(),
    )
    .tooltip(messages::MORE.text())
    .dropdown_menu(move |popup, window, cx| menu.fill(popup, window, cx))
    .into_any_element()
}

#[cfg(test)]
mod tests;
