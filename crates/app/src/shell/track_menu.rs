//! O menu de contexto da faixa: UM construtor só, aberto pelo clique
//! direito (no ponteiro) e pelo botão `…` (ancorado nele), usado pelas
//! tabelas de faixas, pela player bar, pelo now playing e pela fila.
//!
//! A ordem e as condições são as do menu de faixa do TidalFast
//! (`menus.rs:1084-1136`): *Play next*, *Add to queue*, *Remove from queue*,
//! *Add to playlist* (submenu), *Remove from playlist*, o coração da coleção,
//! *Go to track radio*, *Go to album*, *Credits*, *Go to artist* (submenu com
//! vários artistas), *Share* (submenu com o aviso e o embed) e
//! *Download*/*Remove download*.
//!
//! - A faixa que está tocando não tem *Play next* (o menu "tocando").
//! - Faixa bloqueada ou barrada pelo filtro de conteúdo não tem *Play next*
//!   nem *Add to queue* (regras 13 e 14 do `queue.md`).
//! - *Remove from queue* só em linha futura da fila (regra 11): a de
//!   *Playing next* sai; a de *Next up* fica fora do contexto enquanto ele
//!   toca.
//! - *Go to album* some na página do próprio álbum.
//! - *Credits* fala da faixa em reprodução: só nela.
//! - *Remove from playlist* só na linha de uma playlist da conta.
//!
//! [`entries`] decide a lista a partir de fatos já lidos ([`Facts`]) e não
//! desenha nada; [`fill`] a transforma em `PopupMenu`.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{
    ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    App, ClipboardItem, Context, Entity, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, FavoriteItem, PlaylistId, TrackId};

use crate::messages;
use crate::save_later::SaveKey;

use super::pages::cards::cover_image;
use super::{icon, like, now_playing, playlist_picker, toast, with_text_style};
use crate::downloads;
use crate::player::Player;
use crate::playlists;
use crate::router::{RadioSeed, Route, Router};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::typography;

#[cfg(test)]
mod tests;

/// A largura do menu (`menus.rs:1-11`).
const MENU_WIDTH: f32 = 240.0;

/// A largura do submenu Compartilhar com o aviso (`menus.rs:32-33`).
const SHARE_WIDTH: f32 = 345.0;

/// A capa no cabeçalho do menu (`menus.rs`, a mesma do item).
const HEAD_COVER: f32 = 38.0;

/// Uma entrada do menu, na ordem em que aparece.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    PlayNext,
    AddToQueue,
    /// A linha da fila que o motor remove.
    RemoveFromQueue(QueueRow),
    /// O submenu "Add to playlist".
    AddToPlaylist,
    RemoveFromPlaylist,
    /// O coração da coleção; `liked` decide o rótulo.
    Like {
        liked: bool,
    },
    /// "Save for Later" / "Remove from Save for Later"; `saved` decide.
    SaveLater {
        saved: bool,
    },
    TrackRadio,
    GoToAlbum(AlbumId),
    Credits,
    /// Um artista: o item direto; vários: um submenu.
    GoToArtist(Vec<(ArtistId, String)>),
    /// O submenu "Share": o aviso do que qualquer um abre, o link e o
    /// código embed.
    Share,
    /// "Download" / "Remove download"; `requested`: guardada ou na fila.
    Download {
        requested: bool,
    },
    /// "Don't play this" / "Allow this track" (só no menu da barra);
    /// `blocked` é o estado atual da faixa.
    Block {
        blocked: bool,
    },
}

/// Uma linha futura da fila: a seção e qual ocorrência da faixa nela (de 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum QueueRow {
    PlayingNext(usize),
    NextUp(usize),
}

/// O que o menu precisa saber do mundo para decidir as entradas.
#[derive(Clone, Debug)]
pub(super) struct Facts {
    /// É a faixa da barra (tocando ou carregando).
    pub playing: bool,
    /// Pode entrar na fila: nem bloqueada, nem barrada pelo filtro.
    pub queueable: bool,
    /// A faixa está na coleção da conta.
    pub liked: bool,
    /// A faixa está em Salvar para depois.
    pub saved: bool,
    /// A página aberta (esconde o *Go to album* do próprio álbum).
    pub route: Route,
    /// `Some(blocked)` quando o menu oferece o bloqueio da faixa.
    pub block: Option<bool>,
    /// A linha é de uma playlist da conta: dá para tirá-la de lá.
    pub removable: bool,
    /// A faixa está guardada ou na fila de downloads.
    pub requested: bool,
}

impl Facts {
    pub(super) fn read(
        track: &model::Track,
        player: &Player,
        route: Route,
        liked: bool,
        offer_block: bool,
        cx: &App,
    ) -> Self {
        Self {
            playing: player.current_track() == Some(track.id),
            queueable: !player.row_greyed(track, cx) && !player.is_blocked(track),
            liked,
            route,
            block: offer_block.then(|| player.track_blocked(track.id)),
            removable: false,
            saved: false,
            requested: false,
        }
    }
}

/// As entradas do menu da faixa; `queue_row` é `Some` quando a linha é uma
/// das que ainda vêm na fila.
pub(super) fn entries(
    track: &model::Track,
    queue_row: Option<QueueRow>,
    facts: &Facts,
) -> Vec<Entry> {
    let mut list = Vec::new();
    if !facts.playing && facts.queueable {
        list.push(Entry::PlayNext);
    }
    if facts.queueable {
        list.push(Entry::AddToQueue);
    }
    if let Some(row) = queue_row {
        list.push(Entry::RemoveFromQueue(row));
    }
    list.push(Entry::AddToPlaylist);
    if facts.removable {
        list.push(Entry::RemoveFromPlaylist);
    }
    list.push(Entry::Like { liked: facts.liked });
    list.push(Entry::SaveLater { saved: facts.saved });
    list.push(Entry::TrackRadio);
    if let Some(album) = &track.album
        && facts.route != Route::Album(album.id)
    {
        list.push(Entry::GoToAlbum(album.id));
    }
    if facts.playing {
        list.push(Entry::Credits);
    }
    // Uma cópia guardada traz os nomes sem os ids (id 0): sem página.
    let artists: Vec<_> = track
        .artists
        .iter()
        .filter(|artist| artist.id.0 != 0)
        .map(|artist| (artist.id, artist.name.clone()))
        .collect();
    if !artists.is_empty() {
        list.push(Entry::GoToArtist(artists));
    }
    list.push(Entry::Share);
    list.push(Entry::Download {
        requested: facts.requested,
    });
    if let Some(blocked) = facts.block {
        list.push(Entry::Block { blocked });
    }
    list
}

/// Um menu de faixa: a faixa e o que o abre.
#[derive(Clone)]
pub(super) struct TrackMenu {
    pub track: model::Track,
    /// A linha da fila, quando o menu é de uma que ainda vem.
    pub queue_row: Option<QueueRow>,
    pub player: Entity<Player>,
    pub router: Entity<Router>,
    /// Oferece "Don't play this" (o menu da player bar).
    pub offer_block: bool,
    /// A linha é da página de uma playlist.
    pub playlist_row: Option<PlaylistRow>,
}

/// A linha `index` da página da playlist.
#[derive(Clone)]
pub(super) struct PlaylistRow {
    pub playlist: PlaylistId,
    pub index: usize,
}

impl TrackMenu {
    /// Monta o `PopupMenu` com as entradas deste instante (o estado é lido
    /// ao abrir).
    fn fill(&self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let track = &self.track;
        let mut facts = Facts::read(
            track,
            self.player.read(cx),
            self.router.read(cx).current().clone(),
            like::is_liked(&FavoriteItem::Track(track.id), cx),
            self.offer_block,
            cx,
        );
        facts.saved = like::save_key(&FavoriteItem::Track(track.id))
            .is_some_and(|key| like::is_saved(&key, cx));
        facts.requested = is_requested(track.id, cx);
        facts.removable = self.playlist_row.as_ref().is_some_and(|row| {
            playlists::shared(cx).is_some_and(|playlists| playlists.read(cx).owns(&row.playlist))
        });
        let list = entries(track, self.queue_row, &facts);
        let mut menu = menu
            .min_w(px(MENU_WIDTH))
            .max_w(px(MENU_WIDTH))
            .item(self.head())
            .separator();
        let mut previous = None;
        for entry in list {
            let group = group_of(&entry);
            if previous.is_some_and(|previous| previous != group) {
                menu = menu.separator();
            }
            previous = Some(group);
            menu = match entry {
                Entry::AddToPlaylist => {
                    let tracks = vec![track.clone()];
                    menu.submenu_with_icon(
                        Some(icon("list-plus", 16.0)),
                        messages::ADD_TO_PLAYLIST.text(),
                        window,
                        cx,
                        move |sub, _, cx| playlist_picker::submenu(sub, &tracks, cx),
                    )
                }
                Entry::Share => {
                    let id = track.id;
                    menu.submenu_with_icon(
                        Some(icon("share", 16.0)),
                        messages::SHARE.text(),
                        window,
                        cx,
                        move |sub, _, _| share_submenu(sub, id),
                    )
                }
                Entry::GoToArtist(artists) if artists.len() > 1 => {
                    let router = self.router.clone();
                    menu.submenu_with_icon(
                        Some(icon("mic", 16.0)),
                        messages::GO_TO_ARTIST.text(),
                        window,
                        cx,
                        move |mut sub, _, _| {
                            for (id, name) in &artists {
                                let router = router.clone();
                                let route = Route::Artist(*id);
                                sub = sub
                                    .item(PopupMenuItem::new(name.clone()).on_click(
                                        move |_, _, cx| open(&router, route.clone(), cx),
                                    ));
                            }
                            sub
                        },
                    )
                }
                entry => menu.item(self.item(entry)),
            };
        }
        menu
    }

    /// O cabeçalho: a capa 38, o título e os artistas. Não é clicável.
    fn head(&self) -> PopupMenuItem {
        let track = self.track.clone();
        PopupMenuItem::element(move |_, cx| {
            let tidal = cx.tidal().clone();
            let cover = track
                .album
                .as_ref()
                .and_then(|album| album.cover.as_ref())
                .map(|image| image.url(80, 80));
            h_flex()
                .id("track-menu-head")
                .test_support()
                .w_full()
                .h(px(54.0))
                .gap(px(12.0))
                .items_center()
                .child(cover_image(&cover, HEAD_COVER, false, &tidal))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            with_text_style(div().child(track.title.clone()), HEAD_TITLE)
                                .text_color(tidal.text_10)
                                .truncate(),
                        )
                        .child(
                            with_text_style(div().child(artist_names(&track)), HEAD_SUBTITLE)
                                .text_color(tidal.text_secondary)
                                .truncate(),
                        ),
                )
        })
        .disabled(true)
    }

    fn item(&self, entry: Entry) -> PopupMenuItem {
        let track = self.track.clone();
        let id = track.id;
        let player = self.player.clone();
        let router = self.router.clone();
        match entry {
            Entry::PlayNext => PopupMenuItem::new(messages::PLAY_NEXT.text())
                .icon(icon("list-start", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| player.play_next(&track, cx));
                    toast::info(messages::ADDED_TO_QUEUE.text(), cx);
                }),
            Entry::AddToQueue => PopupMenuItem::new(messages::ADD_TO_QUEUE.text())
                .icon(icon("list-end", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| player.queue_track(&track, cx));
                    toast::info(messages::ADDED_TO_QUEUE.text(), cx);
                }),
            Entry::RemoveFromQueue(row) => PopupMenuItem::new(messages::REMOVE_FROM_QUEUE.text())
                .icon(icon("list-x", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| match row {
                        QueueRow::PlayingNext(occurrence) => {
                            player.remove_queued(id.0, occurrence, cx)
                        }
                        QueueRow::NextUp(occurrence) => {
                            player.remove_from_queue(id.0, occurrence, cx)
                        }
                    });
                }),
            // O submenu é montado no `fill`.
            Entry::AddToPlaylist => PopupMenuItem::new(messages::ADD_TO_PLAYLIST.text()),
            Entry::RemoveFromPlaylist => {
                let row = self.playlist_row.clone();
                PopupMenuItem::new(messages::REMOVE_FROM_PLAYLIST.text())
                    .icon(icon("list-x", 16.0))
                    .on_click(move |_, _, cx| {
                        let (Some(row), Some(playlists)) = (&row, playlists::shared(cx)) else {
                            return;
                        };
                        playlists.update(cx, |playlists, cx| {
                            playlists.remove(row.playlist.clone(), row.index, cx)
                        });
                    })
            }
            Entry::Like { liked } => PopupMenuItem::new(like::heart_hint(liked))
                .icon(like::heart_icon(liked, 16.0))
                .on_click(move |_, _, cx| like::toggle(FavoriteItem::Track(id), cx)),
            Entry::SaveLater { saved } => PopupMenuItem::new(like::save_later_hint(saved))
                .icon(icon("bookmark", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(key) = like::save_key(&FavoriteItem::Track(id)) {
                        like::toggle_saved(key, cx);
                    }
                }),
            Entry::TrackRadio => PopupMenuItem::new(messages::GO_TO_TRACK_RADIO.text())
                .icon(icon("radio", 16.0))
                .on_click(move |_, _, cx| {
                    open(&router, Route::Radio(RadioSeed::Track(id)), cx);
                }),
            Entry::GoToAlbum(album) => PopupMenuItem::new(messages::GO_TO_ALBUM.text())
                .icon(icon("disc-3", 16.0))
                .on_click(move |_, _, cx| open(&router, Route::Album(album), cx)),
            Entry::Credits => PopupMenuItem::new(messages::CREDITS.text())
                .icon(icon("music", 16.0))
                .on_click(move |_, _, cx| now_playing::show_credits(cx)),
            Entry::GoToArtist(artists) => {
                let route = Route::Artist(artists[0].0);
                PopupMenuItem::new(messages::GO_TO_ARTIST.text())
                    .icon(icon("mic", 16.0))
                    .on_click(move |_, _, cx| open(&router, route.clone(), cx))
            }
            // O submenu é montado no `fill`.
            Entry::Share => PopupMenuItem::new(messages::SHARE.text()),
            Entry::Download { requested } => PopupMenuItem::new(like::download_label(requested))
                .icon(icon("arrow-down-to-line", 16.0))
                .on_click(move |_, _, cx| download(std::slice::from_ref(&track), requested, cx)),
            Entry::Block { blocked } => PopupMenuItem::new(if blocked {
                messages::ALLOW_TRACK.text()
            } else {
                messages::DONT_PLAY.text()
            })
            .icon(icon("ban", 16.0))
            .on_click(move |_, _, cx| {
                player.update(cx, |player, cx| {
                    if blocked {
                        player.unblock_track(id, cx)
                    } else {
                        player.dont_play_this(cx)
                    }
                });
            }),
        }
    }
}

/// O que o menu da seleção sabe do mundo.
#[derive(Clone, Debug)]
pub(super) struct PickedFacts {
    /// Alguma faixa escolhida pode entrar na fila (nem bloqueada, nem
    /// barrada pelo filtro).
    pub queueable: bool,
    /// As linhas são de uma playlist da conta.
    pub removable: bool,
    /// Todas as faixas escolhidas estão na coleção.
    pub all_liked: bool,
    /// Todas as faixas escolhidas estão em Salvar para depois.
    pub all_saved: bool,
    /// Todas as faixas escolhidas estão guardadas ou na fila.
    pub all_requested: bool,
}

/// As entradas do menu de várias faixas (menus.rs:1229-1310): Play next,
/// Add to playlist, Remove from playlist (só playlist da conta), a coleção
/// e o download para todas. Os plugins ficam de fora.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PickedEntry {
    PlayNext,
    AddToPlaylist,
    RemoveFromPlaylist,
    /// Tira todas da coleção (`all_liked`) ou põe as que faltam.
    Collection {
        all_liked: bool,
    },
    /// Tira todas de Salvar para depois (`all_saved`) ou põe as que faltam.
    SaveLater {
        all_saved: bool,
    },
    /// Tira os downloads de todas (`all_requested`) ou baixa as que faltam.
    Download {
        all_requested: bool,
    },
}

pub(super) fn picked_entries(facts: &PickedFacts) -> Vec<PickedEntry> {
    let mut list = Vec::new();
    if facts.queueable {
        list.push(PickedEntry::PlayNext);
    }
    list.push(PickedEntry::AddToPlaylist);
    if facts.removable {
        list.push(PickedEntry::RemoveFromPlaylist);
    }
    list.push(PickedEntry::Collection {
        all_liked: facts.all_liked,
    });
    list.push(PickedEntry::SaveLater {
        all_saved: facts.all_saved,
    });
    list.push(PickedEntry::Download {
        all_requested: facts.all_requested,
    });
    list
}

/// O título do menu da seleção: `1 track`, `3 tracks`.
pub(super) fn picked_label(count: usize) -> String {
    super::pages::selection::picked_label(count)
}

/// O menu das faixas escolhidas.
#[derive(Clone)]
pub(super) struct PickedMenu {
    /// As faixas escolhidas, na ordem exibida.
    pub tracks: Vec<model::Track>,
    pub player: Entity<Player>,
    /// A playlist da página e as linhas escolhidas nela (as posições da
    /// lista da fonte).
    pub playlist: Option<(PlaylistId, Vec<usize>)>,
    /// A playlist ainda não chegou inteira: o *Remove from playlist* fica
    /// desligado.
    pub loading: bool,
}

impl PickedMenu {
    fn fill(&self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let player = self.player.read(cx);
        let queueable: Vec<model::Track> = self
            .tracks
            .iter()
            .filter(|track| !player.row_greyed(track, cx) && !player.is_blocked(track))
            .cloned()
            .collect();
        let items: Vec<FavoriteItem> = self
            .tracks
            .iter()
            .map(|track| FavoriteItem::Track(track.id))
            .collect();
        let all_liked = items.iter().all(|item| like::is_liked(item, cx));
        let all_saved = items
            .iter()
            .filter_map(like::save_key)
            .all(|key| like::is_saved(&key, cx));
        let removable = self.playlist.as_ref().is_some_and(|(playlist, _)| {
            playlists::shared(cx).is_some_and(|playlists| playlists.read(cx).owns(playlist))
        });
        let list = picked_entries(&PickedFacts {
            queueable: !queueable.is_empty(),
            removable,
            all_liked,
            all_saved,
            all_requested: self.tracks.iter().all(|track| is_requested(track.id, cx)),
        });
        let label = picked_label(self.tracks.len());
        let mut menu = menu
            .min_w(px(MENU_WIDTH))
            .max_w(px(MENU_WIDTH))
            .item(
                PopupMenuItem::element(move |_, cx| {
                    let tidal = cx.tidal().clone();
                    with_text_style(
                        div()
                            .id("picked-menu-head")
                            .aria_label(label.clone())
                            .test_support()
                            .h(px(42.0))
                            .flex()
                            .items_center()
                            .child(label.clone()),
                        HEAD_TITLE,
                    )
                    .text_color(tidal.text_10)
                })
                .disabled(true),
            )
            .separator();
        let mut previous = None;
        for entry in list {
            let group = match entry {
                PickedEntry::PlayNext => 0,
                PickedEntry::AddToPlaylist
                | PickedEntry::RemoveFromPlaylist
                | PickedEntry::Collection { .. }
                | PickedEntry::SaveLater { .. }
                | PickedEntry::Download { .. } => 1,
            };
            if previous.is_some_and(|previous| previous != group) {
                menu = menu.separator();
            }
            previous = Some(group);
            menu = match entry {
                PickedEntry::PlayNext => {
                    let player = self.player.clone();
                    let tracks = queueable.clone();
                    menu.item(
                        PopupMenuItem::new(messages::PLAY_NEXT.text())
                            .icon(icon("list-start", 16.0))
                            .on_click(move |_, _, cx| {
                                // Cada uma entra na cabeça: de trás para a
                                // frente, para a ordem da seleção valer.
                                player.update(cx, |player, cx| {
                                    for track in tracks.iter().rev() {
                                        player.play_next(track, cx);
                                    }
                                });
                                toast::info(messages::ADDED_TO_QUEUE.text(), cx);
                            }),
                    )
                }
                PickedEntry::AddToPlaylist => {
                    let tracks = self.tracks.clone();
                    menu.submenu_with_icon(
                        Some(icon("list-plus", 16.0)),
                        messages::ADD_TO_PLAYLIST.text(),
                        window,
                        cx,
                        move |sub, _, cx| playlist_picker::submenu(sub, &tracks, cx),
                    )
                }
                PickedEntry::RemoveFromPlaylist if self.loading => menu.item(
                    PopupMenuItem::element(|_, cx| {
                        let tidal = cx.tidal().clone();
                        h_flex()
                            .id("picked-remove-loading")
                            .aria_label(messages::STILL_LOADING_REMOVE.text())
                            .tooltip(|window, cx| {
                                Tooltip::new(messages::STILL_LOADING_REMOVE.text())
                                    .build(window, cx)
                            })
                            .test_support()
                            .w_full()
                            .gap(px(8.0))
                            .items_center()
                            .child(icon("list-x", 16.0).text_color(tidal.text_30))
                            .child(
                                div()
                                    .text_color(tidal.text_30)
                                    .child(messages::REMOVE_FROM_PLAYLIST.text()),
                            )
                    })
                    .disabled(true),
                ),
                PickedEntry::RemoveFromPlaylist => {
                    let target = self.playlist.clone();
                    menu.item(
                        PopupMenuItem::new(messages::REMOVE_FROM_PLAYLIST.text())
                            .icon(icon("list-x", 16.0))
                            .on_click(move |_, _, cx| {
                                let (Some((playlist, rows)), Some(playlists)) =
                                    (&target, playlists::shared(cx))
                                else {
                                    return;
                                };
                                playlists.update(cx, |playlists, cx| {
                                    playlists.remove_many(playlist.clone(), rows.clone(), cx)
                                });
                            }),
                    )
                }
                PickedEntry::Collection { all_liked } => {
                    let items = items.clone();
                    menu.item(
                        PopupMenuItem::new(if all_liked {
                            messages::REMOVE_FROM_COLLECTION.text()
                        } else {
                            messages::ADD_TO_COLLECTION.text()
                        })
                        .icon(like::heart_icon(all_liked, 16.0))
                        .on_click(move |_, _, cx| {
                            // Só as que estão no estado errado mudam.
                            for item in &items {
                                if like::is_liked(item, cx) == all_liked {
                                    like::toggle(item.clone(), cx);
                                }
                            }
                        }),
                    )
                }
                PickedEntry::Download { all_requested } => {
                    let tracks = self.tracks.clone();
                    menu.item(
                        PopupMenuItem::new(like::download_label(all_requested))
                            .icon(icon("arrow-down-to-line", 16.0))
                            .on_click(move |_, _, cx| download(&tracks, all_requested, cx)),
                    )
                }
                PickedEntry::SaveLater { all_saved } => {
                    let keys: Vec<SaveKey> = items.iter().filter_map(like::save_key).collect();
                    menu.item(
                        PopupMenuItem::new(like::save_later_hint(all_saved))
                            .icon(icon("bookmark", 16.0))
                            .on_click(move |_, _, cx| {
                                // Só as que estão no estado errado mudam.
                                for key in &keys {
                                    if like::is_saved(key, cx) == all_saved {
                                        like::toggle_saved(key.clone(), cx);
                                    }
                                }
                            }),
                    )
                }
            };
        }
        menu
    }
}

/// O título do cabeçalho do menu da seleção: 14 semibold.
const HEAD_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A segunda linha do cabeçalho: 12 semibold.
const HEAD_SUBTITLE: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 16.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O grupo de uma entrada: entre grupos vai um separador.
fn group_of(entry: &Entry) -> u8 {
    match entry {
        Entry::PlayNext | Entry::AddToQueue | Entry::RemoveFromQueue(_) => 0,
        Entry::AddToPlaylist
        | Entry::RemoveFromPlaylist
        | Entry::Like { .. }
        | Entry::SaveLater { .. } => 1,
        Entry::TrackRadio | Entry::GoToAlbum(_) | Entry::Credits | Entry::GoToArtist(_) => 2,
        Entry::Share | Entry::Download { .. } => 3,
        Entry::Block { .. } => 4,
    }
}

fn open(router: &Entity<Router>, route: Route, cx: &mut App) {
    router.update(cx, |router, cx| router.open(route, cx));
}

/// A faixa está guardada ou na fila (`false` sem downloads).
fn is_requested(track: TrackId, cx: &App) -> bool {
    downloads::shared(cx).is_some_and(|downloads| downloads.read(cx).requested(track.0))
}

/// *Download*, ou *Remove download* quando as faixas já foram pedidas.
fn download(tracks: &[model::Track], requested: bool, cx: &mut App) {
    let Some(downloads) = downloads::shared(cx) else {
        return;
    };
    downloads.update(cx, |downloads, cx| {
        if requested {
            downloads.remove_tracks(tracks.iter().map(|track| track.id.0).collect(), cx)
        } else {
            downloads.download_tracks(tracks.to_vec(), cx)
        }
    });
}

/// O link público da faixa, via área de transferência.
pub(super) fn link(id: TrackId) -> String {
    format!("https://tidal.com/browse/track/{}", id.0)
}

fn copy_link(id: TrackId, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(link(id)));
    toast::info(messages::LINK_COPIED.text(), cx);
}

/// Os nomes dos artistas da faixa, juntos por vírgula.
fn artist_names(track: &model::Track) -> String {
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// O aviso do Compartilhar: o que qualquer um abre (`menus.rs:304-338`).
/// Não é clicável.
fn share_heading() -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let tidal = cx.tidal().clone();
        v_flex()
            .id("track-menu-share-heading")
            .test_support()
            .w_full()
            .gap(px(4.0))
            .py(px(8.0))
            .child(
                with_text_style(div().child(messages::SHARE_WITH_ANYONE.text()), HEAD_TITLE)
                    .text_color(tidal.text_10),
            )
            .child(
                with_text_style(div().child(messages::SHARE_NOTE.text()), HEAD_SUBTITLE)
                    .text_color(tidal.text_secondary),
            )
    })
    .disabled(true)
}

/// O submenu Compartilhar da faixa: o aviso, o link e o código embed
/// (`menus.rs:441-479`).
fn share_submenu(sub: PopupMenu, id: TrackId) -> PopupMenu {
    let link_id = id;
    let embed_id = id;
    sub.min_w(px(SHARE_WIDTH))
        .max_w(px(SHARE_WIDTH))
        .item(share_heading())
        .separator()
        .item(
            PopupMenuItem::new(messages::COPY_LINK.text())
                .icon(icon("link", 16.0))
                .on_click(move |_, _, cx| copy_link(link_id, cx)),
        )
        .item(
            PopupMenuItem::new(messages::COPY_EMBED.text())
                .icon(icon("code", 16.0))
                .on_click(move |_, _, cx| copy_embed(embed_id, cx)),
        )
}

/// O HTML que embute o player do TIDAL para a faixa (o `embed_code` do
/// `util.rs:272-289` do TidalFast): só faixa tem embed.
fn embed_code(id: TrackId) -> String {
    format!(
        "<iframe src=\"https://embed.tidal.com/tracks/{}\" width=\"500\" height=\"96\" allow=\"encrypted-media; fullscreen; clipboard-write https://embed.tidal.com; web-share\" sandbox=\"allow-same-origin allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox\" style=\"color-scheme: light dark\" title=\"TIDAL Embed Player\" />",
        id.0
    )
}

/// O código embed da faixa, via área de transferência.
fn copy_embed(id: TrackId, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(embed_code(id)));
    toast::info(messages::EMBED_COPIED.text(), cx);
}

/// O clique direito: o menu abre no ponteiro. `element` precisa de id (a
/// chave do estado do menu).
pub(super) fn on_right_click<E>(element: E, menu: TrackMenu) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    element.context_menu(move |popup, window, cx| menu.fill(popup, window, cx))
}

/// O clique direito de uma linha de tabela: o menu da seleção quando a
/// linha faz parte de uma seleção de várias (`picked` decide na hora de
/// abrir), senão o da faixa.
pub(super) fn on_right_click_picked<E>(
    element: E,
    menu: TrackMenu,
    picked: impl Fn(&App) -> Option<PickedMenu> + 'static,
) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    element.context_menu(move |popup, window, cx| match picked(cx) {
        Some(picked) => picked.fill(popup, window, cx),
        None => menu.fill(popup, window, cx),
    })
}

/// O `…` ("More"): o MESMO menu, ancorado no botão `trigger` (que traz o
/// id e o visual do dono). `on_open_change` avisa o dono (a linha mostra o
/// botão com o menu aberto).
pub(super) fn more_button(
    trigger: Button,
    menu: TrackMenu,
    on_open_change: impl Fn(bool, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    use gpui_kit::IntoElement;
    trigger
        .tooltip(messages::MORE.text())
        .dropdown_menu(move |popup, window, cx| menu.fill(popup, window, cx))
        .on_open_change(move |open, _, cx| on_open_change(*open, cx))
        .into_any_element()
}

/// O botão `…` das linhas: ghost 28×28 com o ícone `size`.
pub(super) fn row_trigger(id: impl Into<SharedString>, tidal: &Palette, size: f32) -> Button {
    Button::new(id.into())
        .ghost()
        .icon(
            Icon::new(IconName::Ellipsis)
                .with_size(px(size))
                .text_color(tidal.text_30),
        )
        .h(px(28.0))
        .w(px(28.0))
        .p_0()
        .rounded_full()
}
