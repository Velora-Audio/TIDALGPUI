//! O menu de uma playlist da conta (clique direito na sidebar e o menu do
//! item da playlist, [`super::item_menu`]): *Move to folder*, *Edit playlist*, *Make private*/*Make public*
//! e *Delete playlist*, na ordem do TidalFast (`menus.rs:1625-1720`).
//!
//! *Make private*/*Make public* só aparece quando se sabe o que a playlist é;
//! sem saber, o menu pergunta ao TIDAL e se refaz com a resposta.

use std::rc::Rc;

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Context, Entity, Window, px};
use tidalgpui_model::PlaylistId;

use super::dialogs::{self, Request};
use super::icon;
use crate::messages;
use crate::playlists::{self, Playlists};

/// A largura do menu e a do submenu (o TIDAL: 240 e 200 com 4 de cada
/// lado para o conteúdo, `menus.rs:28-31` do TidalFast).
const MENU_WIDTH: f32 = 232.0;
const SUBMENU_WIDTH: f32 = 192.0;
/// Quantas pastas o "Recent" mostra.
const RECENT_FOLDERS: usize = 4;

/// As entradas que quem abre o menu acrescenta ao fim dele.
pub(super) type Extra = Rc<dyn Fn(PopupMenu, &mut App) -> PopupMenu>;

/// As entradas que quem abre o menu põe antes das da playlist (o menu do
/// item: cabeçalho, Play now, Add to playlist…); refeitas junto com elas.
pub(super) type Lead = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

pub(super) fn fill_with(
    menu: PopupMenu,
    id: &PlaylistId,
    extra: Extra,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    fill_around(menu, id, Rc::new(|menu, _, _| menu), extra, window, cx)
}

/// As entradas da playlist entre `lead` (antes) e `extra` (depois).
pub(super) fn fill_around(
    menu: PopupMenu,
    id: &PlaylistId,
    lead: Lead,
    extra: Extra,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(playlists) = playlists::shared(cx) else {
        let menu = lead(menu, window, cx);
        return extra(menu, cx);
    };
    playlists.update(cx, |playlists, cx| {
        playlists.ensure_visibility(id, cx);
        playlists.ensure_folders(cx);
    });
    // A visibilidade e as pastas que ainda vêm refazem o menu aberto.
    let watched = id.clone();
    let prepended = lead.clone();
    let appended = extra.clone();
    let mut shown = known(&playlists, id, cx);
    cx.observe_in(&playlists, window, move |menu, playlists, window, cx| {
        let now = known(&playlists, &watched, cx);
        if now == shown {
            return;
        }
        shown = now;
        menu.rebuild(window, cx, |menu, window, cx| {
            let menu = prepended(menu, window, cx);
            let menu = entries(menu, &watched, window, cx);
            appended(menu, cx)
        });
    })
    .detach();
    let menu = lead(menu, window, cx);
    let menu = entries(menu, id, window, cx);
    extra(menu, cx)
}

/// O que as entradas mostram do que pode chegar depois: a visibilidade e as
/// pastas.
fn known(playlists: &Entity<Playlists>, id: &PlaylistId, cx: &App) -> (Option<bool>, usize) {
    let playlists = playlists.read(cx);
    (playlists.visibility(id), playlists.folders().count())
}

fn entries(
    menu: PopupMenu,
    id: &PlaylistId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(playlists) = playlists::shared(cx) else {
        return menu;
    };
    let public = playlists.read(cx).visibility(id);
    let moved = id.clone();
    let edit = id.clone();
    let delete = id.clone();
    let mut menu = menu
        .min_w(px(MENU_WIDTH))
        .max_w(px(MENU_WIDTH))
        .submenu_with_icon(
            Some(icon("folder-plus", 16.0)),
            messages::MOVE_TO_FOLDER.text(),
            window,
            cx,
            move |sub, window, cx| folders(sub, &moved, window, cx),
        )
        .item(
            PopupMenuItem::new(messages::EDIT_PLAYLIST.text()).on_click(move |_, window, cx| {
                dialogs::show(Request::Edit(edit.clone()), window, cx);
            }),
        );
    if let Some(public) = public {
        let id = id.clone();
        let playlists = playlists.clone();
        menu = menu.item(
            PopupMenuItem::new(if public {
                messages::MAKE_PRIVATE.text()
            } else {
                messages::MAKE_PUBLIC.text()
            })
            .on_click(move |_, _, cx| {
                playlists.update(cx, |playlists, cx| {
                    playlists.set_public(id.clone(), !public, cx)
                });
            }),
        );
    }
    menu.item(
        PopupMenuItem::new(messages::DELETE_PLAYLIST.text()).on_click(move |_, window, cx| {
            dialogs::show(Request::ConfirmDelete(delete.clone()), window, cx);
        }),
    )
}

/// O submenu *Move to folder*.
fn folders(
    menu: PopupMenu,
    id: &PlaylistId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(playlists) = playlists::shared(cx) else {
        return menu;
    };
    let all: Vec<(String, String)> = playlists
        .read(cx)
        .folders()
        .map(|folder| (folder.id.clone(), folder.name.clone()))
        .collect();
    let create = id.clone();
    let root = id.clone();
    let root_store = playlists.clone();
    let mut menu = menu
        .min_w(px(SUBMENU_WIDTH))
        .max_w(px(SUBMENU_WIDTH))
        .item(
            PopupMenuItem::new(messages::CREATE_FOLDER.text())
                .icon(icon("folder-plus", 16.0))
                .on_click(move |_, window, cx| {
                    dialogs::show(
                        Request::NewFolder {
                            playlist: Some(create.clone()),
                        },
                        window,
                        cx,
                    );
                }),
        )
        .item(
            PopupMenuItem::new(messages::PLAYLISTS_TITLE.text()).on_click(move |_, _, cx| {
                root_store.update(cx, |playlists, cx| {
                    playlists.move_to_folder(root.clone(), None, cx)
                });
            }),
        );
    if all.is_empty() {
        return menu;
    }
    let every = all.clone();
    let id_of_all = id.clone();
    menu = menu
        .submenu(
            messages::SHOW_ALL_FOLDERS.text(),
            window,
            cx,
            move |sub, _, cx| folder_items(sub.scrollable(true), &id_of_all, &every, cx),
        )
        .separator()
        .label(messages::RECENT.text());
    let recent = &all[..all.len().min(RECENT_FOLDERS)];
    folder_items(menu, id, recent, cx)
}

fn folder_items(
    mut menu: PopupMenu,
    id: &PlaylistId,
    folders: &[(String, String)],
    cx: &App,
) -> PopupMenu {
    let Some(playlists) = playlists::shared(cx) else {
        return menu;
    };
    for (folder, name) in folders {
        let (folder, id, playlists) = (folder.clone(), id.clone(), playlists.clone());
        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
            playlists.update(cx, |playlists, cx| {
                playlists.move_to_folder(id.clone(), Some(folder.clone()), cx)
            });
        }));
    }
    menu
}
