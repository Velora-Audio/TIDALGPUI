//! Os controles do cabeçalho que as páginas de álbum, playlist, mix,
//! Liked Songs e artista compartilham (b-paginas §4–§5, §12): o Play
//! (desligado numa vista sem faixa tocável), o Shuffle, o Share (copia o
//! link) e o More (Refresh + o menu do item, o mesmo dos cards).
//!
//! **Desvios do inventário** (tamanhos e legenda): os botões são os
//! `ghost` com ícone e legenda lado a lado do kit, como o coração e o
//! Follow, não os 80×48 com a legenda sob o ícone; os pills Play/Shuffle
//! seguem os botões do kit, não os 160×48 do egui.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};

use super::track_table::TrackTable;
use crate::messages;
use crate::pages::store::Pages;
use crate::router::Route;
use crate::shell::item_menu::ItemMenu;
use crate::shell::{icon, toast, with_text_style};
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

/// Os ids dos botões de uma linha de ações: a do cabeçalho e a da barra
/// fixa moram na mesma janela e não repetem ids.
#[derive(Clone, Copy)]
pub struct ActionIds {
    pub play: &'static str,
    pub shuffle: &'static str,
    pub like: &'static str,
    pub share: &'static str,
    pub more: &'static str,
}

/// A altura da barra fixa.
pub const STICKY_HEIGHT: f32 = 64.0;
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

/// A barra fixa de uma página de coleção: o título e a linha de ações
/// (os MESMOS botões do cabeçalho, com outros ids).
pub struct Sticky {
    pub title: String,
    pub actions: AnyElement,
}

/// O cabeçalho, que termina `header` pixels abaixo do topo da página, já
/// saiu da vista com `scrolled` pixels de rolagem?
pub fn sticky_visible(scrolled: f32, header: f32) -> bool {
    scrolled > header
}

/// A barra fixa, no topo da área de conteúdo, sobre a página: o título à
/// esquerda e as ações à direita. Bloqueia o ponteiro (nada passa por ela).
///
/// **Desvios do inventário** (b-paginas §22): 64 de altura, sem a capa de
/// 64 e a linha do autor, sem o véu da capa desfocada, sem o ajuste das
/// legendas por largura e sem o fade.
pub fn sticky_bar(sticky: Sticky, inset: f32, tidal: &Palette) -> AnyElement {
    let title = SharedString::from(sticky.title);
    h_flex()
        .id("sticky-bar")
        .test_support()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        // Sem espaço ao lado do título, as ações descem para outra linha.
        .min_h(px(STICKY_HEIGHT))
        .flex_wrap()
        .px(px(inset))
        .py(px(space::SCALE[2]))
        .gap_x(px(space::SCALE[4]))
        .items_center()
        .occlude()
        .bg(tidal.window_bg)
        .border_b_1()
        .border_color(tidal.divider_20)
        .child(
            with_text_style(
                div()
                    .id("sticky-title")
                    .aria_label(title.clone())
                    .test_support()
                    .flex_1()
                    .min_w(px(STICKY_TITLE_MIN))
                    .truncate()
                    .child(title),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        )
        .child(sticky.actions)
        .into_any_element()
}

/// O pill Play: toca o começo da vista; sem faixa tocável fica desligado.
pub fn play_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .primary()
        .label(messages::PLAY.text())
        .icon(icon("play-filled", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.play_all(cx)));
    if !enabled {
        button = button.tooltip(messages::NO_PLAYABLE_TRACKS.text());
    }
    button
}

/// O botão Shuffle: liga o modo aleatório e toca o contexto.
pub fn shuffle_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .label(messages::SHUFFLE.text())
        .icon(icon("shuffle", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.shuffle_all(cx)));
    if !enabled {
        button = button.tooltip(messages::NO_PLAYABLE_SONGS.text());
    }
    button
}

/// O link público da rota (`None` nas rotas sem página pública).
pub fn share_link(route: &Route) -> Option<String> {
    let (kind, id) = match route {
        Route::Album(id) => ("album", id.0.to_string()),
        Route::Playlist(id) => ("playlist", id.to_string()),
        Route::Mix(id) => ("mix", id.to_string()),
        Route::Artist(id) | Route::ArtistTopTracks(id) => ("artist", id.0.to_string()),
        _ => return None,
    };
    Some(format!("https://tidal.com/browse/{kind}/{id}"))
}

/// O Share: copia o link da página e avisa.
pub fn share_button(id: &'static str, route: &Route) -> Option<Button> {
    let link = share_link(route)?;
    Some(
        Button::new(id)
            .ghost()
            .icon(icon("share", 16.0))
            .label(messages::SHARE.text())
            .tooltip(messages::COPY_LINK.text())
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                toast::info(messages::LINK_COPIED.text(), cx);
            }),
    )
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
    Button::new(id)
        .ghost()
        .icon(Icon::new(IconName::Ellipsis).with_size(px(20.0)))
        .tooltip(messages::MORE.text())
        .dropdown_menu(move |popup, window, cx| menu.fill(popup, window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests;
