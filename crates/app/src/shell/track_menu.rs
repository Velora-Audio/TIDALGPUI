//! O menu de contexto da faixa: UM construtor só, aberto pelo clique
//! direito (no ponteiro) e pelo botão `…` (ancorado nele), usado pelas
//! tabelas de faixas, pela player bar e pelo now playing.
//!
//! A ordem e as condições são as do menu de faixa do TidalFast
//! (`menus.rs:1084-1136`): *Play next*, *Add to queue*, *Remove from queue*,
//! *Add to playlist* (submenu), *Remove from playlist*, o coração da coleção,
//! *Go to track radio*, *Go to album*, *Credits*, *Go to artist* (submenu com
//! vários artistas) e *Copy link*.
//!
//! - A faixa que está tocando não tem *Play next* (o menu "tocando").
//! - Faixa bloqueada ou barrada pelo filtro de conteúdo não tem *Play next*
//!   nem *Add to queue* (regras 13 e 14 do `queue.md`).
//! - *Remove from queue* só em linha da fila manual (*Playing next*).
//! - *Go to album* some na página do próprio álbum.
//! - *Credits* fala da faixa em reprodução: só nela.
//! - *Remove from playlist* só na linha de uma playlist da conta.
//!
//! [`entries`] decide a lista a partir de fatos já lidos ([`Facts`]) e não
//! desenha nada; [`fill`] a transforma em `PopupMenu`. Save for later e
//! Download (F6) ainda não entram.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{
    ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem,
};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    App, ClipboardItem, Context, Entity, InteractiveElement, ParentElement, SharedString, Styled,
    Window, px,
};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, FavoriteItem, PlaylistId, TrackId};

use super::{icon, like, now_playing, playlist_picker, toast};
use crate::player::Player;
use crate::playlists;
use crate::router::{RadioSeed, Route, Router};
use crate::theme::palette::Palette;

#[cfg(test)]
mod tests;

/// A largura do menu (`menus.rs:1-11`).
const MENU_WIDTH: f32 = 240.0;

/// Uma entrada do menu, na ordem em que aparece.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    PlayNext,
    AddToQueue,
    /// A `n`-ésima linha de *Playing next* (a ocorrência que o motor remove).
    RemoveFromQueue(usize),
    /// O submenu "Add to playlist".
    AddToPlaylist,
    RemoveFromPlaylist,
    /// O coração da coleção; `liked` decide o rótulo.
    Like {
        liked: bool,
    },
    TrackRadio,
    GoToAlbum(AlbumId),
    Credits,
    /// Um artista: o item direto; vários: um submenu.
    GoToArtist(Vec<(ArtistId, String)>),
    CopyLink,
    /// "Don't play this" / "Allow this track" (só no menu da barra);
    /// `blocked` é o estado atual da faixa.
    Block {
        blocked: bool,
    },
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
    /// A página aberta (esconde o *Go to album* do próprio álbum).
    pub route: Route,
    /// `Some(blocked)` quando o menu oferece o bloqueio da faixa.
    pub block: Option<bool>,
    /// A linha é de uma playlist da conta: dá para tirá-la de lá.
    pub removable: bool,
}

impl Facts {
    pub(super) fn read(
        track: &model::Track,
        player: &Player,
        route: Route,
        liked: bool,
        offer_block: bool,
    ) -> Self {
        Self {
            playing: player.current_track() == Some(track.id),
            queueable: !player.row_greyed(track) && !player.is_blocked(track),
            liked,
            route,
            block: offer_block.then(|| player.track_blocked(track.id)),
            removable: false,
        }
    }
}

/// As entradas do menu da faixa; `queue_row` é `Some(n)` quando a linha é
/// a `n`-ésima da fila manual.
pub(super) fn entries(track: &model::Track, queue_row: Option<usize>, facts: &Facts) -> Vec<Entry> {
    let mut list = Vec::new();
    if !facts.playing && facts.queueable {
        list.push(Entry::PlayNext);
    }
    if facts.queueable {
        list.push(Entry::AddToQueue);
    }
    if let Some(occurrence) = queue_row {
        list.push(Entry::RemoveFromQueue(occurrence));
    }
    list.push(Entry::AddToPlaylist);
    if facts.removable {
        list.push(Entry::RemoveFromPlaylist);
    }
    list.push(Entry::Like { liked: facts.liked });
    list.push(Entry::TrackRadio);
    if let Some(album) = &track.album
        && facts.route != Route::Album(album.id)
    {
        list.push(Entry::GoToAlbum(album.id));
    }
    if facts.playing {
        list.push(Entry::Credits);
    }
    if !track.artists.is_empty() {
        list.push(Entry::GoToArtist(
            track
                .artists
                .iter()
                .map(|artist| (artist.id, artist.name.clone()))
                .collect(),
        ));
    }
    list.push(Entry::CopyLink);
    if let Some(blocked) = facts.block {
        list.push(Entry::Block { blocked });
    }
    list
}

/// Um menu de faixa: a faixa e o que o abre.
#[derive(Clone)]
pub(super) struct TrackMenu {
    pub track: model::Track,
    /// `Some(n)`: a linha é a `n`-ésima da fila manual.
    pub queue_row: Option<usize>,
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
        );
        facts.removable = self.playlist_row.as_ref().is_some_and(|row| {
            playlists::shared(cx).is_some_and(|playlists| playlists.read(cx).owns(&row.playlist))
        });
        let list = entries(track, self.queue_row, &facts);
        let mut menu = menu.min_w(px(MENU_WIDTH)).max_w(px(MENU_WIDTH));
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
                        "Add to playlist",
                        window,
                        cx,
                        move |sub, _, cx| playlist_picker::submenu(sub, &tracks, cx),
                    )
                }
                Entry::GoToArtist(artists) if artists.len() > 1 => {
                    let router = self.router.clone();
                    menu.submenu_with_icon(
                        Some(icon("mic", 16.0)),
                        "Go to artist",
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

    fn item(&self, entry: Entry) -> PopupMenuItem {
        let track = self.track.clone();
        let id = track.id;
        let player = self.player.clone();
        let router = self.router.clone();
        match entry {
            Entry::PlayNext => PopupMenuItem::new("Play next")
                .icon(icon("list-start", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| player.play_next(&track, cx));
                    toast::info("Added to queue", cx);
                }),
            Entry::AddToQueue => PopupMenuItem::new("Add to queue")
                .icon(icon("list-end", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| player.queue_track(&track, cx));
                    toast::info("Added to queue", cx);
                }),
            Entry::RemoveFromQueue(occurrence) => PopupMenuItem::new("Remove from queue")
                .icon(icon("list-x", 16.0))
                .on_click(move |_, _, cx| {
                    player.update(cx, |player, cx| player.remove_queued(id.0, occurrence, cx));
                }),
            // O submenu é montado no `fill`.
            Entry::AddToPlaylist => PopupMenuItem::new("Add to playlist"),
            Entry::RemoveFromPlaylist => {
                let row = self.playlist_row.clone();
                PopupMenuItem::new("Remove from playlist")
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
            Entry::TrackRadio => PopupMenuItem::new("Go to track radio")
                .icon(icon("radio", 16.0))
                .on_click(move |_, _, cx| {
                    open(&router, Route::Radio(RadioSeed::Track(id)), cx);
                }),
            Entry::GoToAlbum(album) => PopupMenuItem::new("Go to album")
                .icon(icon("disc-3", 16.0))
                .on_click(move |_, _, cx| open(&router, Route::Album(album), cx)),
            Entry::Credits => PopupMenuItem::new("Credits")
                .icon(icon("music", 16.0))
                .on_click(move |_, _, cx| now_playing::show_credits(cx)),
            Entry::GoToArtist(artists) => {
                let route = Route::Artist(artists[0].0);
                PopupMenuItem::new("Go to artist")
                    .icon(icon("mic", 16.0))
                    .on_click(move |_, _, cx| open(&router, route.clone(), cx))
            }
            Entry::CopyLink => PopupMenuItem::new("Copy link")
                .icon(icon("link", 16.0))
                .on_click(move |_, _, cx| copy_link(id, cx)),
            Entry::Block { blocked } => PopupMenuItem::new(if blocked {
                "Allow this track"
            } else {
                "Don't play this"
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

/// O grupo de uma entrada: entre grupos vai um separador.
fn group_of(entry: &Entry) -> u8 {
    match entry {
        Entry::PlayNext | Entry::AddToQueue | Entry::RemoveFromQueue(_) => 0,
        Entry::AddToPlaylist | Entry::RemoveFromPlaylist | Entry::Like { .. } => 1,
        Entry::TrackRadio | Entry::GoToAlbum(_) | Entry::Credits | Entry::GoToArtist(_) => 2,
        Entry::CopyLink => 3,
        Entry::Block { .. } => 4,
    }
}

fn open(router: &Entity<Router>, route: Route, cx: &mut App) {
    router.update(cx, |router, cx| router.open(route, cx));
}

/// O link público da faixa, via área de transferência.
pub(super) fn link(id: TrackId) -> String {
    format!("https://tidal.com/browse/track/{}", id.0)
}

fn copy_link(id: TrackId, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(link(id)));
    toast::info("Link copied", cx);
}

/// O clique direito: o menu abre no ponteiro. `element` precisa de id (a
/// chave do estado do menu).
pub(super) fn on_right_click<E>(element: E, menu: TrackMenu) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    element.context_menu(move |popup, window, cx| menu.fill(popup, window, cx))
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
        .tooltip("More")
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
