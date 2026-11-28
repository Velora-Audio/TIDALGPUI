//! O que a conta curte e segue: uma entidade só ([`shared`]), de onde todos
//! os corações e o Follow leem e por onde escrevem.
//!
//! **Otimismo**: [`Favorites::toggle`] vale na hora. Cada item tem no máximo
//! uma escrita no ar; um clique durante ela só anota o novo pedido (com a
//! geração dele), que parte quando a resposta chega — assim a última vontade
//! é a última a chegar ao TIDAL. A recusa do clique mais recente desfaz o
//! coração e avisa ([`Refused`]); a de um clique já superado passa calada.
//!
//! Faixas, álbuns e artistas vêm dos objetos inteiros da conta
//! (`favorites/{tracks,albums,artists}`, com nomes para o cache). Essa
//! lista não traz playlists nem mixes: o estado deles é o que as listas de
//! playlists do app entregam ([`Favorites::note_own_playlists`]) mais as
//! escritas daqui.
//!
//! Tudo é de UMA conta: sair ou trocar zera o estado, e a geração da conta
//! descarta as respostas que ainda estavam no ar.
//!
//! O que a conta tem em faixas, álbuns e artistas também fica no cache da
//! biblioteca: a tela abre com ele (sem rede), a sincronização do TIDAL o
//! troca, e cada escrita confirmada entra nele.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription};
use tidalgpui_library::{FavoriteRow, FavoritesState, LibraryHandle};
use tidalgpui_model as model;
use tidalgpui_model::FavoriteItem;
use tidalgpui_tidal::api::TidalApi;

use crate::messages;
use crate::session::{AuthState, Session};
use crate::shared_library;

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
    /// As linhas com nomes da última sincronização completa: o que o cache
    /// grava e a tela offline mostra.
    named: HashMap<FavoriteItem, FavoriteRow>,
    /// As escritas confirmadas aqui: valem sobre uma leitura de ids que saiu
    /// antes delas.
    written: HashMap<FavoriteItem, bool>,
    /// As escritas no ar, por item.
    wanted: HashMap<FavoriteItem, Wish>,
    /// As playlists criadas pela conta.
    own: HashSet<model::PlaylistId>,
    /// O cache da conta já foi lido (uma vez por conta).
    cached: bool,
    _session: Subscription,
    /// Observa o dono da biblioteca: o banco que abre põe o cache na tela.
    _library: Option<Subscription>,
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
        let _library = shared_library::shared(cx)
            .map(|library| cx.observe(&library, |this, _, cx| this.library_changed(cx)));
        let mut this = Self {
            session,
            account: None,
            era: 0,
            clicks: 0,
            ids: Ids::Missing,
            liked: HashSet::new(),
            named: HashMap::new(),
            written: HashMap::new(),
            wanted: HashMap::new(),
            own: HashSet::new(),
            cached: false,
            _session,
            _library,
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

    /// Lê a conta, se ainda falta (uma leitura que falhou se repete na
    /// próxima chamada). São os objetos inteiros — título, artista e capa
    /// viajam para o cache junto com os ids, para a tela offline ter nomes.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.ids != Ids::Missing || self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.ids = Ids::Loading;
        let era = self.era;
        let load = crate::runtime::spawn(async move { fetch_full_favorites(&api).await });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                match result {
                    Ok(Ok(rows)) => {
                        this.set_synced(rows.iter().map(|row| row.item.clone()).collect());
                        this.named = rows
                            .into_iter()
                            .map(|row| (row.item.clone(), row))
                            .collect();
                        this.ids = Ids::Loaded;
                        this.commit_synced(cx);
                        cx.notify();
                    }
                    _ => {
                        // Uma leitura que falhou não muda nada, nem o
                        // cache: a próxima troca de rota tenta de novo.
                        this.ids = Ids::Missing;
                    }
                }
            });
        })
        .detach();
    }

    /// Põe no estado o que a conta tem em faixas, álbuns e artistas: `fresh`
    /// troca o que havia. As escritas feitas aqui valem por cima, porque o
    /// TIDAL pode ainda não as ter.
    fn set_synced(&mut self, fresh: Vec<FavoriteItem>) {
        self.liked.retain(|item| !is_synced(item));
        self.liked.extend(fresh);
        for (item, liked) in &self.written {
            if !is_synced(item) {
                continue;
            }
            if *liked {
                self.liked.insert(item.clone());
            } else {
                self.liked.remove(item);
            }
        }
    }

    /// O banco da conta da sessão, se o dono já o abriu para ela.
    fn library_of(&self, cx: &App) -> Option<LibraryHandle> {
        let account = self.account?.to_string();
        shared_library::shared(cx)?
            .read(cx)
            .handle()
            .filter(|handle| handle.account_id() == account)
    }

    /// Lê o cache da conta, uma vez, quando o banco dela está aberto. A
    /// resposta do TIDAL, se já chegou, é mais nova e vence.
    fn load_cache(&mut self, cx: &mut Context<Self>) {
        if self.cached {
            return;
        }
        let Some(library) = self.library_of(cx) else {
            return;
        };
        self.cached = true;
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let state = library.favorites().await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era || this.ids == Ids::Loaded {
                    return;
                }
                match state {
                    Ok(FavoritesState::Known(rows)) => {
                        this.set_synced(rows.iter().map(|row| row.item.clone()).collect());
                        // Os nomes do cache valem até a sincronização chegar.
                        for row in rows {
                            this.named.insert(row.item.clone(), row);
                        }
                        cx.notify();
                    }
                    Ok(FavoritesState::Unknown) => {}
                    Err(error) => log::warn!("o cache dos favoritos não foi lido: {error}"),
                }
            });
        })
        .detach();
    }

    /// Grava no cache da conta o estado das faixas, álbuns e artistas, que
    /// acaba de vir completo do TIDAL — com os nomes que a tela offline
    /// mostra. O que uma escrita confirmada trouxe vale por cima.
    fn commit_synced(&self, cx: &App) {
        let Some(library) = self.library_of(cx) else {
            return;
        };
        let mut sync = library.favorites_sync();
        for kind in ["track", "album", "artist"] {
            let rows = self
                .liked
                .iter()
                .filter(|item| kind_tag(item) == Some(kind))
                .map(|item| {
                    // O upsert do banco guarda o nome que já tinha quando a
                    // linha nova vem sem texto.
                    self.named
                        .get(item)
                        .cloned()
                        .unwrap_or_else(|| favorite_row(item.clone(), 0))
                })
                .collect();
            sync.read(kind, rows);
        }
        sync.commit_detached();
    }

    /// Leva uma escrita confirmada ao cache da conta. Vai pela fila do banco,
    /// na ordem em que foi confirmada — com o nome que a sincronização
    /// conhecia, quando há.
    fn write_through(&self, item: &FavoriteItem, liked: bool, cx: &App) {
        if !is_synced(item) {
            return;
        }
        let Some(library) = self.library_of(cx) else {
            return;
        };
        if liked {
            let row = self.named.get(item).cloned().unwrap_or_else(|| {
                // O upsert guarda o nome que já estava no banco.
                favorite_row(item.clone(), now_ms())
            });
            library.put_favorite_detached(FavoriteRow {
                added_ms: now_ms(),
                ..row
            });
        } else {
            library.drop_favorite_detached(item);
            // (o `named` segue com o nome: se o item voltar, ele volta nomeado)
        }
    }

    /// O banco da conta abriu (ou fechou). Se o TIDAL já respondeu antes,
    /// o cache recebe o estado que ele deu; senão, lê o cache.
    fn library_changed(&mut self, cx: &mut Context<Self>) {
        if self.ids == Ids::Loaded {
            self.commit_synced(cx);
        } else {
            self.load_cache(cx);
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
            self.write_through(&item, sent.liked, cx);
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
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if account != self.account {
            self.account = account;
            self.era = self.era.wrapping_add(1);
            self.ids = Ids::Missing;
            self.liked.clear();
            self.named.clear();
            self.written.clear();
            self.wanted.clear();
            self.own.clear();
            self.cached = false;
            cx.notify();
        }
        self.refresh(cx);
        self.load_cache(cx);
    }
}

/// O tipo de um item que a biblioteca guarda (as playlists e os mixes
/// seguem só no app).
fn kind_tag(item: &FavoriteItem) -> Option<&'static str> {
    match item {
        FavoriteItem::Track(_) => Some("track"),
        FavoriteItem::Album(_) => Some("album"),
        FavoriteItem::Artist(_) => Some("artist"),
        FavoriteItem::Playlist(_) | FavoriteItem::Mix(_) => None,
    }
}

fn is_synced(item: &FavoriteItem) -> bool {
    kind_tag(item).is_some()
}

/// Uma linha do cache sem o que o TIDAL não mandou (o texto fica vazio e
/// o banco guarda o que já tinha).
fn favorite_row(item: FavoriteItem, added_ms: i64) -> FavoriteRow {
    FavoriteRow {
        item,
        title: String::new(),
        subtitle: String::new(),
        cover: None,
        added_ms,
    }
}

/// Junta uma lista de ids em `into`; `false` se a leitura falhou.
#[allow(dead_code)] // a leitura por ids segue no `TidalApi` para diagnósticos
fn gather(
    ids: Result<model::FavoriteIds, tidalgpui_tidal::error::ApiError>,
    item: impl Fn(u64) -> FavoriteItem,
    into: &mut Vec<FavoriteItem>,
) -> bool {
    match ids {
        Ok(ids) => {
            into.extend(ids.ids.into_iter().map(item));
            true
        }
        Err(error) => {
            log::warn!("os favoritos da conta não foram lidos: {error}");
            false
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// Os nomes dos artistas, como a linha de favorito mostra.
fn artist_names(artists: &[model::ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Os favoritos inteiros da conta, com nomes para o cache: faixas, álbuns e
/// artistas, página a página até cobrir o total de cada tipo. Uma página que
/// falha derruba a leitura inteira (o chamador mantém o cache como estava).
async fn fetch_full_favorites(
    api: &Arc<TidalApi>,
) -> Result<Vec<FavoriteRow>, tidalgpui_tidal::error::ApiError> {
    const PAGE: u32 = 100;
    let mut rows = Vec::new();
    let mut offset = 0u32;
    loop {
        let page = api.favorite_tracks(offset, PAGE).await?;
        let total = page.total;
        rows.extend(page.items.into_iter().map(|track| {
            FavoriteRow {
                item: FavoriteItem::Track(track.id),
                title: track.title.clone(),
                subtitle: artist_names(&track.artists),
                cover: track
                    .album
                    .as_ref()
                    .and_then(|album| album.cover.as_ref())
                    .map(|cover| cover.0.clone()),
                added_ms: 0,
            }
        }));
        offset = offset.saturating_add(page.limit.max(1));
        if offset >= total {
            break;
        }
    }
    offset = 0;
    loop {
        let page = api.favorite_albums(offset, PAGE).await?;
        let total = page.total;
        rows.extend(page.items.into_iter().map(|album| FavoriteRow {
            item: FavoriteItem::Album(album.id),
            title: album.title.clone(),
            subtitle: artist_names(&album.artists),
            cover: album.cover.as_ref().map(|cover| cover.0.clone()),
            added_ms: 0,
        }));
        offset = offset.saturating_add(page.limit.max(1));
        if offset >= total {
            break;
        }
    }
    offset = 0;
    loop {
        let page = api.favorite_artists(offset, PAGE).await?;
        let total = page.total;
        rows.extend(page.items.into_iter().map(|artist| FavoriteRow {
            item: FavoriteItem::Artist(artist.id),
            title: artist.name.clone(),
            subtitle: String::new(),
            cover: artist.picture.as_ref().map(|cover| cover.0.clone()),
            added_ms: 0,
        }));
        offset = offset.saturating_add(page.limit.max(1));
        if offset >= total {
            break;
        }
    }
    Ok(rows)
}

/// A linha do cache com o que a cópia guardada sabe, quando o cache ainda
/// não tem nome: título, artistas e capa vêm da loja de downloads. A página
/// offline (Task 10) lê por aqui; o teste fixa o contrato.
#[allow(dead_code)] // a página offline da Task 10 chama; o teste cobre
pub fn with_download_fallback(
    row: FavoriteRow,
    entry: Option<&tidalgpui_library::DownloadEntry>,
) -> FavoriteRow {
    let Some(entry) = entry else {
        return row;
    };
    FavoriteRow {
        title: or_fallback(row.title, &entry.meta.title),
        subtitle: or_fallback(row.subtitle, &entry.meta.artists.join(", ")),
        cover: row.cover.or_else(|| entry.meta.cover.clone()),
        ..row
    }
}

/// O texto que há, ou o reserva.
#[allow(dead_code)] // só o `with_download_fallback` (Task 10) usa
fn or_fallback(known: String, fallback: &str) -> String {
    if known.is_empty() {
        fallback.to_string()
    } else {
        known
    }
}

fn refusal(item: &FavoriteItem) -> &'static str {
    match item {
        FavoriteItem::Playlist(_) => messages::UPDATE_FAILED.text(),
        _ => messages::COLLECTION_UPDATE_FAILED.text(),
    }
}
