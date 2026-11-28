//! O que a conta curte e segue: uma entidade só ([`shared`]), de onde todos
//! os corações e o Follow leem e por onde escrevem.
//!
//! **Otimismo**: [`Favorites::toggle`] vale na hora. Cada item tem no máximo
//! uma escrita no ar; um clique durante ela só anota o novo pedido (com a
//! geração dele), que parte quando a resposta chega — assim a última vontade
//! é a última a chegar ao TIDAL. A recusa do clique mais recente desfaz o
//! coração e avisa ([`Refused`]); a de um clique já superado passa calada.
//!
//! Faixas, álbuns e artistas vêm dos ids da conta (`favorites/ids`). Essa
//! lista não traz playlists nem mixes: o estado deles é o que as listas de
//! playlists do app entregam ([`Favorites::note_own_playlists`]) mais as
//! escritas daqui.
//!
//! Tudo é de UMA conta: sair ou trocar zera o estado, e a geração da conta
//! descarta as respostas que ainda estavam no ar.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription};
use tidalgpui_model as model;
use tidalgpui_model::{FavoriteItem, FavoriteKind};
use tidalgpui_tidal::api::TidalApi;

use crate::session::{AuthState, Session};

/// O TIDAL recusou uma escrita e o coração voltou atrás; a mensagem é a do
/// aviso.
pub struct Refused(pub &'static str);

/// Uma escrita no ar: o que o usuário quer agora e o clique que o pediu.
#[derive(Clone, Copy)]
struct Wish {
    liked: bool,
    generation: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Ids {
    Missing,
    Loading,
    Loaded,
}

pub struct Favorites {
    session: Entity<Session>,
    account: Option<u64>,
    /// A geração da conta: resposta de outra geração é descartada.
    era: u64,
    /// A contagem de cliques, que numera cada pedido.
    clicks: u64,
    ids: Ids,
    /// O que o TIDAL tem.
    liked: HashSet<FavoriteItem>,
    /// As escritas confirmadas aqui: valem sobre uma leitura de ids que saiu
    /// antes delas.
    written: HashMap<FavoriteItem, bool>,
    /// As escritas no ar, por item.
    wanted: HashMap<FavoriteItem, Wish>,
    /// As playlists criadas pela conta.
    own: HashSet<model::PlaylistId>,
    _session: Subscription,
}

impl EventEmitter<Refused> for Favorites {}

struct Shared(Entity<Favorites>);

impl Global for Shared {}

/// Cria os favoritos da sessão e os publica para [`shared`].
pub fn install(session: Entity<Session>, cx: &mut App) -> Entity<Favorites> {
    let favorites = cx.new(|cx| Favorites::new(session, cx));
    cx.set_global(Shared(favorites.clone()));
    favorites
}

/// Os favoritos publicados; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<Favorites>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// Redesenha a view quando os favoritos mudam.
pub fn observe<V: 'static>(cx: &mut Context<V>) -> Option<Subscription> {
    shared(cx).map(|favorites| cx.observe(&favorites, |_, _, cx| cx.notify()))
}

impl Favorites {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            account: None,
            era: 0,
            clicks: 0,
            ids: Ids::Missing,
            liked: HashSet::new(),
            written: HashMap::new(),
            wanted: HashMap::new(),
            own: HashSet::new(),
            _session,
        };
        this.session_changed(cx);
        this
    }

    /// O que a tela mostra: o pedido no ar, se há, ou o que o TIDAL tem.
    pub fn is_liked(&self, item: &FavoriteItem) -> bool {
        self.wanted
            .get(item)
            .map_or_else(|| self.liked.contains(item), |wish| wish.liked)
    }

    /// A playlist é da própria conta (não há o que curtir nela).
    pub fn owns(&self, playlist: &model::PlaylistId) -> bool {
        self.own.contains(playlist)
    }

    /// Há escrita no ar.
    #[cfg(test)]
    pub(crate) fn writing(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// As playlists da conta, como as listas do app as leem: são dela e já
    /// estão na coleção.
    pub fn note_own_playlists<'a>(
        &mut self,
        playlists: impl IntoIterator<Item = &'a model::Playlist>,
        cx: &mut Context<Self>,
    ) {
        if self.account.is_none() {
            return;
        }
        for playlist in playlists {
            self.own.insert(playlist.id.clone());
            let item = FavoriteItem::Playlist(playlist.id.clone());
            if !self.written.contains_key(&item) {
                self.liked.insert(item);
            }
        }
        cx.notify();
    }

    /// Curte (ou segue) o item, ou desfaz.
    pub fn toggle(&mut self, item: FavoriteItem, cx: &mut Context<Self>) {
        if self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.clicks += 1;
        let wish = Wish {
            liked: !self.is_liked(&item),
            generation: self.clicks,
        };
        if self.wanted.insert(item.clone(), wish).is_none() {
            self.send(api, item, wish, cx);
        }
        cx.notify();
    }

    /// Lê os ids da conta, se ainda faltam (uma leitura que falhou se repete
    /// na próxima chamada).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.ids != Ids::Missing || self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.ids = Ids::Loading;
        let era = self.era;
        let load = crate::runtime::spawn(async move {
            tokio::join!(
                api.cached_favorite_ids(FavoriteKind::Tracks),
                api.cached_favorite_ids(FavoriteKind::Albums),
                api.cached_favorite_ids(FavoriteKind::Artists),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                let Ok((tracks, albums, artists)) = result else {
                    this.ids = Ids::Missing;
                    return;
                };
                let all = [
                    this.absorb(tracks, |id| FavoriteItem::Track(model::TrackId(id))),
                    this.absorb(albums, |id| FavoriteItem::Album(model::AlbumId(id))),
                    this.absorb(artists, |id| FavoriteItem::Artist(model::ArtistId(id))),
                ];
                this.ids = if all.contains(&false) {
                    Ids::Missing
                } else {
                    Ids::Loaded
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Junta uma lista de ids ao estado; `false` se a leitura falhou.
    fn absorb(
        &mut self,
        ids: Result<model::FavoriteIds, tidalgpui_tidal::error::ApiError>,
        item: impl Fn(u64) -> FavoriteItem,
    ) -> bool {
        match ids {
            Ok(ids) => {
                for item in ids.ids.into_iter().map(item) {
                    if self.written.get(&item) != Some(&false) {
                        self.liked.insert(item);
                    }
                }
                true
            }
            Err(error) => {
                log::warn!("os favoritos da conta não foram lidos: {error}");
                false
            }
        }
    }

    fn send(&mut self, api: Arc<TidalApi>, item: FavoriteItem, sent: Wish, cx: &mut Context<Self>) {
        let era = self.era;
        let written = item.clone();
        let write = crate::runtime::spawn(async move {
            if sent.liked {
                api.add_favorite(&written).await
            } else {
                api.remove_favorite(&written).await
            }
        });
        cx.spawn(async move |this, cx| {
            let accepted = match write.await {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    log::warn!("o TIDAL recusou a escrita de um favorito: {error}");
                    false
                }
                Err(error) => {
                    log::warn!("a escrita de um favorito caiu: {error}");
                    false
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.era == era {
                    this.settle(item, sent, accepted, cx);
                }
            });
        })
        .detach();
    }

    /// A resposta de uma escrita: anota o que o TIDAL aceitou e, se o
    /// usuário mudou de ideia nesse meio tempo, manda o pedido novo.
    fn settle(&mut self, item: FavoriteItem, sent: Wish, accepted: bool, cx: &mut Context<Self>) {
        let Some(wish) = self.wanted.get(&item).copied() else {
            return;
        };
        if accepted {
            self.written.insert(item.clone(), sent.liked);
            if sent.liked {
                self.liked.insert(item.clone());
            } else {
                self.liked.remove(&item);
            }
        } else if wish.generation == sent.generation {
            self.wanted.remove(&item);
            cx.emit(Refused(refusal(&item)));
            cx.notify();
            return;
        }
        match self.session.read(cx).api() {
            Some(api) if wish.liked != self.liked.contains(&item) => {
                self.send(api, item, wish, cx);
            }
            _ => {
                self.wanted.remove(&item);
            }
        }
        cx.notify();
    }

    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user } => Some(user.id.0),
            _ => None,
        };
        if account != self.account {
            self.account = account;
            self.era = self.era.wrapping_add(1);
            self.ids = Ids::Missing;
            self.liked.clear();
            self.written.clear();
            self.wanted.clear();
            self.own.clear();
            cx.notify();
        }
        self.refresh(cx);
    }
}

fn refusal(item: &FavoriteItem) -> &'static str {
    match item {
        FavoriteItem::Playlist(_) => "Couldn't update the playlist",
        _ => "Couldn't update My Collection",
    }
}
