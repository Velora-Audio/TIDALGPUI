//! As playlists e pastas da conta: uma entidade só ([`shared`]), de onde a
//! sidebar, a Coleção, os menus e os diálogos leem e por onde escrevem.
//!
//! **Cache-first**: o snapshot da conta em disco pinta a lista na hora e a
//! resposta viva entra por cima, atrás de uma geração.
//!
//! **Otimismo**: a escrita aparece na lista e na página aberta antes da
//! resposta; a recusa desfaz só o que nenhuma escrita mais nova tocou e
//! avisa. As escritas de uma mesma playlist vão ao TIDAL em fila, na ordem
//! em que foram pedidas, e a página só é relida quando a fila dela esvazia.
//! Criar é a exceção: sem id não há o que mostrar, então o diálogo espera.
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
use crate::error_text::api_error_text;
use crate::favorites;
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages};
use crate::router::{Route, Router};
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

/// A fila das escritas de pastas.
const FOLDERS_QUEUE: &str = "folders";

/// O prefixo do id de uma pasta que o TIDAL ainda não confirmou.
const PENDING_FOLDER: &str = "pending-";

/// Uma playlist a criar.
#[derive(Clone, Default)]
pub struct Draft {
    pub title: String,
    pub description: String,
    pub public: bool,
    /// As faixas, na ordem em que entram.
    pub tracks: Vec<TrackId>,
    /// Os bytes da capa escolhida.
    pub cover: Option<Vec<u8>>,
}

/// O que uma edição muda: `None` fica como está.
#[derive(Clone, Default)]
pub struct Changes {
    pub title: Option<String>,
    pub description: Option<String>,
    pub public: Option<bool>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.title.is_none() && self.description.is_none() && self.public.is_none()
    }

    fn fields(&self) -> impl Iterator<Item = Field> {
        [
            self.title.as_ref().map(|_| Field::Title),
            self.description.as_ref().map(|_| Field::Description),
            self.public.map(|_| Field::Public),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Title,
    Description,
    Public,
}

/// Os detalhes que o TIDAL tem, para onde uma recusa volta.
#[derive(Clone)]
struct Details {
    title: String,
    description: Option<String>,
    public: Option<bool>,
}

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
    /// A criação ou edição de número `request` terminou.
    Saved { request: u64, ok: bool },
    /// A conta saiu ou trocou: o que estava aberto era dela.
    Reset,
}

#[derive(Clone, Copy, PartialEq)]
enum Folders {
    Missing,
    Loading,
    Loaded,
}

/// Uma escrita de pasta ainda no ar.
enum FolderWrite {
    Create {
        id: String,
        name: String,
        playlist: Option<PlaylistId>,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        playlist: PlaylistId,
        folder: Option<String>,
    },
    Delete {
        id: String,
    },
}

impl FolderWrite {
    fn apply(&self, folders: &mut Vec<model::PlaylistFolder>) {
        match self {
            Self::Create { id, name, playlist } => {
                if let Some(playlist) = playlist {
                    take_from_folders(folders, playlist);
                }
                folders.push(model::PlaylistFolder {
                    id: id.clone(),
                    name: name.clone(),
                    parent: None,
                    playlists: playlist.iter().cloned().collect(),
                });
            }
            Self::Rename { id, name } => {
                if let Some(folder) = folders.iter_mut().find(|folder| folder.id == *id) {
                    folder.name.clone_from(name);
                }
            }
            Self::Move { playlist, folder } => {
                take_from_folders(folders, playlist);
                if let Some(target) = folders
                    .iter_mut()
                    .find(|known| Some(&known.id) == folder.as_ref())
                {
                    // O TIDAL lista a mais nova primeiro.
                    target.playlists.insert(0, playlist.clone());
                }
            }
            Self::Delete { id } => {
                let Some(at) = folders.iter().position(|folder| folder.id == *id) else {
                    return;
                };
                let removed = folders.remove(at);
                for folder in folders {
                    if folder.parent.as_ref() == Some(id) {
                        folder.parent.clone_from(&removed.parent);
                    }
                }
            }
        }
    }
}

fn take_from_folders(folders: &mut [model::PlaylistFolder], playlist: &PlaylistId) {
    for folder in folders {
        folder.playlists.retain(|held| held != playlist);
    }
}

pub struct Playlists {
    session: Entity<Session>,
    pages: Entity<Pages>,
    router: Entity<Router>,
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
    /// As playlists que estão sendo apagadas.
    deleting: HashSet<PlaylistId>,
    /// As usadas há pouco, a mais recente primeiro.
    recent: Vec<PlaylistId>,
    visibility: HashMap<PlaylistId, bool>,
    asked_visibility: HashSet<PlaylistId>,
    /// As pastas como o TIDAL as confirmou.
    confirmed_folders: Vec<model::PlaylistFolder>,
    /// As escritas de pasta no ar, na ordem pedida.
    folder_writes: Vec<(u64, FolderWrite)>,
    /// As confirmadas com as escritas no ar por cima: o que se mostra.
    folders: Vec<model::PlaylistFolder>,
    folders_state: Folders,
    /// As playlists tocadas há pouco segundo o TIDAL, a mais recente
    /// primeiro.
    history: Vec<PlaylistId>,
    /// A numeração dos pedidos (diálogos, campos editados, pastas).
    requests: u64,
    /// O fim de cada fila de escritas.
    tails: HashMap<String, oneshot::Receiver<()>>,
    /// Quantas escritas cada playlist tem no ar.
    pending: HashMap<PlaylistId, u32>,
    confirmed: HashMap<PlaylistId, Details>,
    latest: HashMap<(PlaylistId, Field), u64>,
    /// As verificações de duplicata no ar.
    checking: HashSet<(PlaylistId, Vec<TrackId>)>,
    _session: Subscription,
    /// Repinta quem observa quando uma página carrega (o subtítulo das
    /// curtidas na sidebar conta a página delas).
    _pages: Subscription,
}

impl EventEmitter<Event> for Playlists {}

struct Shared(Entity<Playlists>);

impl Global for Shared {}

/// Cria as playlists da sessão e as publica para [`shared`].
pub fn install(
    session: Entity<Session>,
    pages: Entity<Pages>,
    router: Entity<Router>,
    dirs: Option<AppDirs>,
    cx: &mut App,
) -> Entity<Playlists> {
    let playlists = cx.new(|cx| Playlists::new(session, pages, router, dirs, cx));
    cx.set_global(Shared(playlists.clone()));
    playlists
}

/// As playlists publicadas; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<Playlists>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// As faixas da rota, quando a página dela está pronta com TODAS.
pub fn loaded_tracks(route: &Route, cx: &App) -> Option<Vec<model::Track>> {
    shared(cx)?.read(cx).pages.read(cx).whole_tracks(route)
}

/// Redesenha a view quando as playlists mudam.
pub fn observe<V: 'static>(cx: &mut Context<V>) -> Option<Subscription> {
    shared(cx).map(|playlists| cx.observe(&playlists, |_, _, cx| cx.notify()))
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
        router: Entity<Router>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            pages,
            router,
            dirs,
            account: None,
            era: 0,
            list: Loadable::Loading,
            fetch_era: 0,
            revision: 0,
            deleting: HashSet::new(),
            recent: Vec::new(),
            visibility: HashMap::new(),
            asked_visibility: HashSet::new(),
            confirmed_folders: Vec::new(),
            folder_writes: Vec::new(),
            folders: Vec::new(),
            folders_state: Folders::Missing,
            history: Vec::new(),
            requests: 0,
            tails: HashMap::new(),
            pending: HashMap::new(),
            confirmed: HashMap::new(),
            latest: HashMap::new(),
            checking: HashSet::new(),
            _session,
            _pages,
        };
        this.session_changed(cx);
        this
    }

    /// Quantas faixas curtidas a conta tem, quando a página delas já
    /// carregou (o subtítulo da linha "Liked Songs" na sidebar).
    pub fn liked_count(&self, cx: &App) -> Option<u32> {
        let Loadable::Ready { data, .. } = self.pages.read(cx).page(&Route::LikedSongs)? else {
            return None;
        };
        let PageData::LikedSongs(liked) = data else {
            return None;
        };
        Some(liked.tracks.total())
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

    /// A playlist é da conta: dá para editar, apagar e mexer nas faixas.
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

    /// Se a playlist é pública; `None` enquanto não se sabe.
    pub fn visibility(&self, id: &PlaylistId) -> Option<bool> {
        self.visibility.get(id).copied()
    }

    /// Pergunta ao TIDAL se a playlist é pública, se ainda não se sabe.
    pub fn ensure_visibility(&mut self, id: &PlaylistId, cx: &mut Context<Self>) {
        if self.visibility.contains_key(id) {
            return;
        }
        let Some(api) = self.api(cx) else {
            return;
        };
        if !self.asked_visibility.insert(id.clone()) {
            return;
        }
        let asked = id.clone();
        let read = crate::runtime::spawn(async move { api.playlist_visibility(&asked).await });
        let id = id.clone();
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.asked_visibility.remove(&id);
                if let Ok(Ok(Some(public))) = result {
                    // Uma escrita feita nesse meio tempo vale mais.
                    this.visibility.entry(id).or_insert(public);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// As pastas da conta (as que o TIDAL já confirmou).
    pub fn folders(&self) -> impl Iterator<Item = &model::PlaylistFolder> {
        self.folders
            .iter()
            .filter(|folder| !folder.id.starts_with(PENDING_FOLDER))
    }

    /// Todas as pastas mostradas, com a que ainda está a caminho.
    pub fn shown_folders(&self) -> &[model::PlaylistFolder] {
        &self.folders
    }

    /// A conta das playlists; `None` sem sessão.
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    /// As playlists tocadas há pouco segundo o TIDAL.
    pub fn history(&self) -> &[PlaylistId] {
        &self.history
    }

    /// O TIDAL disse o que foi tocado há pouco.
    pub fn note_history(&mut self, history: Vec<PlaylistId>, cx: &mut Context<Self>) {
        if self.history != history {
            self.history = history;
            cx.notify();
        }
    }

    /// Lê as pastas, se ainda faltam.
    pub fn ensure_folders(&mut self, cx: &mut Context<Self>) {
        if self.folders_state != Folders::Missing {
            return;
        }
        let Some(api) = self.api(cx) else {
            return;
        };
        self.folders_state = Folders::Loading;
        let work = async move { api.playlist_folders().await };
        self.run(
            FOLDERS_QUEUE.into(),
            work,
            |this, result, cx| {
                match result {
                    Some(folders) => {
                        this.confirmed_folders = folders;
                        this.folders_state = Folders::Loaded;
                    }
                    None => this.folders_state = Folders::Missing,
                }
                this.show_folders(cx);
            },
            cx,
        );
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
                    None => toast::error(messages::COULDNT_ADD_TO.fill(&[("name", &name)]), cx),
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
        toast::info(messages::ADDED_TO.fill(&[("name", &name)]), cx);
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
                    toast::error(messages::COULDNT_ADD_TO.fill(&[("name", &name)]), cx);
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
        toast::info(messages::REMOVED_FROM_PLAYLIST.text(), cx);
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
                    toast::error(messages::REMOVE_FAILED.text(), cx);
                }
                this.end(&id, result.flatten(), cx);
            },
            cx,
        );
    }

    /// Tira da playlist as linhas `indices` da página dela (a seleção
    /// múltipla): a página muda na hora, uma única chamada `remove_tracks`
    /// leva as posições (com o ETag) e a recusa devolve as linhas.
    pub fn remove_many(&mut self, id: PlaylistId, mut indices: Vec<usize>, cx: &mut Context<Self>) {
        indices.sort_unstable();
        indices.dedup();
        if let [only] = indices.as_slice() {
            return self.remove(id, *only, cx);
        }
        let Some(api) = self.api(cx) else {
            return;
        };
        let (rows, local) = {
            let pages = self.pages.read(cx);
            let rows: Vec<(usize, model::Track, usize)> = indices
                .iter()
                .filter_map(|index| {
                    pages
                        .playlist_row(&id, *index)
                        .map(|(track, occurrence)| (*index, track, occurrence))
                })
                .collect();
            (rows, pages.playlist_track_ids(&id))
        };
        if rows.is_empty() {
            return;
        }
        let count = rows.len() as u32;
        let secs: u32 = rows.iter().map(|(_, track, _)| track.duration_secs).sum();
        self.pages.update(cx, |pages, cx| {
            for (index, _, _) in rows.iter().rev() {
                pages.remove_from_playlist(&id, *index, cx);
            }
        });
        self.change(&id, cx, |playlist| {
            playlist.number_of_tracks = playlist.number_of_tracks.saturating_sub(count);
            playlist.duration_secs = playlist.duration_secs.saturating_sub(secs);
        });
        toast::info(
            if count == 1 {
                messages::REMOVED_FROM_PLAYLIST.text().to_string()
            } else {
                messages::REMOVED_TRACKS.fill(count as u64, &[])
            },
            cx,
        );
        self.begin(&id);
        let playlist = id.clone();
        let wanted: Vec<(TrackId, usize)> = rows
            .iter()
            .map(|(_, track, occurrence)| (track.id, *occurrence))
            .collect();
        let work = async move {
            let positions = chosen_positions(&api, &playlist, &wanted, local.as_deref()).await?;
            if positions.is_empty() {
                // Já não estavam lá.
                return Ok(None);
            }
            api.remove_tracks(&playlist, &positions)
                .await
                .map(|version| Some(version.length))
        };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                if result.is_none() {
                    this.change(&id, cx, |playlist| {
                        playlist.number_of_tracks += count;
                        playlist.duration_secs += secs;
                    });
                    // Do menor índice para o maior: cada volta devolve a
                    // linha à posição em que estava.
                    this.pages.update(cx, |pages, cx| {
                        for (index, track, _) in rows {
                            pages.insert_into_playlist(&id, index, track, cx);
                        }
                    });
                    toast::error(messages::REMOVE_FAILED.text(), cx);
                }
                this.end(&id, result.flatten(), cx);
            },
            cx,
        );
    }

    /// Cria a playlist e abre a página dela; as faixas e a capa vão em
    /// seguida. Devolve o número do pedido ([`Event::Saved`]).
    pub fn create(&mut self, draft: Draft, cx: &mut Context<Self>) -> Option<u64> {
        let api = self.api(cx)?;
        let request = self.next_request();
        let work = {
            let api = api.clone();
            let draft = draft.clone();
            async move {
                api.create_playlist(&draft.title, &draft.description, draft.public, None)
                    .await
            }
        };
        self.run(
            "create".into(),
            work,
            move |this, result, cx| {
                let ok = result.is_some();
                match result {
                    Some((id, _)) => this.created(api, id, draft, cx),
                    None => {
                        toast::error(messages::CREATE_FAILED.text(), cx);
                        // O TIDAL pode ter criado antes de falhar.
                        this.fetch(cx);
                    }
                }
                cx.emit(Event::Saved { request, ok });
            },
            cx,
        );
        Some(request)
    }

    fn created(
        &mut self,
        api: Arc<TidalApi>,
        id: PlaylistId,
        draft: Draft,
        cx: &mut Context<Self>,
    ) {
        let creator_name = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.name.clone()),
            _ => None,
        };
        let playlist = model::Playlist {
            id: id.clone(),
            title: draft.title.clone(),
            description: Some(draft.description).filter(|text| !text.is_empty()),
            creator_name,
            image: None,
            square_image: None,
            number_of_tracks: draft.tracks.len() as u32,
            duration_secs: 0,
            last_updated: None,
            public: None,
            followers: None,
        };
        self.visibility.insert(id.clone(), draft.public);
        self.revision += 1;
        if let Loadable::Ready { data, .. } = &mut self.list {
            data.retain(|known| known.id != id);
            data.insert(0, playlist);
        } else {
            self.list = Loadable::Ready {
                data: vec![playlist],
                generation: self.fetch_era,
            };
            self.fetch(cx);
        }
        self.listed(cx);
        toast::info(messages::PLAYLIST_CREATED.text(), cx);
        self.router.update(cx, |router, cx| {
            router.open(Route::Playlist(id.clone()), cx)
        });
        if !draft.tracks.is_empty() {
            self.note_recent(&id);
            self.begin(&id);
            let name = draft.title;
            let tracks = draft.tracks;
            let api = api.clone();
            let playlist = id.clone();
            let work = async move { api.add_tracks(&playlist, &tracks, None).await };
            let id = id.clone();
            self.run(
                queue_of(&id),
                work,
                move |this, result, cx| {
                    if result.is_none() {
                        this.change(&id, cx, |playlist| playlist.number_of_tracks = 0);
                        toast::error(messages::COULDNT_ADD_TO.fill(&[("name", &name)]), cx);
                    }
                    this.end(&id, result.map(|version| version.length), cx);
                },
                cx,
            );
        }
        if let Some(cover) = draft.cover {
            self.begin(&id);
            let playlist = id.clone();
            let work = async move { upload_cover(&api, &playlist, &cover).await };
            self.run(
                queue_of(&id),
                work,
                move |this, result, cx| {
                    match result {
                        Some(read) => this.show_cover(&id, read, cx),
                        None => toast::error(messages::UPDATE_FAILED.text(), cx),
                    }
                    this.end(&id, None, cx);
                },
                cx,
            );
        }
        cx.notify();
    }

    /// Edita título, descrição, visibilidade e capa. Devolve o número do
    /// pedido ([`Event::Saved`]); `None` quando não há o que mandar.
    pub fn update(
        &mut self,
        id: PlaylistId,
        changes: Changes,
        cover: Option<Vec<u8>>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if changes.is_empty() && cover.is_none() {
            return None;
        }
        self.write_details(id, changes, cover, messages::PLAYLIST_UPDATED.text(), cx)
    }

    /// "Make public" / "Make private".
    pub fn set_public(&mut self, id: PlaylistId, public: bool, cx: &mut Context<Self>) {
        let changes = Changes {
            public: Some(public),
            ..Changes::default()
        };
        let notice = if public {
            messages::NOW_PUBLIC.text()
        } else {
            messages::NOW_PRIVATE.text()
        };
        self.write_details(id, changes, None, notice, cx);
    }

    fn write_details(
        &mut self,
        id: PlaylistId,
        changes: Changes,
        cover: Option<Vec<u8>>,
        notice: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let playlist = self.get(&id)?;
        let current = Details {
            title: playlist.title.clone(),
            description: playlist.description.clone(),
            public: self.visibility(&id),
        };
        let api = self.api(cx)?;
        let request = self.next_request();
        self.confirmed.entry(id.clone()).or_insert(current);
        for field in changes.fields() {
            self.latest.insert((id.clone(), field), request);
        }
        self.change(&id, cx, |playlist| {
            if let Some(title) = &changes.title {
                playlist.title.clone_from(title);
            }
            if let Some(description) = &changes.description {
                playlist.description = Some(description.clone()).filter(|text| !text.is_empty());
            }
        });
        if let Some(public) = changes.public {
            self.visibility.insert(id.clone(), public);
        }
        let text_changed = !changes.is_empty();
        if text_changed {
            toast::info(notice, cx);
        }
        self.begin(&id);
        let playlist = id.clone();
        let sent = changes.clone();
        let work = async move {
            let text = api
                .update_playlist(
                    &playlist,
                    sent.title.as_deref(),
                    sent.description.as_deref(),
                    sent.public,
                )
                .await;
            let cover = match &cover {
                Some(cover) => Some(upload_cover(&api, &playlist, cover).await),
                None => None,
            };
            Ok::<_, ApiError>((text, cover))
        };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                let (text, cover) = match result {
                    Some((text, cover)) => (
                        text.map_err(|error| log::warn!("a playlist não mudou: {error}"))
                            .is_ok(),
                        cover,
                    ),
                    None => (false, None),
                };
                if text {
                    this.confirm_details(&id, &changes);
                } else {
                    this.revert_details(&id, &changes, request, cx);
                }
                let cover = match cover {
                    Some(Ok(read)) => {
                        this.show_cover(&id, read, cx);
                        if !text_changed {
                            toast::info(notice, cx);
                        }
                        true
                    }
                    Some(Err(error)) => {
                        log::warn!("a capa não subiu: {error}");
                        false
                    }
                    None => true,
                };
                let ok = text && cover;
                if !ok {
                    toast::error(messages::UPDATE_FAILED.text(), cx);
                }
                this.end(&id, None, cx);
                cx.emit(Event::Saved { request, ok });
            },
            cx,
        );
        Some(request)
    }

    fn confirm_details(&mut self, id: &PlaylistId, changes: &Changes) {
        let Some(confirmed) = self.confirmed.get_mut(id) else {
            return;
        };
        if let Some(title) = &changes.title {
            confirmed.title.clone_from(title);
        }
        if let Some(description) = &changes.description {
            confirmed.description = Some(description.clone()).filter(|text| !text.is_empty());
        }
        if changes.public.is_some() {
            confirmed.public = changes.public;
        }
    }

    /// A recusa: volta ao que o TIDAL tem cada campo que nenhum pedido mais
    /// novo mexeu.
    fn revert_details(
        &mut self,
        id: &PlaylistId,
        changes: &Changes,
        request: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(confirmed) = self.confirmed.get(id).cloned() else {
            return;
        };
        let stale: Vec<Field> = changes
            .fields()
            .filter(|field| self.latest.get(&(id.clone(), *field)) == Some(&request))
            .collect();
        if stale.contains(&Field::Public) {
            match confirmed.public {
                Some(public) => self.visibility.insert(id.clone(), public),
                None => self.visibility.remove(id),
            };
        }
        self.change(id, cx, |playlist| {
            if stale.contains(&Field::Title) {
                playlist.title = confirmed.title;
            }
            if stale.contains(&Field::Description) {
                playlist.description = confirmed.description;
            }
        });
    }

    fn show_cover(&mut self, id: &PlaylistId, read: model::Playlist, cx: &mut Context<Self>) {
        self.change(id, cx, |playlist| {
            playlist.image = read.image;
            playlist.square_image = read.square_image;
        });
    }

    /// Apaga a playlist (já confirmado): ela sai da lista na hora e a
    /// página dela fecha.
    pub fn delete(&mut self, id: PlaylistId, cx: &mut Context<Self>) {
        let Some(api) = self.api(cx) else {
            return;
        };
        let Loadable::Ready { data, .. } = &mut self.list else {
            return;
        };
        let Some(index) = data.iter().position(|playlist| playlist.id == id) else {
            return;
        };
        let removed = data.remove(index);
        self.revision += 1;
        self.deleting.insert(id.clone());
        let route = Route::Playlist(id.clone());
        if *self.router.read(cx).current() == route {
            self.router
                .update(cx, |router, cx| router.open(Route::Collection, cx));
        }
        self.pages.update(cx, |pages, cx| pages.forget(&route, cx));
        self.listed(cx);
        toast::info(messages::PLAYLIST_DELETED.text(), cx);
        let playlist = id.clone();
        let work = async move { api.delete_playlist(&playlist).await };
        self.run(
            queue_of(&id),
            work,
            move |this, result, cx| {
                this.revision += 1;
                this.deleting.remove(&id);
                if result.is_some() {
                    this.recent.retain(|known| *known != id);
                    this.visibility.remove(&id);
                } else {
                    if let Loadable::Ready { data, .. } = &mut this.list
                        && !data.iter().any(|playlist| playlist.id == id)
                    {
                        data.insert(index.min(data.len()), removed);
                    }
                    this.listed(cx);
                    toast::error(messages::DELETE_FAILED.text(), cx);
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    /// Cria uma pasta e, com `playlist`, a põe nela.
    pub fn create_folder(
        &mut self,
        name: String,
        playlist: Option<PlaylistId>,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.api(cx) else {
            return;
        };
        let pending = format!("{PENDING_FOLDER}{}", self.next_request());
        let request = self.write_folders(
            FolderWrite::Create {
                id: pending,
                name: name.clone(),
                playlist: playlist.clone(),
            },
            cx,
        );
        toast::info(messages::FOLDER_CREATED.text(), cx);
        let work = async move {
            // O TIDAL não devolve o id da pasta nova: é a que não estava.
            let before: HashSet<String> = api
                .playlist_folders()
                .await?
                .into_iter()
                .map(|folder| folder.id)
                .collect();
            api.create_folder(&name, None).await?;
            let after = api.playlist_folders().await?;
            // `Err(())`: a pasta nasceu, mas a playlist não foi para ela.
            let moved = match playlist {
                Some(playlist) => {
                    let new = after
                        .iter()
                        .find(|folder| folder.name == name && !before.contains(&folder.id))
                        .map(|folder| folder.id.clone());
                    match new {
                        Some(new) => api
                            .move_playlists_to_folder(std::slice::from_ref(&playlist), Some(&new))
                            .await
                            .map(|()| Some((playlist, new)))
                            .map_err(|_| ()),
                        None => Err(()),
                    }
                }
                None => Ok(None),
            };
            Ok::<_, ApiError>((after, moved))
        };
        self.run(
            FOLDERS_QUEUE.into(),
            work,
            move |this, result, cx| {
                this.take_folder_write(request);
                match result {
                    Some((folders, moved)) => {
                        this.confirmed_folders = folders;
                        this.folders_state = Folders::Loaded;
                        match moved {
                            Ok(Some((playlist, folder))) => FolderWrite::Move {
                                playlist,
                                folder: Some(folder),
                            }
                            .apply(&mut this.confirmed_folders),
                            Ok(None) => {}
                            Err(()) => toast::error(messages::MOVE_FAILED.text(), cx),
                        }
                    }
                    None => toast::error(messages::FOLDER_CREATE_FAILED.text(), cx),
                }
                this.show_folders(cx);
            },
            cx,
        );
    }

    pub fn rename_folder(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let Some(api) = self.api(cx) else {
            return;
        };
        if !self.folders.iter().any(|folder| folder.id == id) {
            return;
        }
        let request = self.write_folders(
            FolderWrite::Rename {
                id: id.clone(),
                name: name.clone(),
            },
            cx,
        );
        toast::info(messages::FOLDER_RENAMED.text(), cx);
        let work = async move { api.rename_folder(&id, &name).await };
        self.run(
            FOLDERS_QUEUE.into(),
            work,
            move |this, result, cx| {
                this.settle_folder_write(request, result.is_some(), cx);
                if result.is_none() {
                    toast::error(messages::FOLDER_RENAME_FAILED.text(), cx);
                }
            },
            cx,
        );
    }

    /// Move a playlist para a pasta (`None`: a raiz).
    pub fn move_to_folder(
        &mut self,
        playlist: PlaylistId,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = self.api(cx) else {
            return;
        };
        let request = self.write_folders(
            FolderWrite::Move {
                playlist: playlist.clone(),
                folder: folder.clone(),
            },
            cx,
        );
        toast::info(messages::PLAYLIST_MOVED.text(), cx);
        let work = async move {
            api.move_playlists_to_folder(std::slice::from_ref(&playlist), folder.as_deref())
                .await
        };
        self.run(
            FOLDERS_QUEUE.into(),
            work,
            move |this, result, cx| {
                this.settle_folder_write(request, result.is_some(), cx);
                if result.is_none() {
                    toast::error(messages::MOVE_FAILED.text(), cx);
                }
            },
            cx,
        );
    }

    /// Apaga a pasta; as playlists dela ficam, na raiz.
    pub fn delete_folder(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(api) = self.api(cx) else {
            return;
        };
        let Some(folder) = self.folders.iter().find(|folder| folder.id == id) else {
            return;
        };
        let playlists = folder.playlists.clone();
        let request = self.write_folders(FolderWrite::Delete { id: id.clone() }, cx);
        toast::info(messages::FOLDER_DELETED.text(), cx);
        let moved = playlists.clone();
        let work = async move {
            if !moved.is_empty() {
                api.move_playlists_to_folder(&moved, None).await?;
            }
            // A pasta pode ficar (tem subpasta, ou a retirada falhou) com as
            // playlists já na raiz.
            let removed = api.delete_folder(&id, &[]).await;
            if let Err(error) = &removed {
                log::warn!("a pasta não saiu: {error}");
            }
            Ok::<_, ApiError>(removed.is_ok())
        };
        self.run(
            FOLDERS_QUEUE.into(),
            work,
            move |this, result, cx| {
                if result == Some(false) {
                    for playlist in playlists {
                        FolderWrite::Move {
                            playlist,
                            folder: None,
                        }
                        .apply(&mut this.confirmed_folders);
                    }
                }
                this.settle_folder_write(request, result == Some(true), cx);
                if result != Some(true) {
                    toast::error(messages::FOLDER_DELETE_FAILED.text(), cx);
                }
            },
            cx,
        );
    }

    /// Põe uma escrita de pasta na fila do que se mostra.
    fn write_folders(&mut self, write: FolderWrite, cx: &mut Context<Self>) -> u64 {
        let request = self.next_request();
        self.folder_writes.push((request, write));
        self.show_folders(cx);
        request
    }

    fn take_folder_write(&mut self, request: u64) -> Option<FolderWrite> {
        let at = self
            .folder_writes
            .iter()
            .position(|(known, _)| *known == request)?;
        Some(self.folder_writes.remove(at).1)
    }

    /// A resposta de uma escrita: aceita, ela passa às confirmadas;
    /// recusada, só ela deixa de ser mostrada.
    fn settle_folder_write(&mut self, request: u64, accepted: bool, cx: &mut Context<Self>) {
        if let Some(write) = self.take_folder_write(request)
            && accepted
        {
            write.apply(&mut self.confirmed_folders);
        }
        self.show_folders(cx);
    }

    fn show_folders(&mut self, cx: &mut Context<Self>) {
        let mut folders = self.confirmed_folders.clone();
        for (_, write) in &self.folder_writes {
            write.apply(&mut folders);
        }
        self.folders = folders;
        cx.notify();
    }

    /// O "tentar de novo" de uma leitura que falhou.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.list = Loadable::Loading;
        self.fetch(cx);
        self.ensure_folders(cx);
        cx.notify();
    }

    fn api(&self, cx: &App) -> Option<Arc<TidalApi>> {
        self.account.as_ref()?;
        self.session.read(cx).api()
    }

    fn next_request(&mut self) -> u64 {
        self.requests += 1;
        self.requests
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
        self.confirmed.remove(id);
        self.latest.retain(|(known, _), _| known != id);
        if let Some(length) = length {
            self.change(id, cx, |playlist| playlist.number_of_tracks = length);
        }
        let route = Route::Playlist(id.clone());
        // A leitura logo depois de uma edição de texto ainda pode trazer o
        // texto antigo: o cabeçalho mostrado fica.
        let header = self.pages.read(cx).playlist_header(id).cloned();
        self.pages
            .update(cx, |pages, cx| pages.refresh(&route, header, cx));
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
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        };
        if account == self.account {
            return;
        }
        self.era = self.era.wrapping_add(1);
        self.fetch_era = self.fetch_era.wrapping_add(1);
        self.account = account.clone();
        self.list = Loadable::Loading;
        self.deleting.clear();
        self.recent.clear();
        self.visibility.clear();
        self.asked_visibility.clear();
        self.confirmed_folders.clear();
        self.folder_writes.clear();
        self.folders.clear();
        self.folders_state = Folders::Missing;
        self.history.clear();
        self.tails.clear();
        self.pending.clear();
        self.confirmed.clear();
        self.latest.clear();
        self.checking.clear();
        cx.emit(Event::Reset);
        if let Some(id) = account {
            // Cache-first, com a leitura no FUNDO (nada de disco na thread
            // da UI).
            self.load_cache(id, cx);
            self.fetch(cx);
            self.ensure_folders(cx);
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
                .map_err(|_| (messages::SOMETHING_WRONG.text().to_string(), false))
                .and_then(|page| {
                    page.map_err(|error| {
                        let offline = matches!(error, ApiError::Network(_));
                        (api_error_text(&error), offline)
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
            Ok(mut list) => {
                list.retain(|playlist| !self.deleting.contains(&playlist.id));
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

/// Casa cada ocorrência `(faixa, n-ésima vez)` das faixas `wanted` na
/// página (`local`, completa) com a posição que o servidor deu (`union`:
/// as posições de TODAS as ocorrências dessas faixas, em ordem). Só vale se
/// as contagens batem — senão a lista mudou lá fora e o casamento seria
/// um chute (`None`).
pub(crate) fn pair_positions(
    local: &[TrackId],
    wanted: &[TrackId],
    union: &[u32],
) -> Option<HashMap<(TrackId, usize), u32>> {
    let wanted: HashSet<TrackId> = wanted.iter().copied().collect();
    let mut seen: HashMap<TrackId, usize> = HashMap::new();
    let mut hits = Vec::new();
    for id in local.iter().filter(|id| wanted.contains(id)) {
        let occurrence = seen.entry(*id).or_default();
        hits.push((*id, *occurrence));
        *occurrence += 1;
    }
    if hits.len() != union.len() {
        return None;
    }
    let mut positions = union.to_vec();
    positions.sort_unstable();
    Some(hits.into_iter().zip(positions).collect())
}

/// As posições das ocorrências `wanted` no servidor. Com a página toda
/// carregada, uma varredura só; senão (ou se a lista mudou) uma por faixa.
async fn chosen_positions(
    api: &TidalApi,
    playlist: &PlaylistId,
    wanted: &[(TrackId, usize)],
    local: Option<&[TrackId]>,
) -> Result<Vec<u32>, ApiError> {
    let mut ids: Vec<TrackId> = Vec::new();
    for (id, _) in wanted {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    if let Some(local) = local {
        let union = api.positions_of(playlist, &ids).await?;
        if let Some(paired) = pair_positions(local, &ids, &union) {
            return Ok(wanted
                .iter()
                .filter_map(|key| paired.get(key).copied())
                .collect());
        }
    }
    let mut chosen = Vec::new();
    for id in &ids {
        let positions = api.positions_of(playlist, &[*id]).await?;
        for (_, occurrence) in wanted.iter().filter(|(wanted, _)| wanted == id) {
            if let Some(position) = positions.get(*occurrence).or(positions.last()) {
                chosen.push(*position);
            }
        }
    }
    Ok(chosen)
}

/// Sobe a capa e relê a playlist, que traz o endereço da imagem nova.
async fn upload_cover(
    api: &TidalApi,
    id: &PlaylistId,
    cover: &[u8],
) -> Result<model::Playlist, ApiError> {
    api.set_playlist_cover(id, cover).await?;
    api.playlist(id).await
}

/// Conta aos favoritos quais playlists são da conta.
fn note_own(playlists: &[model::Playlist], cx: &mut Context<Playlists>) {
    if let Some(favorites) = favorites::shared(cx) {
        favorites.update(cx, |favorites, cx| {
            favorites.note_own_playlists(playlists, cx)
        });
    }
}
