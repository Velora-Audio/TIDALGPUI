//! Os controles do cabeçalho que as páginas de álbum, playlist, mix,
//! Liked Songs e artista compartilham (b-paginas §4–§5, §12): o Play
//! (desligado numa vista sem faixa tocável), o Shuffle, o Share (copia o
//! link) e o More (Refresh + o menu do item).
//!
//! **Desvios do inventário** (tamanhos e legenda): os botões são os
//! `ghost` com ícone e legenda lado a lado do kit, como o coração e o
//! Follow, não os 80×48 com a legenda sob o ícone; os pills Play/Shuffle
//! seguem os botões do kit, não os 160×48 do egui.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{AnyElement, App, ClipboardItem, Entity, IntoElement, px};
use tidalgpui_model::PlaylistId;

use super::track_table::TrackTable;
use crate::pages::store::Pages;
use crate::router::Route;
use crate::shell::{icon, playlist_menu, toast};

/// O pill Play: toca o começo da vista; sem faixa tocável fica desligado.
pub fn play_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .primary()
        .label("Play")
        .icon(icon("play-filled", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.play_all(cx)));
    if !enabled {
        button = button.tooltip("No playable tracks in this view");
    }
    button
}

/// O botão Shuffle: liga o modo aleatório e toca o contexto.
pub fn shuffle_button(id: &'static str, table: &Entity<TrackTable>, cx: &App) -> Button {
    let enabled = table.read(cx).can_play(cx);
    let table = table.clone();
    let mut button = Button::new(id)
        .label("Shuffle")
        .icon(icon("shuffle", 14.0))
        .disabled(!enabled)
        .on_click(move |_, _, cx| table.update(cx, |table, cx| table.shuffle_all(cx)));
    if !enabled {
        button = button.tooltip("No playable songs in this view");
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
            .label("Share")
            .tooltip("Copy link")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                toast::info("Link copied", cx);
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

/// O More: *Refresh* e, numa playlist da conta, o menu dela (editar,
/// apagar, pasta).
pub fn more_button(
    id: &'static str,
    route: Route,
    pages: Entity<Pages>,
    playlist: Option<PlaylistId>,
) -> AnyElement {
    use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
    Button::new(id)
        .ghost()
        .icon(Icon::new(IconName::Ellipsis).with_size(px(20.0)))
        .tooltip("More")
        .dropdown_menu(move |menu, window, cx| {
            let pages = pages.clone();
            let route = route.clone();
            let menu = menu.item(PopupMenuItem::new("Refresh").on_click(move |_, _, cx| {
                refresh_page(&pages, &route, cx);
            }));
            match &playlist {
                Some(playlist) => playlist_menu::fill(menu.separator(), playlist, window, cx),
                None => menu,
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
