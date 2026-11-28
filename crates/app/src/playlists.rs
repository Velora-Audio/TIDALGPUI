//! As playlists da conta: uma entidade só ([`shared`]), de onde a sidebar,
//! os menus e os diálogos leem e por onde escrevem.
//!
//! **Cache-first**: o snapshot da conta em disco pinta a lista na hora e a
//! resposta viva entra por cima, atrás de uma geração.
//!
//! **Otimismo**: a faixa entra (ou sai) na lista e na página aberta antes
//! da resposta; a recusa desfaz e avisa. As escritas de uma mesma playlist
//! vão ao TIDAL em fila, na ordem em que foram pedidas, e a página só é
//! relida quando a fila dela esvazia.
//!
//! Uma lista que o TIDAL leu antes de uma escrita não a desfaz: ela é
//! descartada e pedida de novo.
//!
//! Tudo é de UMA conta: sair ou trocar zera o estado, e a geração da conta
//! descarta as respostas que ainda estavam no ar.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use desktop_platform::paths::AppDirs;
use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription};
use tidalgpui_model as model;
use tidalgpui_model::{PlaylistId, TrackId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;
use tokio::sync::oneshot;

use crate::account_cache::AccountCache;
use crate::favorites;
use crate::pages::store::{Loadable, Pages};
use crate::router::Route;
use crate::session::{AuthState, Session};
use crate::shell::toast;

/// Página do `users/{id}/playlists` (o teto do TIDAL é 50).
const PLAYLISTS_PAGE: u32 = 50;

/// Teto de playlists carregadas de uma vez (resposta cíclica não trava).
const PLAYLISTS_FETCH_CAP: usize = 500;

/// A janela da varredura de itens à procura de duplicatas.
const ITEMS_PAGE: u32 = 100;

/// Quantas playlists usadas há pouco ficam lembradas.
const RECENT_CAP: usize = 16;

/// Aviso de uma tarefa do runtime que morreu (pânico).
const CRASH_NOTICE: &str = "algo deu errado ao falar com o TIDAL; tente de novo";

/// O que a entidade conta a quem a assina.
pub enum Event {
    /// Alguma das faixas já está na playlist: é preciso perguntar.
    Duplicates {
        playlist: PlaylistId,
        name: String,
        tracks: Vec<model::Track>,
        /// Os títulos das que já estão lá.
        duplicates: Vec<String>,
    },
    /// A conta saiu ou trocou: o que estava aberto era dela.
    Reset,
}

pub struct Playlists {
    session: Entity<Session>,
    pages: Entity<Pages>,
    /// Os diretórios do app (o cache de conta mora no de cache).
    dirs: Option<AppDirs>,
    account: Option<String>,
    /// A geração da conta: resposta de outra geração é descartada.
    era: u64,
    list: Loadable<Vec<model::Playlist>>,
    /// A geração da leitura da lista em voo.
    fetch_era: u64,
    /// Sobe a cada escrita: invalida a leitura que saiu antes dela.
    revision: u64,
    /// As usadas há pouco, a mais recente primeiro.
    recent: Vec<PlaylistId>,
    /// O fim de cada fila de escritas.
    tails: HashMap<String, oneshot::Receiver<()>>,
    /// Quantas escritas cada playlist tem no ar.
    pending: HashMap<PlaylistId, u32>,
    /// As verificações de duplicata no ar.
    checking: HashSet<(PlaylistId, Vec<TrackId>)>,
    _session: Subscription,
}

impl EventEmitter<Event> for Playlists {}

struct Shared(Entity<Playlists>);

impl Global for Shared {}

/// Cria as playlists da sessão e as publica para [`shared`].
pub fn install(
    session: Entity<Session>,
    pages: Entity<Pages>,
    dirs: Option<AppDirs>,
    cx: &mut App,
) -> Entity<Playlists> {
    let playlists = cx.new(|cx| Playlists::new(session, pages, dirs, cx));
    cx.set_global(Shared(playlists.clone()));
    playlists
}

/// As playlists publicadas; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<Playlists>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// Quais das faixas pedidas a playlist já tem, varrendo as páginas dela.
async fn already_in(
    api: &TidalApi,
    id: &PlaylistId,
    wanted: &[TrackId],
) -> Result<HashSet<TrackId>, ApiError> {
    let wanted: HashSet<TrackId> = wanted.iter().copied().collect();
    let mut found = HashSet::new();
    let mut offset = 0u32;
    loop {
        let page = api.playlist_items(id, offset, ITEMS_PAGE).await?;
        found.extend(
            page.items
                .iter()
                .map(|track| track.id)
                .filter(|id| wanted.contains(id)),
        );
        offset = offset.saturating_add(page.limit.max(1));
        if found.len() == wanted.len() || offset >= page.total {
            return Ok(found);
        }
    }
}

/// Os títulos das faixas de `tracks` que estão em `present`, sem repetir.
fn duplicate_titles(tracks: &[model::Track], present: &HashSet<TrackId>) -> Vec<String> {
    let mut seen = HashSet::new();
    tracks
        .iter()
        .filter(|track| present.contains(&track.id) && seen.insert(track.id))
        .map(|track| track.title.clone())
        .collect()
}

impl Playlists {
    fn new(
        session: Entity<Session>,
        pages: Entity<Pages>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            pages,
            dirs,
            account: None,
            era: 0,
            list: Loadable::Loading,
            fetch_era: 0,
            revision: 0,
            recent: Vec::new(),
            tails: HashMap::new(),
            pending: HashMap::new(),
            checking: HashSet::new(),
            _session,
        };
        this.session_changed(cx);
        this
    }

    /// A lista da conta, por estado.
    pub fn list(&self) -> &Loadable<Vec<model::Playlist>> {
        &self.list
    }

    /// As playlists da conta já lidas (vazio enquanto carrega).
    pub fn all(&self) -> &[model::Playlist] {
        match &self.list {
            Loadable::Ready { data, .. } => data,
            _ => &[],
        }
    }

    pub fn get(&self, id: &PlaylistId) -> Option<&model::Playlist> {
        self.all().iter().find(|playlist| playlist.id == *id)
    }

    /// A playlist é da conta: dá para mexer nas faixas.
    pub fn owns(&self, id: &PlaylistId) -> bool {
        self.get(id).is_some()
    }

    /// Até `count` playlists para o "Recent": as usadas há pouco e, no que
    /// faltar, a ordem da lista.
    pub fn recent(&self, count: usize) -> Vec<(PlaylistId, String)> {
        let used = self.recent.iter().filter_map(|id| self.get(id));
        let others = self
            .all()
            .iter()
            .filter(|playlist| !self.recent.contains(&playlist.id));
        used.chain(others)
            .take(count)
            .map(|playlist| (playlist.id.clone(), playlist.title.clone()))
            .collect()
    }

    /// Adiciona as faixas ao fim da playlist; se alguma já está lá, só
    /// pergunta ([`Event::Duplicates`]).
    pub fn add(&mut self, id: PlaylistId, tracks: Vec<model::Track>, cx: &mut Context<Self>) {
        let Some(name) = self.get(&id).map(|playlist| playlist.title.clone()) else {
            return;
        };
        let Some(api) = self.api(cx) else {
            return;
        };
        let ids: Vec<TrackId> = tracks.iter().map(|track| track.id).collect();
        // A página aberta e inteira responde na hora.
        if let Some(present) = self.pages.read(cx).whole_playlist(&id) {
            let present = present.iter().copied().collect();
            self.checked(id, name, tracks, &present, cx);
            return;
        }
        let key = (id.clone(), ids.clone());
        if !self.checking.insert(key.clone()) {
            return;
        }
        let playlist = id.clone();
        let work = async move { already_in(&api, &playlist, &ids).await };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                this.checking.remove(&key);
                match result {
                    Some(present) => this.checked(id, name, tracks, &present, cx),
                    None => toast::error(format!("Couldn't add to {name}"), cx),
                }
            },
            cx,
        );
    }

    fn checked(
        &mut self,
        id: PlaylistId,
        name: String,
        tracks: Vec<model::Track>,
        present: &HashSet<TrackId>,
        cx: &mut Context<Self>,
    ) {
        let duplicates = duplicate_titles(&tracks, present);
        if duplicates.is_empty() {
            self.add_now(id, tracks, cx);
        } else {
            cx.emit(Event::Duplicates {
                playlist: id,
                name,
                tracks,
                duplicates,
            });
        }
    }

    /// Adiciona sem perguntar (o "Add anyway").
    pub fn add_now(&mut self, id: PlaylistId, tracks: Vec<model::Track>, cx: &mut Context<Self>) {
        let Some(name) = self.get(&id).map(|playlist| playlist.title.clone()) else {
            return;
        };
        let Some(api) = self.api(cx) else {
            return;
        };
        self.note_recent(&id);
        let ids: Vec<TrackId> = tracks.iter().map(|track| track.id).collect();
        let count = tracks.len() as u32;
        let secs: u32 = tracks.iter().map(|track| track.duration_secs).sum();
        self.change(&id, cx, |playlist| {
            playlist.number_of_tracks += count;
            playlist.duration_secs += secs;
        });
        self.pages
            .update(cx, |pages, cx| pages.append_to_playlist(&id, tracks, cx));
        toast::info(format!("Added to {name}"), cx);
        self.begin(&id);
        let playlist = id.clone();
        let sent = ids.clone();
        let work = async move { api.add_tracks(&playlist, &sent, None).await };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                if result.is_none() {
                    this.change(&id, cx, |playlist| {
                        playlist.number_of_tracks = playlist.number_of_tracks.saturating_sub(count);
                        playlist.duration_secs = playlist.duration_secs.saturating_sub(secs);
                    });
                    this.pages
                        .update(cx, |pages, cx| pages.take_last_from_playlist(&id, &ids, cx));
                    toast::error(format!("Couldn't add to {name}"), cx);
                }
                this.end(&id, result.map(|version| version.length), cx);
            },
            cx,
        );
    }

    /// Tira da playlist a faixa que está na linha `index` da página dela —
    /// só essa ocorrência.
    pub fn remove(&mut self, id: PlaylistId, index: usize, cx: &mut Context<Self>) {
        let Some(api) = self.api(cx) else {
            return;
        };
        let Some((track, occurrence)) = self.pages.read(cx).playlist_row(&id, index) else {
            return;
        };
        self.pages
            .update(cx, |pages, cx| pages.remove_from_playlist(&id, index, cx));
        let secs = track.duration_secs;
        self.change(&id, cx, |playlist| {
            playlist.number_of_tracks = playlist.number_of_tracks.saturating_sub(1);
            playlist.duration_secs = playlist.duration_secs.saturating_sub(secs);
        });
        toast::info("Removed from playlist", cx);
        self.begin(&id);
        let playlist = id.clone();
        let wanted = track.id;
        let work = async move {
            let positions = api.positions_of(&playlist, &[wanted]).await?;
            let position = positions.get(occurrence).or(positions.last());
            match position {
                Some(position) => api
                    .remove_tracks(&playlist, &[*position])
                    .await
                    .map(|version| Some(version.length)),
                // Já não estava lá.
                None => Ok(None),
            }
        };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                if result.is_none() {
                    this.change(&id, cx, |playlist| {
                        playlist.number_of_tracks += 1;
                        playlist.duration_secs += secs;
                    });
                    this.pages.update(cx, |pages, cx| {
                        pages.insert_into_playlist(&id, index, track, cx)
                    });
                    toast::error("Couldn't remove from playlist", cx);
                }
                this.end(&id, result.flatten(), cx);
            },
            cx,
        );
    }

    /// O "tentar de novo" de uma leitura que falhou.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.list = Loadable::Loading;
        self.fetch(cx);
        cx.notify();
    }

    fn api(&self, cx: &App) -> Option<Arc<TidalApi>> {
        self.account.as_ref()?;
        self.session.read(cx).api()
    }

    fn note_recent(&mut self, id: &PlaylistId) {
        self.recent.retain(|known| known != id);
        self.recent.insert(0, id.clone());
        self.recent.truncate(RECENT_CAP);
    }

    /// Muda a playlist onde ela aparece: na lista e na página aberta.
    fn change(
        &mut self,
        id: &PlaylistId,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut model::Playlist),
    ) {
        let page = self.pages.read(cx).playlist_header(id).cloned();
        let listed = match &mut self.list {
            Loadable::Ready { data, .. } => data.iter_mut().find(|playlist| playlist.id == *id),
            _ => None,
        };
        let changed = match listed {
            Some(playlist) => {
                change(playlist);
                Some(playlist.clone())
            }
            None => page.clone().map(|mut playlist| {
                change(&mut playlist);
                playlist
            }),
        };
        self.revision += 1;
        if let (Some(changed), Some(mut header)) = (changed, page) {
            header.title = changed.title;
            header.description = changed.description;
            header.image = changed.image;
            header.square_image = changed.square_image;
            header.number_of_tracks = changed.number_of_tracks;
            header.duration_secs = changed.duration_secs;
            self.pages
                .update(cx, |pages, cx| pages.set_playlist_header(header, cx));
        }
        self.listed(cx);
        cx.notify();
    }

    /// A lista mudou (ou chegou): vira o snapshot da conta e informa os
    /// favoritos de quais são dela.
    fn listed(&self, cx: &mut Context<Self>) {
        let Loadable::Ready { data, .. } = &self.list else {
            return;
        };
        if let (Some(dirs), Some(id)) = (&self.dirs, &self.account) {
            AccountCache::new(dirs, id).save_library(data);
        }
        note_own(data, cx);
    }

    fn begin(&mut self, id: &PlaylistId) {
        *self.pending.entry(id.clone()).or_default() += 1;
        self.revision += 1;
    }

    /// Uma escrita respondeu. Com a fila da playlist vazia, vale o número
    /// de itens que o TIDAL deu (`length`) e a página aberta é relida.
    fn end(&mut self, id: &PlaylistId, length: Option<u32>, cx: &mut Context<Self>) {
        self.revision += 1;
        let Some(pending) = self.pending.get_mut(id) else {
            return;
        };
        *pending -= 1;
        if *pending > 0 {
            return;
        }
        self.pending.remove(id);
        if let Some(length) = length {
            self.change(id, cx, |playlist| playlist.number_of_tracks = length);
        }
        let route = Route::Playlist(id.clone());
        self.pages.update(cx, |pages, cx| pages.refresh(&route, cx));
    }

    /// Enfileira `work` atrás das escritas anteriores de `key` e entrega o
    /// resultado (`None` na falha) a `then`, se a conta ainda é a mesma.
    fn run<T: Send + 'static>(
        &mut self,
        key: String,
        work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
        then: impl FnOnce(&mut Self, Option<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (done, next) = oneshot::channel::<()>();
        let previous = self.tails.insert(key, next);
        let job = crate::runtime::spawn(async move {
            if let Some(previous) = previous {
                // O fim da anterior fecha o canal.
                let _ = previous.await;
            }
            let result = work.await;
            drop(done);
            result
        });
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let result = match job.await {
                Ok(Ok(value)) => Some(value),
                Ok(Err(error)) => {
                    log::warn!("o TIDAL recusou um pedido de playlists: {error}");
                    None
                }
                Err(error) => {
                    log::warn!("um pedido de playlists caiu: {error}");
                    None
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.era == era {
                    then(this, result, cx);
                }
            });
        })
        .detach();
    }

    /// A sessão mudou: no `SignedIn` o cache da conta pinta a lista na hora
    /// e a resposta viva é pedida; fora dele, nada da conta anterior fica.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user } => Some(user.id.to_string()),
            _ => None,
        };
        if account == self.account {
            return;
        }
        self.era = self.era.wrapping_add(1);
        self.fetch_era = self.fetch_era.wrapping_add(1);
        self.account = account.clone();
        self.list = Loadable::Loading;
        self.recent.clear();
        self.tails.clear();
        self.pending.clear();
        self.checking.clear();
        cx.emit(Event::Reset);
        if let Some(id) = account {
            // Cache-first, com a leitura no FUNDO (nada de disco na thread
            // da UI).
            self.load_cache(id, cx);
            self.fetch(cx);
        }
        cx.notify();
    }

    /// Lê o snapshot da conta no runtime e pinta SE a lista ainda está a
    /// caminho: a resposta viva vem por cima.
    fn load_cache(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(dirs) = self.dirs.clone() else {
            return;
        };
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let read = crate::runtime::spawn(async move {
                let cache = AccountCache::new(&dirs, &id);
                tokio::task::spawn_blocking(move || cache.load_library()).await
            })
            .await;
            // Leitura morta é o mesmo que ausente.
            let Ok(Ok(Some(library))) = read else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era || !matches!(this.list, Loadable::Loading) {
                    return;
                }
                note_own(&library, cx);
                this.list = Loadable::Ready {
                    data: library,
                    generation: this.fetch_era,
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Pede a lista inteira (paginada, com teto).
    fn fetch(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api(cx) else {
            return;
        };
        self.fetch_era = self.fetch_era.wrapping_add(1);
        let era = self.fetch_era;
        let revision = self.revision;
        let load = crate::runtime::spawn(async move {
            let mut all: Vec<model::Playlist> = Vec::new();
            loop {
                let page = api.user_playlists(all.len() as u32, PLAYLISTS_PAGE).await?;
                let more = page.has_more();
                all.extend(page.items);
                if !more || all.len() >= PLAYLISTS_FETCH_CAP {
                    break;
                }
            }
            Ok::<_, ApiError>(all)
        });
        cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| (CRASH_NOTICE.to_string(), false))
                .and_then(|page| {
                    page.map_err(|error| {
                        let offline = matches!(error, ApiError::Network(_));
                        (error.to_string(), offline)
                    })
                });
            let _ = this.update(cx, |this, cx| this.apply_list(era, revision, result, cx));
        })
        .detach();
    }

    /// A lista chegou. Geração velha é descartada; a que saiu antes de uma
    /// escrita é pedida de novo. Falha com a lista a caminho vira
    /// `Failed`; com o cache pintado, o cache fica.
    fn apply_list(
        &mut self,
        era: u64,
        revision: u64,
        result: Result<Vec<model::Playlist>, (String, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.fetch_era != era {
            return;
        }
        match result {
            Ok(_) if revision != self.revision => self.fetch(cx),
            Ok(list) => {
                self.list = Loadable::Ready {
                    data: list,
                    generation: era,
                };
                self.listed(cx);
            }
            Err((notice, offline)) => {
                if matches!(self.list, Loadable::Loading) {
                    self.list = Loadable::Failed {
                        notice,
                        offline,
                        generation: era,
                    };
                }
            }
        }
        cx.notify();
    }
}

fn queue_of(id: &PlaylistId) -> String {
    format!("playlist:{}", id.0)
}

/// Conta aos favoritos quais playlists são da conta.
fn note_own(playlists: &[model::Playlist], cx: &mut Context<Playlists>) {
    if let Some(favorites) = favorites::shared(cx) {
        favorites.update(cx, |favorites, cx| {
            favorites.note_own_playlists(playlists, cx)
        });
    }
}
