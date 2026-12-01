//! O menu de contexto dos itens de catálogo — álbum, playlist, artista e
//! mix —, irmão do [`super::track_menu`]: UM construtor só, aberto pelo
//! clique direito do card (no ponteiro), pelo `…` do card (ancorado nele) e
//! pelo More do cabeçalho da página.
//!
//! A ordem e as condições dos menus (inventário c-reproducao §14):
//!
//! - **Álbum**: *Play now*, *Play next*, *Add to queue*, *Add to playlist*,
//!   o coração da coleção, *Go to artist*, *Share*, *Download*,
//!   *Credits*.
//! - **Playlist**: *Play now*, *Shuffle*, *Play next*, *Add to playlist* e,
//!   da conta, o bloco de [`super::playlist_menu`] (*Move to folder*, *Edit
//!   playlist*, *Make private*/*Make public*, *Delete playlist*); de outra
//!   conta, *Follow*/*Unfollow*; *Share* e *Download*.
//! - **Artista**: *Bio*, *Go to artist radio*, *Block*/*Unblock*, *Credits*,
//!   *Follow*/*Unfollow*, *Share*.
//! - **Mix**: *Play next*, *Add to playlist*, o coração da coleção,
//!   *Share*, *Download*.
//!
//! *Download* (ou *Remove download*) mantém a coleção inteira baixada
//! ([`crate::downloads`]).
//!
//! Fora (ainda): o download de um artista (a loja não guarda coleções de
//! artista), os colaboradores, o embed e os plugins. *Credits* de um álbum abre a página dele, que já lista os
//! créditos; o de um artista abre a página dele. *Bio* abre a página do
//! artista com o "About" inteiro à vista.
//!
//! Um contexto inteiro entra na fila de uma vez ([`Player::queue_context`])
//! e o submenu *Add to playlist* lê o contexto inteiro quando é mostrado:
//! enquanto ele não chega, mostra "Loading…".
//!
//! [`entries`] decide a lista a partir de fatos já lidos ([`Facts`]) e não
//! desenha nada; [`ItemMenu::fill`] a transforma em `PopupMenu`.

use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{
    ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div, px,
};
use tidalgpui_library::{CollectionKind, CollectionRef};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, FavoriteItem, MixId, PlaylistId};

use super::pages::artist;
use super::pages::cards::cover_image;
use super::pages::header::share_link;
use super::pages::track_table::format_duration;
use super::{icon, like, playlist_menu, playlist_picker, share_sheet, with_text_style};
use crate::downloads;
use crate::messages;
use crate::player::{PlayContext, Player};
use crate::playlists;
use crate::router::{RadioSeed, Route, Router};
use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::typography;

/// A largura do menu (`menus.rs:1-11`).
const MENU_WIDTH: f32 = 240.0;
/// O lado do ícone do cabeçalho.
const HEAD_ICON: f32 = 38.0;

/// Sobre o que o menu fala: o mínimo que o cabeçalho e as entradas usam.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Subject {
    Album {
        id: AlbumId,
        title: String,
        artists: Vec<(ArtistId, String)>,
        /// A capa 80 para o cabeçalho (`None` sem imagem).
        cover: Option<String>,
    },
    Playlist {
        id: PlaylistId,
        title: String,
        tracks: u32,
        duration_secs: u32,
        /// A capa 80 para o cabeçalho (a quadrada vence a larga).
        cover: Option<String>,
    },
    Artist {
        id: ArtistId,
        name: String,
        /// A foto 80 para o cabeçalho (desenhada redonda).
        cover: Option<String>,
    },
    Mix {
        id: MixId,
        title: String,
        subtitle: Option<String>,
        /// A capa para o cabeçalho (a URL que o catálogo manda).
        cover: Option<String>,
    },
}

impl Subject {
    pub(crate) fn album(album: &model::Album) -> Self {
        Self::Album {
            id: album.id,
            title: album.title.clone(),
            artists: album
                .artists
                .iter()
                .map(|artist| (artist.id, artist.name.clone()))
                .collect(),
            cover: album.cover.as_ref().map(|image| image.url(80, 80)),
        }
    }

    pub(crate) fn playlist(playlist: &model::Playlist) -> Self {
        Self::Playlist {
            id: playlist.id.clone(),
            title: playlist.title.clone(),
            tracks: playlist.number_of_tracks,
            duration_secs: playlist.duration_secs,
            cover: playlist
                .square_image
                .as_ref()
                .or(playlist.image.as_ref())
                .map(|image| image.url(80, 80)),
        }
    }

    pub(crate) fn artist(artist: &model::Artist) -> Self {
        Self::Artist {
            id: artist.id,
            name: artist.name.clone(),
            cover: artist.picture.as_ref().map(|image| image.url(80, 80)),
        }
    }

    pub(crate) fn mix(mix: &model::Mix) -> Self {
        Self::Mix {
            id: mix.id.clone(),
            title: mix.title.clone(),
            subtitle: mix.subtitle.clone(),
            cover: mix.image_url.clone(),
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Album { title, .. } | Self::Playlist { title, .. } | Self::Mix { title, .. } => {
                title
            }
            Self::Artist { name, .. } => name,
        }
    }

    /// O que a segunda linha do cabeçalho diz.
    fn subtitle(&self) -> String {
        match self {
            Self::Album { artists, .. } => artists
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            Self::Playlist {
                tracks,
                duration_secs,
                ..
            } => messages::PLAYLIST_ITEMS.fill(
                u64::from(*tracks),
                &[("duration", &format_duration(*duration_secs))],
            ),
            Self::Artist { .. } => messages::ARTIST.text().into(),
            Self::Mix { subtitle, .. } => subtitle.clone().unwrap_or_default(),
        }
    }

    fn head_icon(&self) -> &'static str {
        match self {
            Self::Album { .. } => "disc-3",
            Self::Playlist { .. } => "list-music",
            Self::Artist { .. } => "mic",
            Self::Mix { .. } => "radio",
        }
    }

    pub(crate) fn route(&self) -> Route {
        match self {
            Self::Album { id, .. } => Route::Album(*id),
            Self::Playlist { id, .. } => Route::Playlist(id.clone()),
            Self::Artist { id, .. } => Route::Artist(*id),
            Self::Mix { id, .. } => Route::Mix(id.clone()),
        }
    }

    /// O contexto que toca e enfileira (o artista não tem).
    fn context(&self) -> Option<PlayContext> {
        match self {
            Self::Album { id, .. } => Some(PlayContext::Album(*id)),
            Self::Playlist { id, .. } => Some(PlayContext::Playlist(id.clone())),
            Self::Mix { id, .. } => Some(PlayContext::Mix(id.clone())),
            Self::Artist { .. } => None,
        }
    }

    /// A coleção que o *Download* mantém (o artista não tem).
    fn collection(&self) -> Option<CollectionRef> {
        Some(match self {
            Self::Album { id, .. } => CollectionRef::new(CollectionKind::Album, id.to_string()),
            Self::Playlist { id, .. } => CollectionRef::new(CollectionKind::Playlist, id.0.clone()),
            Self::Mix { id, .. } => CollectionRef::new(CollectionKind::Mix, id.0.clone()),
            Self::Artist { .. } => return None,
        })
    }

    fn favorite(&self) -> FavoriteItem {
        match self {
            Self::Album { id, .. } => FavoriteItem::Album(*id),
            Self::Playlist { id, .. } => FavoriteItem::Playlist(id.clone()),
            Self::Artist { id, .. } => FavoriteItem::Artist(*id),
            Self::Mix { id, .. } => FavoriteItem::Mix(id.clone()),
        }
    }
}

/// Uma entrada do menu, na ordem em que aparece.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    PlayNow,
    Shuffle,
    PlayNext,
    AddToQueue,
    /// O submenu "Add to playlist".
    AddToPlaylist,
    /// O coração da coleção (álbum, mix); `liked` decide o rótulo.
    Collection {
        liked: bool,
    },
    /// "Save for Later" (álbum, playlist da conta, artista); `saved` decide o
    /// rótulo.
    SaveLater {
        saved: bool,
    },
    /// "Follow" / "Unfollow" (artista, playlist de outra conta).
    Follow {
        following: bool,
    },
    /// O bloco da playlist da conta ([`playlist_menu`]).
    OwnPlaylist,
    /// Um artista: o item direto; vários: um submenu.
    GoToArtist(Vec<(ArtistId, String)>),
    ArtistRadio,
    /// "Block" / "Unblock"; `blocked` é o estado atual.
    Block {
        blocked: bool,
    },
    /// Compartilhar: abre o modal com o link da página do item.
    Share,
    /// "Download" / "Remove download" da coleção; `kept`: já é mantida.
    Download {
        kept: bool,
    },
    Credits,
    /// A biografia, no "About" da página do artista.
    Bio,
}

/// O que o menu precisa saber do mundo para decidir as entradas.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts {
    /// O item está na coleção da conta (curtido/seguido).
    pub liked: bool,
    /// O item está em Salvar para depois.
    pub saved: bool,
    /// A playlist é da conta.
    pub owned: bool,
    /// O artista está bloqueado.
    pub blocked: bool,
    /// A coleção é mantida baixada.
    pub kept: bool,
}

/// As entradas do menu do item.
pub(super) fn entries(subject: &Subject, facts: &Facts) -> Vec<Entry> {
    match subject {
        Subject::Album { artists, .. } => {
            let mut list = vec![
                Entry::PlayNow,
                Entry::PlayNext,
                Entry::AddToQueue,
                Entry::AddToPlaylist,
                Entry::Collection { liked: facts.liked },
                Entry::SaveLater { saved: facts.saved },
            ];
            if !artists.is_empty() {
                list.push(Entry::GoToArtist(artists.clone()));
            }
            list.push(Entry::Share);
            list.push(Entry::Download { kept: facts.kept });
            list.push(Entry::Credits);
            list
        }
        Subject::Playlist { .. } => {
            let mut list = vec![
                Entry::PlayNow,
                Entry::Shuffle,
                Entry::PlayNext,
                Entry::AddToPlaylist,
            ];
            if facts.owned {
                list.push(Entry::SaveLater { saved: facts.saved });
                list.push(Entry::OwnPlaylist);
            } else {
                list.push(Entry::Follow {
                    following: facts.liked,
                });
            }
            list.push(Entry::Share);
            list.push(Entry::Download { kept: facts.kept });
            list
        }
        Subject::Artist { .. } => vec![
            Entry::Bio,
            Entry::ArtistRadio,
            Entry::Block {
                blocked: facts.blocked,
            },
            Entry::Credits,
            Entry::Follow {
                following: facts.liked,
            },
            Entry::SaveLater { saved: facts.saved },
            Entry::Share,
        ],
        Subject::Mix { .. } => vec![
            Entry::PlayNext,
            Entry::AddToPlaylist,
            Entry::Collection { liked: facts.liked },
            Entry::Share,
            Entry::Download { kept: facts.kept },
        ],
    }
}

/// O grupo de uma entrada: entre grupos vai um separador.
fn group_of(entry: &Entry) -> u8 {
    match entry {
        Entry::PlayNow | Entry::Shuffle | Entry::PlayNext | Entry::AddToQueue => 0,
        Entry::AddToPlaylist
        | Entry::Collection { .. }
        | Entry::SaveLater { .. }
        | Entry::Follow { .. }
        | Entry::Block { .. }
        | Entry::OwnPlaylist => 1,
        Entry::GoToArtist(_) | Entry::ArtistRadio | Entry::Bio => 2,
        Entry::Share | Entry::Download { .. } | Entry::Credits => 3,
    }
}

/// As faixas do contexto, lidas quando o submenu *Add to playlist* aparece.
struct Tracks {
    context: Option<PlayContext>,
    player: Entity<Player>,
    asked: bool,
    /// `Some(None)`: a leitura falhou.
    read: Option<Option<Vec<model::Track>>>,
}

impl Tracks {
    /// Começa a leitura, uma vez só.
    fn load(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let read = self
            .context
            .clone()
            .and_then(|context| self.player.read(cx).read_context(context, cx));
        let Some(read) = read else {
            self.read = Some(None);
            cx.notify();
            return;
        };
        cx.spawn(async move |this, cx| {
            let loaded = read.await;
            let _ = this.update(cx, |tracks, cx| {
                tracks.read = Some(loaded);
                cx.notify();
            });
        })
        .detach();
    }
}

/// O que o *Refresh* do More faz.
type Refresh = Rc<dyn Fn(&mut App)>;

/// O que a sidebar anexa no fim do menu da playlist (fixar).
type Trailer = Rc<dyn Fn(PopupMenu, &mut App) -> PopupMenu>;

/// Um menu de item: sobre o que fala e o que o abre.
#[derive(Clone)]
pub(crate) struct ItemMenu {
    pub subject: Subject,
    pub player: Entity<Player>,
    pub router: Entity<Router>,
    /// O More do cabeçalho de uma página abre o menu com *Refresh* na frente.
    refresh: Option<Refresh>,
    /// O que a sidebar anexa no fim do menu da playlist (fixar), inclusive
    /// quando o bloco da playlist se refaz sozinho.
    trailer: Option<Trailer>,
}

impl ItemMenu {
    pub(crate) fn new(subject: Subject, player: &Entity<Player>, router: &Entity<Router>) -> Self {
        Self {
            subject,
            player: player.clone(),
            router: router.clone(),
            refresh: None,
            trailer: None,
        }
    }

    /// Põe *Refresh* (e um separador) antes do cabeçalho do menu.
    pub(crate) fn with_refresh(mut self, refresh: impl Fn(&mut App) + 'static) -> Self {
        self.refresh = Some(Rc::new(refresh));
        self
    }

    /// Anexa `trailer` no fim do menu (a sidebar põe o fixar da playlist).
    pub(crate) fn with_trailer(
        mut self,
        trailer: impl Fn(PopupMenu, &mut App) -> PopupMenu + 'static,
    ) -> Self {
        self.trailer = Some(Rc::new(trailer));
        self
    }

    /// O fim do menu com o trailer da sidebar (que pode não existir).
    fn end(&self, menu: PopupMenu, cx: &mut App) -> PopupMenu {
        match self.trailer.clone() {
            Some(trailer) => trailer(menu.separator(), cx),
            None => menu,
        }
    }

    fn facts(&self, cx: &App) -> Facts {
        let liked = like::is_liked(&self.subject.favorite(), cx);
        let saved =
            like::save_key(&self.subject.favorite()).is_some_and(|key| like::is_saved(&key, cx));
        let kept = self.subject.collection().is_some_and(|collection| {
            downloads::shared(cx).is_some_and(|downloads| downloads.read(cx).keeps(&collection))
        });
        match &self.subject {
            Subject::Playlist { id, .. } => Facts {
                liked,
                saved,
                owned: playlists::shared(cx).is_some_and(|playlists| playlists.read(cx).owns(id)),
                blocked: false,
                kept,
            },
            Subject::Artist { id, .. } => Facts {
                liked,
                saved,
                owned: false,
                blocked: self.player.read(cx).artist_blocked(*id),
                kept,
            },
            _ => Facts {
                liked,
                saved,
                kept,
                ..Facts::default()
            },
        }
    }

    /// Monta o `PopupMenu` com as entradas deste instante (o estado é lido
    /// ao abrir).
    pub(crate) fn fill(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let list = entries(&self.subject, &self.facts(cx));
        let tracks = list
            .contains(&Entry::AddToPlaylist)
            .then(|| self.tracks(cx));
        let Subject::Playlist { id, .. } = &self.subject else {
            let menu = self.render(menu, &list, true, tracks.as_ref(), window, cx);
            return self.end(menu, cx);
        };
        let Some(split) = list.iter().position(|entry| *entry == Entry::OwnPlaylist) else {
            let menu = self.render(menu, &list, true, tracks.as_ref(), window, cx);
            return self.end(menu, cx);
        };
        // A playlist da conta: o bloco dela se refaz sozinho (visibilidade,
        // pastas), então o que vem antes e depois vai como funções (o fim
        // leva o trailer da sidebar junto).
        let (before, after) = (list[..split].to_vec(), list[split + 1..].to_vec());
        let lead = {
            let (this, tracks) = (self.clone(), tracks.clone());
            Rc::new(
                move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                    this.render(menu, &before, true, tracks.as_ref(), window, cx)
                        .separator()
                },
            )
        };
        let extra = {
            let this = self.clone();
            Rc::new(move |menu: PopupMenu, cx: &mut App| {
                let menu = this.tail(menu.separator(), &after);
                this.end(menu, cx)
            })
        };
        playlist_menu::fill_around(menu, id, lead, extra, window, cx)
    }

    /// As entradas que não precisam de janela (o fim do menu da playlist).
    fn tail(&self, mut menu: PopupMenu, list: &[Entry]) -> PopupMenu {
        for entry in list {
            menu = menu.item(self.item(entry.clone()));
        }
        menu
    }

    /// A leitura das faixas do contexto para o *Add to playlist*.
    fn tracks(&self, cx: &mut Context<PopupMenu>) -> Entity<Tracks> {
        let context = self.subject.context();
        let player = self.player.clone();
        cx.new(|_| Tracks {
            context,
            player,
            asked: false,
            read: None,
        })
    }

    fn render(
        &self,
        menu: PopupMenu,
        list: &[Entry],
        lead: bool,
        tracks: Option<&Entity<Tracks>>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let mut menu = menu.min_w(px(MENU_WIDTH)).max_w(px(MENU_WIDTH));
        if lead {
            if let Some(refresh) = self.refresh.clone() {
                menu = menu
                    .item(
                        PopupMenuItem::new(messages::REFRESH.text())
                            .on_click(move |_, _, cx| refresh(cx)),
                    )
                    .separator();
            }
            menu = menu.item(self.head()).separator();
        }
        let mut previous = None;
        for entry in list {
            // O menu do artista é um bloco só até o compartilhar.
            let group = match &self.subject {
                Subject::Artist { .. } if *entry != Entry::Share => 2,
                _ => group_of(entry),
            };
            if previous.is_some_and(|previous| previous != group) {
                menu = menu.separator();
            }
            previous = Some(group);
            menu = match entry {
                Entry::AddToPlaylist => {
                    let Some(tracks) = tracks.cloned() else {
                        continue;
                    };
                    menu.submenu_with_icon(
                        Some(icon("list-plus", 16.0)),
                        messages::ADD_TO_PLAYLIST.text(),
                        window,
                        cx,
                        move |sub, window, cx| add_to_playlist(sub, &tracks, window, cx),
                    )
                }
                Entry::GoToArtist(artists) if artists.len() > 1 => {
                    let router = self.router.clone();
                    let artists = artists.clone();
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
                entry => menu.item(self.item(entry.clone())),
            };
        }
        menu
    }

    /// O cabeçalho: a capa do álbum (o `img` 38), senão o ícone (redondo
    /// no artista), o título e a segunda linha. Não é clicável.
    fn head(&self) -> PopupMenuItem {
        let (icon_name, title, subtitle, cover) = (
            self.subject.head_icon(),
            self.subject.title().to_string(),
            self.subject.subtitle(),
            match &self.subject {
                Subject::Album { cover, .. }
                | Subject::Playlist { cover, .. }
                | Subject::Artist { cover, .. }
                | Subject::Mix { cover, .. } => cover.clone(),
            },
        );
        let round = matches!(self.subject, Subject::Artist { .. });
        PopupMenuItem::element(move |_, cx| {
            let tidal = cx.tidal().clone();
            h_flex()
                .id("item-menu-head")
                .test_support()
                .w_full()
                .h(px(54.0))
                .gap(px(12.0))
                .items_center()
                .child(match &cover {
                    Some(_) => div()
                        .id("item-menu-head-cover")
                        .test_support()
                        .flex_shrink_0()
                        .child(cover_image(&cover, HEAD_ICON, round, &tidal)),
                    None => div()
                        .id("item-menu-head-icon")
                        .test_support()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(HEAD_ICON))
                        .flex_shrink_0()
                        .bg(tidal.surface_10)
                        .when(round, |icon| icon.rounded_full())
                        .when(!round, |icon| icon.rounded(px(2.0)))
                        .child(icon(icon_name, 20.0).text_color(tidal.text_10)),
                })
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            with_text_style(div().child(title.clone()), HEAD_TITLE)
                                .text_color(tidal.text_10)
                                .truncate(),
                        )
                        .child(
                            with_text_style(div().child(subtitle.clone()), HEAD_SUBTITLE)
                                .text_color(tidal.text_secondary)
                                .truncate(),
                        ),
                )
        })
        .disabled(true)
    }

    fn item(&self, entry: Entry) -> PopupMenuItem {
        let subject = self.subject.clone();
        let player = self.player.clone();
        let router = self.router.clone();
        let name = subject.title().to_string();
        let context = subject.context();
        match entry {
            Entry::PlayNow => PopupMenuItem::new(messages::PLAY_NOW.text())
                .icon(icon("play-filled", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(context) = context.clone() {
                        player.update(cx, |player, cx| {
                            player.play_whole_context(context, name.clone(), cx)
                        });
                    }
                }),
            Entry::Shuffle => PopupMenuItem::new(messages::SHUFFLE.text())
                .icon(icon("shuffle", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(context) = context.clone() {
                        player.update(cx, |player, cx| {
                            player.set_shuffle(true, cx);
                            player.play_whole_context(context, name.clone(), cx)
                        });
                    }
                }),
            Entry::PlayNext => PopupMenuItem::new(messages::PLAY_NEXT.text())
                .icon(icon("list-start", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(context) = context.clone() {
                        player.update(cx, |player, cx| {
                            player.queue_context(context, name.clone(), true, cx)
                        });
                    }
                }),
            Entry::AddToQueue => PopupMenuItem::new(messages::ADD_TO_QUEUE.text())
                .icon(icon("list-end", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(context) = context.clone() {
                        player.update(cx, |player, cx| {
                            player.queue_context(context, name.clone(), false, cx)
                        });
                    }
                }),
            // O submenu é montado no `render`.
            Entry::AddToPlaylist => PopupMenuItem::new(messages::ADD_TO_PLAYLIST.text()),
            // O bloco da playlist é montado no `fill`.
            Entry::OwnPlaylist => PopupMenuItem::new(messages::EDIT_PLAYLIST.text()),
            Entry::Collection { liked } => PopupMenuItem::new(like::heart_hint(liked))
                .icon(like::heart_icon(liked, 16.0))
                .on_click(move |_, _, cx| like::toggle(subject.favorite(), cx)),
            Entry::SaveLater { saved } => PopupMenuItem::new(like::save_later_hint(saved))
                .icon(icon("bookmark", 16.0))
                .on_click(move |_, _, cx| {
                    if let Some(key) = like::save_key(&subject.favorite()) {
                        like::toggle_saved(key, cx);
                    }
                }),
            Entry::Follow { following } => PopupMenuItem::new(if following {
                messages::UNFOLLOW.text()
            } else {
                messages::FOLLOW.text()
            })
            .icon(like::heart_icon(following, 16.0))
            .on_click(move |_, _, cx| like::toggle(subject.favorite(), cx)),
            Entry::ArtistRadio => PopupMenuItem::new(messages::GO_TO_ARTIST_RADIO.text())
                .icon(icon("radio", 16.0))
                .on_click(move |_, _, cx| {
                    if let Subject::Artist { id, .. } = &subject {
                        open(&router, Route::Radio(RadioSeed::Artist(*id)), cx);
                    }
                }),
            Entry::Block { blocked } => PopupMenuItem::new(if blocked {
                messages::UNBLOCK.text()
            } else {
                messages::BLOCK.text()
            })
            .icon(icon("ban", 16.0))
            .on_click(move |_, _, cx| {
                let Subject::Artist { id, .. } = &subject else {
                    return;
                };
                player.update(cx, |player, cx| {
                    if blocked {
                        player.unblock_artist(*id, cx)
                    } else {
                        player.block_artist(*id, cx)
                    }
                });
            }),
            Entry::GoToArtist(artists) => {
                let route = Route::Artist(artists[0].0);
                PopupMenuItem::new(messages::GO_TO_ARTIST.text())
                    .icon(icon("mic", 16.0))
                    .on_click(move |_, _, cx| open(&router, route.clone(), cx))
            }
            Entry::Share => PopupMenuItem::new(messages::SHARE.text())
                .icon(icon("share", 16.0))
                .on_click(move |_, window, cx| share_page_link(&subject, window, cx)),
            Entry::Download { kept } => PopupMenuItem::new(like::download_label(kept))
                .icon(icon("arrow-down-to-line", 16.0))
                .on_click(move |_, _, cx| {
                    let (Some(collection), Some(downloads)) =
                        (subject.collection(), downloads::shared(cx))
                    else {
                        return;
                    };
                    let title = subject.title().to_string();
                    downloads.update(cx, |downloads, cx| {
                        if kept {
                            downloads.remove_collection(collection, cx)
                        } else {
                            downloads.download_collection(collection, title, cx)
                        }
                    });
                }),
            Entry::Credits => {
                // Os créditos do álbum abrem a página deles; os
                // demais itens seguem para a rota do item.
                let route = match &subject {
                    Subject::Album { id, .. } => Route::AlbumCredits(*id),
                    _ => subject.route(),
                };
                PopupMenuItem::new(messages::CREDITS.text())
                    .icon(icon("music", 16.0))
                    .on_click(move |_, _, cx| open(&router, route.clone(), cx))
            }
            Entry::Bio => PopupMenuItem::new(messages::BIO.text())
                .icon(icon("mic", 16.0))
                .on_click(move |_, _, cx| {
                    if let Subject::Artist { id, .. } = &subject {
                        open(&router, subject.route(), cx);
                        artist::show_about(*id, cx);
                    }
                }),
        }
    }
}

/// O submenu *Add to playlist* de um contexto: o seletor das faixas assim
/// que a leitura chega.
fn add_to_playlist(
    sub: PopupMenu,
    tracks: &Entity<Tracks>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    match tracks.read(cx).read.clone() {
        Some(read) => loaded(sub, read, cx),
        None => {
            cx.observe_in(tracks, window, |sub, tracks, window, cx| {
                let Some(read) = tracks.read(cx).read.clone() else {
                    return;
                };
                sub.rebuild(window, cx, move |sub, _, cx| loaded(sub, read.clone(), cx));
            })
            .detach();
            let tracks = tracks.clone();
            sub.item(
                PopupMenuItem::element(move |_, cx| {
                    // O submenu apareceu: só agora a leitura começa.
                    let tracks = tracks.clone();
                    cx.defer(move |cx| tracks.update(cx, |tracks, cx| tracks.load(cx)));
                    div().child(messages::LOADING.text())
                })
                .disabled(true),
            )
        }
    }
}

fn loaded(sub: PopupMenu, tracks: Option<Vec<model::Track>>, cx: &App) -> PopupMenu {
    let Some(tracks) = tracks else {
        return sub.item(PopupMenuItem::new(messages::LOAD_TRACKS_FAILED.text()).disabled(true));
    };
    if tracks.is_empty() {
        return sub.item(PopupMenuItem::new(messages::NOTHING_TO_ADD.text()).disabled(true));
    }
    playlist_picker::submenu(sub, &tracks, cx)
}

/// Abre o modal de compartilhar com o link da página do item.
fn share_page_link(subject: &Subject, window: &mut Window, cx: &mut App) {
    if let Some(link) = share_link(&subject.route()) {
        share_sheet::open_share_sheet(link, window, cx);
    }
}

fn open(router: &Entity<Router>, route: Route, cx: &mut App) {
    router.update(cx, |router, cx| router.open(route, cx));
}

/// O clique direito: o menu abre no ponteiro. `element` precisa de id (a
/// chave do estado do menu).
pub(crate) fn on_right_click<E>(element: E, menu: ItemMenu) -> ContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled,
{
    element.context_menu(move |popup, window, cx| menu.fill(popup, window, cx))
}

/// O `…`: o MESMO menu, ancorado no botão `trigger` (que traz o id e o
/// visual do dono).
pub(crate) fn more_button(trigger: Button, menu: ItemMenu) -> gpui_kit::AnyElement {
    trigger
        .tooltip(messages::MORE.text())
        .dropdown_menu(move |popup, window, cx| menu.fill(popup, window, cx))
        .into_any_element()
}

/// O título do cabeçalho: 14 semibold.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(square_image: Option<&str>, image: Option<&str>) -> model::Playlist {
        model::Playlist {
            id: model::PlaylistId("aaaaaaaa-1111-4222-8333-444444444444".to_string()),
            title: "Lista".to_string(),
            description: None,
            creator_name: None,
            image: image.map(|uuid| model::Image(uuid.to_string())),
            square_image: square_image.map(|uuid| model::Image(uuid.to_string())),
            number_of_tracks: 2,
            duration_secs: 400,
            last_updated: None,
            public: None,
            followers: None,
        }
    }

    /// A capa da playlist é a quadrada 80; sem ela, a larga.
    #[test]
    fn playlist_cover_prefers_square_image() {
        let square = "11111111-2222-3333-4444-555566667771";
        let wide = "22222222-2222-3333-4444-555566667772";
        let subject = Subject::playlist(&playlist(Some(square), Some(wide)));
        let Subject::Playlist { cover, .. } = &subject else {
            panic!("era playlist");
        };
        let expected = model::Image(square.to_string()).url(80, 80);
        assert_eq!(
            cover.as_deref(),
            Some(expected.as_str()),
            "a quadrada vence a larga"
        );
        let fallback = Subject::playlist(&playlist(None, Some(wide)));
        let Subject::Playlist { cover, .. } = &fallback else {
            panic!("era playlist");
        };
        assert!(
            cover
                .as_deref()
                .is_some_and(|url| url.ends_with("/80x80.jpg")),
            "sem quadrada, a larga 80: {cover:?}"
        );
        let bare = Subject::playlist(&playlist(None, None));
        let Subject::Playlist { cover, .. } = &bare else {
            panic!("era playlist");
        };
        assert!(cover.is_none(), "sem imagem, sem capa");
    }

    /// A capa do artista é a foto 80 (o cabeçalho a desenha redonda).
    #[test]
    fn artist_cover_uses_picture() {
        let artist = model::Artist {
            id: model::ArtistId(8847),
            name: "Daft Punk".to_string(),
            picture: Some(model::Image(
                "33333333-2222-3333-4444-555566667773".to_string(),
            )),
        };
        let subject = Subject::artist(&artist);
        let Subject::Artist { cover, .. } = &subject else {
            panic!("era artista");
        };
        assert!(
            cover
                .as_deref()
                .is_some_and(|url| url.ends_with("/80x80.jpg")),
            "a foto 80: {cover:?}"
        );
        let bare = Subject::artist(&model::Artist {
            id: model::ArtistId(8847),
            name: "Daft Punk".to_string(),
            picture: None,
        });
        let Subject::Artist { cover, .. } = &bare else {
            panic!("era artista");
        };
        assert!(cover.is_none(), "sem foto, sem capa");
    }

    /// Cada tipo tem exatamente um Compartilhar e nenhum Copiar link.
    #[test]
    fn item_menu_has_single_share_entry() {
        let album = model::Album {
            id: model::AlbumId(1),
            title: "Um".to_string(),
            artists: Vec::new(),
            cover: None,
            release_date: None,
            number_of_tracks: 2,
            duration_secs: 200,
            explicit: false,
            quality: None,
            copyright: None,
            copyrights: Vec::new(),
            quality_tags: Vec::new(),
            video_cover: None,
        };
        let artist = model::Artist {
            id: model::ArtistId(8847),
            name: "Daft Punk".to_string(),
            picture: None,
        };
        let mix = model::Mix {
            id: model::MixId("m-1".to_string()),
            title: "Mix".to_string(),
            subtitle: None,
            image_url: None,
            mix_type: None,
            title_color: None,
        };
        let subjects = [
            Subject::album(&album),
            Subject::playlist(&playlist(None, None)),
            Subject::artist(&artist),
            Subject::mix(&mix),
        ];
        for subject in &subjects {
            for owned in [true, false] {
                let facts = Facts {
                    owned,
                    ..Facts::default()
                };
                let list = entries(subject, &facts);
                assert_eq!(
                    list.iter().filter(|entry| **entry == Entry::Share).count(),
                    1,
                    "um Compartilhar só: {subject:?}"
                );
            }
        }
    }

    /// A capa do mix é a URL que o catálogo manda, sem redimensionar.
    #[test]
    fn mix_cover_uses_image_url() {
        let url = "https://resources.tidal.com/images/mix/cover.jpg";
        let mix = model::Mix {
            id: model::MixId("m-1".to_string()),
            title: "Mix".to_string(),
            subtitle: None,
            image_url: Some(url.to_string()),
            mix_type: None,
            title_color: None,
        };
        let subject = Subject::mix(&mix);
        let Subject::Mix { cover, .. } = &subject else {
            panic!("era mix");
        };
        assert_eq!(cover.as_deref(), Some(url), "a URL do catálogo");
    }
}
