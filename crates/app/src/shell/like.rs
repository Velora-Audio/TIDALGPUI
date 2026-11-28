//! Os controles de curtir e seguir das páginas: o coração do cabeçalho
//! (álbum, playlist, mix) e o Follow do artista. O da player bar e o das
//! linhas moram com elas; todos leem e escrevem em [`crate::favorites`].

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div,
};
use tidalgpui_model::{ArtistId, FavoriteItem};
use tidalgpui_tidal::save_later::SaveKind;

use super::icon;
use crate::favorites;
use crate::messages;
use crate::save_later::{self, SaveKey};
use crate::theme::ActiveTidalTheme;

#[cfg(test)]
mod tests;

/// Se o item está curtido (`false` fora da shell).
pub(super) fn is_liked(item: &FavoriteItem, cx: &App) -> bool {
    favorites::shared(cx).is_some_and(|favorites| favorites.read(cx).is_liked(item))
}

pub(super) fn toggle(item: FavoriteItem, cx: &mut App) {
    if let Some(favorites) = favorites::shared(cx) {
        favorites.update(cx, |favorites, cx| favorites.toggle(item, cx));
    }
}

/// A chave do item em Salvar para depois; `None` para o que a lista não
/// guarda (o mix).
pub(super) fn save_key(item: &FavoriteItem) -> Option<SaveKey> {
    Some(match item {
        FavoriteItem::Track(id) => (SaveKind::Track, id.0.to_string()),
        FavoriteItem::Album(id) => (SaveKind::Album, id.0.to_string()),
        FavoriteItem::Artist(id) => (SaveKind::Artist, id.0.to_string()),
        FavoriteItem::Playlist(id) => (SaveKind::Playlist, id.0.clone()),
        FavoriteItem::Mix(_) => return None,
    })
}

/// Se o item está em Salvar para depois (`false` fora da shell).
pub(super) fn is_saved(key: &SaveKey, cx: &App) -> bool {
    save_later::shared(cx).is_some_and(|save_later| save_later.read(cx).is_saved(key))
}

/// Guarda ou tira o item de Salvar para depois.
pub(super) fn toggle_saved(key: SaveKey, cx: &mut App) {
    if let Some(save_later) = save_later::shared(cx) {
        save_later.update(cx, |save_later, cx| save_later.toggle(key, cx));
    }
}

/// O rótulo do item de Salvar para depois, conforme o estado.
pub(super) fn save_later_hint(saved: bool) -> &'static str {
    if saved {
        messages::REMOVE_SAVE_FOR_LATER.text()
    } else {
        messages::SAVE_FOR_LATER.text()
    }
}

/// O rótulo do item de download, conforme a faixa ou a coleção.
pub(super) fn download_label(requested: bool) -> &'static str {
    if requested {
        messages::REMOVE_DOWNLOAD.text()
    } else {
        messages::DOWNLOAD.text()
    }
}

/// A dica do coração, que também é o rótulo acessível dele.
pub(super) fn heart_hint(liked: bool) -> &'static str {
    if liked {
        messages::REMOVE_FROM_COLLECTION.text()
    } else {
        messages::ADD_TO_COLLECTION.text()
    }
}

pub(super) fn heart_icon(liked: bool, size: f32) -> Icon {
    icon(if liked { "heart-filled" } else { "heart" }, size)
}

/// Um botão com o rótulo acessível num invólucro `{id}-state`, que é por
/// onde os testes leem o estado.
pub(super) fn labelled(
    id: impl Into<SharedString>,
    label: &'static str,
    button: Button,
) -> gpui_kit::Div {
    let id: SharedString = id.into();
    div().child(
        div()
            .id(SharedString::from(format!("{id}-state")))
            .aria_label(label)
            .test_support()
            .child(button),
    )
}

/// O coração do cabeçalho de uma página: "Add" / "Added".
pub(super) fn header_heart(id: &'static str, item: FavoriteItem, cx: &App) -> AnyElement {
    let liked = is_liked(&item, cx);
    let mut icon = heart_icon(liked, 16.0);
    if liked {
        icon = icon.text_color(cx.tidal().accent);
    }
    let button = Button::new(id)
        .ghost()
        .icon(icon)
        .label(if liked {
            messages::ADDED.text()
        } else {
            messages::ADD.text()
        })
        .tooltip(heart_hint(liked))
        .on_click(move |_, _, cx| toggle(item.clone(), cx));
    labelled(id, heart_hint(liked), button).into_any_element()
}

/// O Follow do artista: "Follow" / "Following" (o único controle em ciano).
pub(super) fn follow_button(element: &'static str, id: ArtistId, cx: &App) -> AnyElement {
    let item = FavoriteItem::Artist(id);
    let following = is_liked(&item, cx);
    let (name, caption) = if following {
        (IconName::Check, messages::FOLLOWING.text())
    } else {
        (IconName::Plus, messages::FOLLOW.text())
    };
    let mut icon = Icon::new(name).with_size(gpui_kit::px(16.0));
    if following {
        icon = icon.text_color(cx.tidal().accent);
    }
    let button = Button::new(element)
        .ghost()
        .icon(icon)
        .label(caption)
        .on_click(move |_, _, cx| toggle(item.clone(), cx));
    labelled(element, caption, button).into_any_element()
}
