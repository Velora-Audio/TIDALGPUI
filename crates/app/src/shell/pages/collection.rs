//! A Coleção (inventário egui §20–§21): as páginas da conta com o
//! trocador de seções — Mixes & Radio, Playlists (próprias e seguidas),
//! Albums, Tracks (a tabela janelada das faixas favoritadas, a MESMA página
//! de [`Route::LikedSongs`] do armazenamento), Videos (o grid dos vídeos
//! favoritados) e Profiles. Os grids são da própria tela (uma busca
//! por sessão, em todas as páginas, atrás de geração); as faixas vêm do
//! armazenamento, que a tela garante carregado. Cada grid tem o título com
//! o "…" da ordem (gravada por conta, [`crate::library`]) e, menos os
//! mixes, o filtro. A sidebar abre uma seção com [`show_section`].
//!
//! O coração de cada linha curte e descurte ([`crate::favorites`]); as
//! playlists lidas aqui informam os favoritos de quais são da conta.
//!
//! A rota [`Route::LikedSongs`] (a linha "Liked Songs" da sidebar) é a
//! [`LikedSongsView`]: a mesma tabela das curtidas com o título da
//! página. Estados como na Home: `Loading` → esqueleto; `Failed` →
//! aviso + "Try again" (falha de rede → estado vazio offline).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity,
    Window, div, px,
};
use tidalgpui_library::{CollectionKind, CollectionRef};
use tidalgpui_model as model;
use tidalgpui_tidal::error::ApiError;

use super::cards::{self, CollectionCard};
use super::header;
use super::track_table::TrackTable;
use crate::error_text::api_error_text;
use crate::favorites;
use crate::library::{self, PageSort, Shelf};
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages};
use crate::player::{PlayContext, Player};
use crate::playlists;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shell::dialogs::{self, Request};
use crate::shell::item_menu::Subject;
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// O tamanho de cada página pedida dos grids (o teto do TIDAL).
const GRID_PAGE: u32 = 50;

/// Quantos álbuns têm as faixas lidas em paralelo no `kick_album_tracks`:
/// o bastante para andar, sem a rajada que toma 429.
const ALBUM_TRACK_JOBS: usize = 4;
/// Quantos itens de cada grid a Coleção lê no máximo (ordenar e filtrar
/// pedem a lista inteira).
const GRID_CAP: usize = 1000;

/// Rótulo de pílula de seção: 14/22 w500.
const PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O título da seção: 27/32 w700.
const SECTION_TITLE: typography::TextStyle = typography::TextStyle {
    size: 27.0,
    line_height: 32.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A seção ativa da Coleção.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CollectionSection {
    Mixes,
    Playlists,
    Albums,
    Tracks,
    Videos,
    Artists,
}

impl CollectionSection {
    const ALL: [Self; 6] = [
        Self::Mixes,
        Self::Playlists,
        Self::Albums,
        Self::Tracks,
        Self::Videos,
        Self::Artists,
    ];

    /// O id do pill (e da seção) no teste.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Mixes => "mixes",
            Self::Playlists => "playlists",
            Self::Albums => "albums",
            Self::Tracks => "tracks",
            Self::Videos => "videos",
            Self::Artists => "artists",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mixes => messages::MIXES_AND_RADIO.text(),
            Self::Playlists => messages::PLAYLISTS_TITLE.text(),
            Self::Albums => messages::ALBUMS_TITLE.text(),
            Self::Tracks => messages::TRACKS_TITLE.text(),
            Self::Videos => messages::VIDEOS_TITLE.text(),
            Self::Artists => messages::PROFILES.text(),
        }
    }

    /// A página de grid da seção; as faixas são uma tabela.
    fn shelf(self) -> Option<Shelf> {
        match self {
            Self::Mixes => Some(Shelf::Mixes),
            Self::Playlists => Some(Shelf::Playlists),
            Self::Albums => Some(Shelf::Albums),
            Self::Videos => Some(Shelf::Videos),
            Self::Artists => Some(Shelf::Artists),
            Self::Tracks => None,
        }
    }
}

/// O vazio de cada grid: o ícone, o título e a explicação.
fn empty_words(shelf: Shelf) -> (&'static str, &'static str, &'static str) {
    match shelf {
        Shelf::Albums => (
            "disc-3",
            messages::NO_SAVED_ALBUMS.text(),
            messages::SAVED_ALBUMS_HERE.text(),
        ),
        Shelf::Artists => (
            "mic",
            messages::NO_FOLLOWED_ARTISTS.text(),
            messages::FOLLOWED_ARTISTS_HERE.text(),
        ),
        Shelf::Playlists => (
            "list-music",
            messages::PLAYLISTS_TITLE.text(),
            messages::CREATE_A_PLAYLIST.text(),
        ),
        Shelf::Mixes => (
            "radio",
            messages::NO_MIXES.text(),
            messages::MIXES_HERE.text(),
        ),
        Shelf::Videos => (
            "videos",
            messages::NO_SAVED_VIDEOS.text(),
            messages::SAVED_VIDEOS_HERE.text(),
        ),
    }
}

/// O campo de filtro de um grid.
struct Filter {
    input: Entity<InputState>,
    /// O texto de ajuda que o campo guarda.
    hint: &'static str,
    _changed: Subscription,
}

fn filter_placeholder(shelf: Shelf) -> Option<&'static str> {
    match shelf {
        Shelf::Albums => Some(messages::FILTER_ALBUMS.text()),
        Shelf::Artists => Some(messages::FILTER_PROFILES.text()),
        Shelf::Playlists => Some(messages::FILTER_PLAYLISTS.text()),
        Shelf::Videos => Some(messages::FILTER_VIDEOS.text()),
        Shelf::Mixes => None,
    }
}

struct Shared(WeakEntity<CollectionView>);

impl Global for Shared {}

/// Publica a Coleção da shell para [`show_section`].
pub(crate) fn install(view: &Entity<CollectionView>, cx: &mut App) {
    cx.set_global(Shared(view.downgrade()));
}

/// Mostra a seção na Coleção (quem chama abre a rota).
pub(crate) fn show_section(section: CollectionSection, cx: &mut App) {
    let Some(view) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) else {
        return;
    };
    let _ = view.update(cx, |view, cx| view.select_section(section, cx));
}

/// A Coleção, despachada em `Route::Collection`.
pub struct CollectionView {
    session: Entity<Session>,
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    section: CollectionSection,
    /// A tabela das curtidas (a página de `Route::LikedSongs` no
    /// armazenamento, sem seguir a navegação).
    tracks: Entity<TrackTable>,
    /// Os grids (uma busca por conta).
    grids: Option<CollectionGrids>,
    /// O campo de filtro de cada grid.
    filters: BTreeMap<Shelf, Filter>,
    /// As seções com o chip "Offline" ligado: só os baixados na tela. Por
    /// seção, sem persistir (downloads são da conta: trocar de conta limpa).
    offline_only: BTreeSet<CollectionSection>,
    /// As faixas de cada álbum da grade (o chip "Offline" precisa delas
    /// para achar os álbuns inteiros no disco); sem a lista, só o
    /// espelhado vale.
    album_tracks: BTreeMap<u64, Vec<u64>>,
    /// Há uma leitura de faixas de álbum no ar.
    album_tracks_loading: bool,
    /// A última leitura falhou em algum álbum: sem re-pedir a cada render
    /// (a chave ausente não é dado), a próxima abertura do chip tenta de
    /// novo.
    album_tracks_failed: bool,
    /// A geração dos grids em voo.
    era: u64,
    /// Os grids já foram pedidos para a conta corrente?
    started: bool,
    /// A sessão estava sem rede na última vez que foi vista.
    offline: bool,
    /// A conta dona dos grids carregados: trocou de conta (ou saiu), os
    /// grids caem e a conta nova recomeça do zero — o dado de uma conta
    /// nunca sobra na tela da outra.
    account_id: Option<String>,
    _tasks: Vec<Task<()>>,
    _router: Subscription,
    _pages: Subscription,
    _tracks: Subscription,
    /// Observa a sessão: o login chegando com a Coleção aberta carrega
    /// os grids da conta nova (nada fica preso no esqueleto).
    _session: Subscription,
    _settings: Subscription,
    _player: Subscription,
    /// O que se baixa ou se solta refaz o chip "Offline" (contagem e lista).
    _downloads: Option<Subscription>,
    /// Re-renderiza quando as playlists da conta mudam.
    _playlists: Option<Subscription>,
}

/// Uma leitura que falhou: o aviso e se foi a rede.
struct Failure {
    notice: String,
    offline: bool,
}

/// Os grids da Coleção.
struct CollectionGrids {
    albums: Vec<model::Album>,
    artists: Vec<model::Artist>,
    videos: Vec<model::Video>,
    playlists: Vec<model::Playlist>,
    /// As playlists de outros que a conta segue.
    followed: Vec<model::Playlist>,
    mixes: Vec<model::Mix>,
    failed: BTreeMap<Shelf, Failure>,
}

/// Todas as páginas de uma lista, até o teto.
async fn read_all<T, F, Fut>(mut page: F) -> Result<Vec<T>, ApiError>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<model::Page<T>, ApiError>>,
{
    let mut all = Vec::new();
    let mut offset = 0u32;
    loop {
        let read = page(offset).await?;
        offset = offset.saturating_add(read.limit.max(1));
        let more = offset < read.total;
        all.extend(read.items);
        if !more || all.len() >= GRID_CAP {
            return Ok(all);
        }
    }
}

/// Das playlists da coleção, as que não são próprias. Conta sem o endpoint
/// combinado fica só com as próprias.
fn followed_of(
    combined: Result<Vec<model::Playlist>, ApiError>,
    own: &[model::Playlist],
    failed: &mut BTreeMap<Shelf, Failure>,
) -> Vec<model::Playlist> {
    let combined = match combined {
        Err(ApiError::Status {
            status: 400 | 404, ..
        }) => return Vec::new(),
        read => kept(Shelf::Playlists, read, failed),
    };
    combined
        .into_iter()
        .filter(|playlist| own.iter().all(|mine| mine.id != playlist.id))
        .collect()
}

/// A lista lida, ou vazia com a falha anotada.
fn kept<T>(
    shelf: Shelf,
    read: Result<Vec<T>, ApiError>,
    failed: &mut BTreeMap<Shelf, Failure>,
) -> Vec<T> {
    read.unwrap_or_else(|error| {
        failed.insert(
            shelf,
            Failure {
                offline: matches!(error, ApiError::Network(_) | ApiError::Offline),
                notice: api_error_text(&error),
            },
        );
        Vec::new()
    })
}

impl CollectionView {
    #[allow(clippy::too_many_arguments)] // a montagem da Coleção: sessão, lojas, tabela única e dirs
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        tracks: Entity<TrackTable>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _router = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _tracks = cx.observe(&tracks, |_, _, cx| cx.notify());
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let _settings = cx.observe(&settings, |_, _, cx| cx.notify());
        // Os cards mostram o que toca; o relógio da posição não importa.
        let mut bar = (String::new(), false);
        let _player = cx.observe(&player, move |_, player, cx| {
            let player = player.read(cx);
            let now = (player.context_uri().to_string(), player.is_playing());
            if now != bar {
                bar = now;
                cx.notify();
            }
        });
        // O que se baixa ou se solta refaz o chip "Offline" (a contagem e
        // a lista da seção filtrada).
        let _downloads = crate::downloads::shared(cx).map(|downloads| {
            let mut seen = downloads.read(cx).revision();
            cx.observe(&downloads, move |_, downloads, cx| {
                let revision = downloads.read(cx).revision();
                if revision != seen {
                    seen = revision;
                    cx.notify();
                }
            })
        });
        let mut this = Self {
            session,
            router,
            pages,
            player,
            settings,
            dirs,
            section: CollectionSection::Tracks,
            tracks,
            grids: None,
            filters: BTreeMap::new(),
            offline_only: BTreeSet::new(),
            album_tracks: BTreeMap::new(),
            album_tracks_loading: false,
            album_tracks_failed: false,
            era: 0,
            started: false,
            offline: false,
            account_id: None,
            _tasks: Vec::new(),
            _router,
            _pages,
            _tracks,
            _session,
            _settings,
            _player,
            _downloads,
            _playlists: playlists::observe(cx),
        };
        this.route_changed(cx);
        this.session_changed(cx);
        this
    }

    /// A rota mudou (ou a sessão chegou): na Coleção, garante a página
    /// das curtidas carregada (é a lista da seção Tracks) e pede os
    /// grids da conta corrente, atrás de geração.
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        if *self.router.read(cx).current() != Route::Collection {
            // Fora da Coleção, a tabela partilhada volta a mostrar tudo: o
            // chip só existe na seção de músicas (não vaza para Curtidas).
            self.offline_only.remove(&CollectionSection::Tracks);
            self.tracks
                .update(cx, |tracks, cx| tracks.set_offline_only(false, cx));
            cx.notify();
            return;
        }
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
        self.start_grids(cx);
        self.retry_failed_grids(cx);
        cx.notify();
    }

    /// A sessão mudou: os grids são da conta corrente — trocou de conta
    /// (entrou outra, ou saiu), eles caem e a conta nova re-pede; a
    /// MESMA conta seguida não re-pede (a observação dispara para mais
    /// que trocas de estado).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        };
        let offline = self.session.read(cx).is_offline();
        let reconnected = std::mem::replace(&mut self.offline, offline) && !offline;
        if self.account_id.as_deref() == account.as_deref() {
            if reconnected {
                self.retry_failed_grids(cx);
            }
            cx.notify();
            return;
        }
        self.account_id = account;
        // O que é de uma conta não sobra para a outra: os grids caem, a
        // geração mata as respostas em voo e a conta nova re-pede.
        self.era = self.era.wrapping_add(1);
        self.started = false;
        self.grids = None;
        self.filters.clear();
        // Os baixados são da conta: o chip volta desligado em cada seção
        // (e a tabela partilhada das músicas junto).
        self.offline_only.clear();
        self.album_tracks.clear();
        self.album_tracks_loading = false;
        self.album_tracks_failed = false;
        self.tracks
            .update(cx, |tracks, cx| tracks.set_offline_only(false, cx));
        // Com a Coleção aberta (ou vindo a abrir), a conta nova carrega
        // agora que há API — nada fica preso no esqueleto.
        if *self.router.read(cx).current() == Route::Collection {
            self.pages
                .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
            self.start_grids(cx);
        }
        cx.notify();
    }

    /// Pede os grids UMA vez por conta — só marca "pedido" DEPOIS de ter
    /// API na mão: sem sessão, a página aberta não trava o pedido (o
    /// login que chega re-pede).
    fn start_grids(&mut self, cx: &mut Context<Self>) {
        if self.started || self.session.read(cx).api().is_none() {
            return;
        }
        self.started = true;
        self.fetch_grids(cx);
    }

    /// Uma leitura que falhou (sem rede, por exemplo) é pedida de novo
    /// quando a rede volta ou a Coleção é reaberta.
    fn retry_failed_grids(&mut self, cx: &mut Context<Self>) {
        let failed = self
            .grids
            .as_ref()
            .is_some_and(|grids| !grids.failed.is_empty());
        if failed && !self.session.read(cx).is_offline() {
            self.fetch_grids(cx);
        }
    }

    /// Pede os grids no runtime e aplica pela geração.
    fn fetch_grids(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        let load = crate::runtime::spawn(async move {
            tokio::join!(
                read_all(|offset| api.favorite_albums(offset, GRID_PAGE)),
                read_all(|offset| api.favorite_artists(offset, GRID_PAGE)),
                read_all(|offset| api.favorite_videos(offset, GRID_PAGE)),
                read_all(|offset| api.user_playlists(offset, GRID_PAGE)),
                read_all(|offset| api.favorite_mixes(offset, GRID_PAGE)),
                read_all(|offset| api.collection_playlists(offset, GRID_PAGE)),
            )
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok((albums, artists, videos, playlists, mixes, combined)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                let mut failed = BTreeMap::new();
                let playlists = kept(Shelf::Playlists, playlists, &mut failed);
                let grids = CollectionGrids {
                    followed: followed_of(combined, &playlists, &mut failed),
                    albums: kept(Shelf::Albums, albums, &mut failed),
                    artists: kept(Shelf::Artists, artists, &mut failed),
                    videos: kept(Shelf::Videos, videos, &mut failed),
                    playlists,
                    mixes: kept(Shelf::Mixes, mixes, &mut failed),
                    failed,
                };
                if let Some(favorites) = favorites::shared(cx) {
                    favorites.update(cx, |favorites, cx| {
                        favorites.note_own_playlists(&grids.playlists, cx)
                    });
                }
                this.grids = Some(grids);
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// A tabela de músicas (a mesma entidade das curtidas).
    #[cfg(test)]
    pub fn tracks_table(&self) -> &Entity<TrackTable> {
        &self.tracks
    }

    /// O pill da seção clicado (ou a sidebar pedindo uma).
    fn select_section(&mut self, section: CollectionSection, cx: &mut Context<Self>) {
        self.section = section;
        cx.notify();
    }

    /// O chip "Offline" da seção: ligado, só os baixados; desligado, tudo.
    /// Na seção de músicas, a tabela partilhada recebe o estado junto.
    /// Reabrir o chip tenta de novo a leitura que falhou.
    fn toggle_offline(&mut self, section: CollectionSection, cx: &mut Context<Self>) {
        let on = !self.offline_only.contains(&section);
        if on {
            self.offline_only.insert(section);
        } else {
            self.offline_only.remove(&section);
        }
        self.album_tracks_failed = false;
        if section == CollectionSection::Tracks {
            self.tracks
                .update(cx, |tracks, cx| tracks.set_offline_only(on, cx));
        }
        cx.notify();
    }

    /// Pede uma vez as faixas dos álbuns da grade ainda sem lista: o chip
    /// "Offline" precisa delas para achar os álbuns com todas as faixas
    /// baixadas (sem a lista, só o espelhado vale). Em paralelo limitado
    /// (para não tomar 429 em série) e parando no primeiro 429; a falha
    /// de um álbum não grava nada (a chave ausente pede de novo, na
    /// próxima abertura do chip — sem martelar a cada render). Sem
    /// `api()` (offline), nem tenta.
    fn kick_album_tracks(&mut self, cx: &mut Context<Self>) {
        let Some(grids) = &self.grids else {
            return;
        };
        if self.album_tracks_loading || self.album_tracks_failed {
            return;
        }
        let missing: Vec<u64> = grids
            .albums
            .iter()
            .map(|album| album.id.0)
            .filter(|id| !self.album_tracks.contains_key(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let account = self.account_id.clone();
        let total = missing.len();
        self.album_tracks_loading = true;
        // A rede roda no runtime (como os grids): o `spawn` da tela não é
        // Tokio e o `reqwest` travaria nele.
        let load = crate::runtime::spawn(async move {
            let throttle = Arc::new(tokio::sync::Semaphore::new(ALBUM_TRACK_JOBS));
            let limited = Arc::new(AtomicBool::new(false));
            let mut jobs = Vec::with_capacity(missing.len());
            for id in missing {
                let api = api.clone();
                let throttle = throttle.clone();
                let limited = limited.clone();
                jobs.push(tokio::spawn(async move {
                    if limited.load(Ordering::Relaxed) {
                        return (id, None);
                    }
                    let Ok(_permit) = throttle.acquire_owned().await else {
                        return (id, None);
                    };
                    if limited.load(Ordering::Relaxed) {
                        return (id, None);
                    }
                    match read_all(|offset| api.album_tracks(model::AlbumId(id), offset, GRID_PAGE))
                        .await
                    {
                        Ok(tracks) => (
                            id,
                            Some(tracks.into_iter().map(|track| track.id.0).collect()),
                        ),
                        Err(ApiError::RateLimited(_)) => {
                            limited.store(true, Ordering::Relaxed);
                            (id, None)
                        }
                        Err(_) => (id, None),
                    }
                }));
            }
            let mut fetched = Vec::new();
            for job in jobs {
                if let Ok((id, Some(tracks))) = job.await {
                    fetched.push((id, tracks));
                }
            }
            fetched
        });
        let task = cx.spawn(async move |this, cx| {
            let fetched: Vec<(u64, Vec<u64>)> = load.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                // Em toda saída o pedido sai do ar — inclusive no erro e
                // na troca de conta (a chave ausente pede de novo na
                // próxima abertura do chip, sem martelar a cada render).
                this.album_tracks_loading = false;
                this.album_tracks_failed = fetched.len() < total;
                if this.account_id != account {
                    return;
                }
                for (id, tracks) in fetched {
                    this.album_tracks.insert(id, tracks);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// O "tentar de novo" do aviso de falha das curtidas.
    /// O "tentar de novo" do aviso de falha: re-emite a página das
    /// curtidas.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
    }

    /// O "tentar de novo" de um grid: os grids são pedidos outra vez.
    fn retry_grids(&mut self, cx: &mut Context<Self>) {
        self.grids = None;
        self.fetch_grids(cx);
        cx.notify();
    }

    /// A Coleção pronta: o trocador e a seção ativa.
    fn page(&mut self, tidal: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active = self.section;
        let mut pills = h_flex()
            .id("collection-sections")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]));
        for section in CollectionSection::ALL {
            pills = pills.child(section_pill(section, active == section, tidal, cx));
        }
        let shelf = active.shelf();
        let title = h_flex()
            .w_full()
            .h(px(32.0))
            .mt(px(14.0))
            .items_center()
            .gap(px(16.0))
            .child(
                with_text_style(
                    div()
                        .id("collection-title")
                        .aria_label(active.label())
                        .test_support()
                        .child(active.label()),
                    SECTION_TITLE,
                )
                .text_color(tidal.text_10),
            )
            .children(shelf.map(|shelf| self.options_button(shelf, tidal, cx)));
        let body = match shelf {
            None => v_flex()
                .w_full()
                .mt(px(space::SCALE[4]))
                .child(self.tracks_section(tidal, cx))
                .into_any_element(),
            Some(shelf) => self.grid_section(shelf, tidal, window, cx),
        };
        v_flex()
            .id("collection-page-body")
            .w_full()
            .child(pills)
            .child(title)
            .child(body)
            .into_any_element()
    }

    /// O "…" ao lado do título: a ordem da página (e, nas playlists, criar).
    fn options_button(&self, shelf: Shelf, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.page_sort(shelf, cx);
        let view = cx.entity();
        Button::new("collection-options")
            .rounded(px(radius::PILL))
            .ghost()
            .tooltip(messages::MORE.text())
            .icon(
                Icon::new(IconName::Ellipsis)
                    .with_size(px(24.0))
                    .text_color(tidal.text_10.opacity(0.6)),
            )
            .h(px(24.0))
            .w(px(24.0))
            .p_0()
            .dropdown_menu(move |menu, window, cx| {
                let view = view.clone();
                if shelf != Shelf::Playlists {
                    return sort_choices(menu, view, shelf, current);
                }
                menu.min_w(px(240.0))
                    .item(
                        PopupMenuItem::new(messages::CREATE_PLAYLIST.text()).on_click(
                            |_, window, cx| {
                                let request = Request::Create {
                                    name: String::new(),
                                    tracks: Vec::new(),
                                };
                                dialogs::show(request, window, cx);
                            },
                        ),
                    )
                    .item(PopupMenuItem::new(messages::CREATE_FOLDER.text()).on_click(
                        |_, window, cx| {
                            dialogs::show(Request::NewFolder { playlist: None }, window, cx);
                        },
                    ))
                    .submenu(messages::SORTING.text(), window, cx, move |menu, _, _| {
                        sort_choices(menu, view.clone(), shelf, current)
                    })
            })
            .into_any_element()
    }

    fn page_sort(&self, shelf: Shelf, cx: &App) -> PageSort {
        self.settings
            .read(cx)
            .library_of(self.account_id.as_deref())
            .page_sort(shelf)
    }

    fn set_page_sort(&mut self, shelf: Shelf, sort: PageSort, cx: &mut Context<Self>) {
        let Some(account) = self.account_id.clone() else {
            return;
        };
        let dirs = self.dirs.clone();
        self.settings.update(cx, |settings, cx| {
            let saved = settings.edit_library(&account, dirs.as_ref(), |prefs| {
                prefs.page_sort.insert(shelf, sort);
            });
            if let Err(error) = saved {
                log::warn!("não foi possível gravar a ordem da página: {error}");
            }
            cx.notify();
        });
    }

    /// O campo de filtro do grid, criado na primeira vez que aparece.
    fn filter_input(
        &mut self,
        shelf: Shelf,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let filter = self.filters.entry(shelf).or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            let changed = cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Filter {
                input,
                hint: placeholder,
                _changed: changed,
            }
        });
        let input = filter.input.clone();
        if filter.hint != placeholder {
            // O idioma trocou: o campo guarda o texto de ajuda.
            filter.hint = placeholder;
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
        input
    }

    /// A seção de faixas: o estado é o da página das curtidas no
    /// armazenamento (esqueleto, aviso com retry ou a tabela).
    fn tracks_section(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        match self.pages.read(cx).page(&Route::LikedSongs).cloned() {
            None | Some(Loadable::Loading) => skeleton_rows(tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if offline {
                    offline_blank("collection-offline", tidal)
                } else {
                    failed_blank(
                        "collection-failed",
                        Button::new("collection-retry")
                            .rounded(px(radius::PILL))
                            .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        notice,
                        tidal,
                    )
                }
            }
            Some(Loadable::Ready {
                data: PageData::LikedSongs(liked),
                ..
            }) => {
                let count = liked.tracks.total();
                let section = CollectionSection::Tracks;
                let only = self.offline_only.contains(&section);
                let downloaded = self.tracks.read(cx).downloaded_count(cx);
                let mut body = v_flex()
                    .id("collection-tracks-section")
                    .test_support()
                    .w_full()
                    .child(
                        with_text_style(div().child(format_songs(count)), typography::PARAGRAPH_20)
                            .text_color(tidal.text_30),
                    );
                if count > 0 {
                    body = body.child(offline_chip(section, only, downloaded, tidal, cx));
                }
                // O vazio offline decide sem o filtro de texto: com filtro
                // ativo que não casa nada, a tabela mostra o "sem
                // resultados" dela (o campo segue na tela).
                let downloaded_all = self.tracks.read(cx).downloaded_count_unfiltered(cx);
                if only && downloaded_all == 0 {
                    body.child(offline_empty("collection-tracks", downloaded_all, tidal))
                        .into_any_element()
                } else {
                    body.child(self.tracks.clone()).into_any_element()
                }
            }
            // A rota das curtidas só traz `PageData::LikedSongs`.
            Some(Loadable::Ready { .. }) => skeleton_rows(tidal),
        }
    }

    /// Um grid: o filtro e, conforme o estado, o esqueleto, o aviso, o
    /// vazio ou os cards na ordem da página.
    fn grid_section(
        &mut self,
        shelf: Shelf,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("collection-{}", self.section.slug());
        let mut column = v_flex().w_full().mt(px(32.0));
        let mut needle = String::new();
        if let Some(placeholder) = filter_placeholder(shelf) {
            let input = self.filter_input(shelf, placeholder, window, cx);
            needle = input.read(cx).value().trim().to_lowercase();
            column = column.child(
                div()
                    .id("collection-filter")
                    .test_support()
                    .w_full()
                    .mb(px(36.0))
                    .child(
                        Input::new(&input)
                            .id("collection-filter-input")
                            .prefix(
                                Icon::new(IconName::Search)
                                    .with_size(px(16.0))
                                    .text_color(tidal.text_30),
                            )
                            .cleanable(true),
                    ),
            );
        }
        let sort = self.page_sort(shelf, cx);
        // A lista viva da conta (criar e apagar aparecem na hora); antes
        // dela, a leitura da própria tela.
        let live: Option<Vec<model::Playlist>> = (shelf == Shelf::Playlists)
            .then(|| playlists::shared(cx))
            .flatten()
            .and_then(|playlists| match playlists.read(cx).list() {
                Loadable::Ready { data, .. } => Some(data.clone()),
                _ => None,
            });
        // O chip "Offline" nos álbuns precisa das faixas deles (para achar
        // os inteiros no disco): pede uma vez as que faltam, antes de ler
        // a grade.
        let only = self.offline_only.contains(&self.section);
        if only && shelf == Shelf::Albums {
            self.kick_album_tracks(cx);
        }
        let Some(grids) = &self.grids else {
            return column.child(skeleton_grid(&id, tidal)).into_any_element();
        };
        let own = live.as_deref().unwrap_or(&grids.playlists);
        let followed: Vec<&model::Playlist> = grids
            .followed
            .iter()
            .filter(|playlist| own.iter().all(|mine| mine.id != playlist.id))
            .collect();
        // O chip "Offline" filtra pelos baixados: faixas com cópia no disco,
        // álbuns com todas as faixas baixadas e coleções espelhadas (o que
        // o `keeps` da fila de downloads diz). Vídeos e perfis não têm
        // cópia: o chip ligado os esvazia.
        let downloads = crate::downloads::shared(cx);
        let (total, downloaded, cards) = match shelf {
            Shelf::Albums => {
                let scoped = library::offline_view(&grids.albums, |album| {
                    downloads.as_ref().is_some_and(|downloads| {
                        let downloads = downloads.read(cx);
                        downloads.offline_ready(&CollectionRef::new(
                            CollectionKind::Album,
                            album.id.to_string(),
                        )) || self.album_tracks.get(&album.id.0).is_some_and(|tracks| {
                            !tracks.is_empty() && tracks.iter().all(|id| downloads.has_copy(*id))
                        })
                    })
                });
                let downloaded = scoped.len();
                let cards: Vec<CollectionCard> = if only {
                    let owned: Vec<model::Album> = scoped.into_iter().cloned().collect();
                    library::album_view(&owned, &needle, sort)
                        .into_iter()
                        .map(album_card)
                        .collect()
                } else {
                    library::album_view(&grids.albums, &needle, sort)
                        .into_iter()
                        .map(album_card)
                        .collect()
                };
                (grids.albums.len(), downloaded, cards)
            }
            Shelf::Artists => (
                grids.artists.len(),
                0,
                if only {
                    Vec::new()
                } else {
                    library::artist_view(&grids.artists, &needle, sort)
                        .into_iter()
                        .map(artist_card)
                        .collect()
                },
            ),
            Shelf::Videos => (
                grids.videos.len(),
                0,
                if only {
                    Vec::new()
                } else {
                    library::video_view(&grids.videos, &needle, sort)
                        .into_iter()
                        .map(video_card)
                        .collect()
                },
            ),
            Shelf::Playlists => {
                let me = match self.session.read(cx).state() {
                    AuthState::SignedIn { user, .. } => user.name.clone(),
                    _ => String::new(),
                };
                let all: Vec<model::Playlist> = own
                    .iter()
                    .chain(followed.iter().copied())
                    .cloned()
                    .collect();
                let scoped = library::offline_view(&all, |playlist| {
                    downloads.as_ref().is_some_and(|downloads| {
                        downloads.read(cx).offline_ready(&CollectionRef::new(
                            CollectionKind::Playlist,
                            playlist.id.0.clone(),
                        ))
                    })
                });
                let downloaded = scoped.len();
                let card_of = |playlist: &model::Playlist| {
                    let mine = own.iter().any(|mine| mine.id == playlist.id);
                    playlist_card(playlist, if mine { &me } else { "" })
                };
                let cards: Vec<CollectionCard> = if only {
                    let owned: Vec<model::Playlist> = scoped.into_iter().cloned().collect();
                    library::playlist_view(&owned, &needle, sort)
                        .into_iter()
                        .map(&card_of)
                        .collect()
                } else {
                    library::playlist_view(&all, &needle, sort)
                        .into_iter()
                        .map(&card_of)
                        .collect()
                };
                (all.len(), downloaded, cards)
            }
            Shelf::Mixes => {
                let scoped = library::offline_view(&grids.mixes, |mix| {
                    downloads.as_ref().is_some_and(|downloads| {
                        downloads.read(cx).offline_ready(&CollectionRef::new(
                            CollectionKind::Mix,
                            mix.id.0.clone(),
                        ))
                    })
                });
                let downloaded = scoped.len();
                let cards: Vec<CollectionCard> = if only {
                    let owned: Vec<model::Mix> = scoped.into_iter().cloned().collect();
                    library::mix_view(&owned, sort)
                        .into_iter()
                        .map(mix_card)
                        .collect()
                } else {
                    library::mix_view(&grids.mixes, sort)
                        .into_iter()
                        .map(mix_card)
                        .collect()
                };
                (grids.mixes.len(), downloaded, cards)
            }
        };
        if total > 0 {
            column = column.child(offline_chip(self.section, only, downloaded, tidal, cx));
        }
        // Com a lista viva na mão, a falha só importa se nada há a mostrar.
        let failure = grids
            .failed
            .get(&shelf)
            .filter(|_| live.is_none() || total == 0);
        let body = if let Some(failure) = failure {
            if failure.offline {
                offline_blank(format!("{id}-offline"), tidal)
            } else {
                failed_blank(
                    format!("{id}-failed"),
                    Button::new(format!("{id}-retry"))
                        .rounded(px(radius::PILL))
                        .on_click(cx.listener(|this, _, _, cx| this.retry_grids(cx))),
                    failure.notice.clone(),
                    tidal,
                )
            }
        } else if total == 0 {
            empty_blank(&id, shelf, tidal)
        } else if only && cards.is_empty() {
            offline_empty(&id, downloaded, tidal)
        } else if cards.is_empty() && shelf == Shelf::Playlists {
            with_text_style(
                div()
                    .id(format!("{id}-empty-title"))
                    .aria_label(messages::NO_MATCHING_PLAYLISTS.text())
                    .test_support()
                    .child(messages::NO_MATCHING_PLAYLISTS.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30)
            .into_any_element()
        } else {
            // Os perfis usam o card redondo menor e os vídeos o thumb
            // 16:9 mais largo: as colunas saem deles.
            let card_width = if shelf == Shelf::Artists {
                cards::PROFILE_CARD_MIN
            } else if shelf == Shelf::Videos {
                cards::VIDEO_CARD_MIN
            } else {
                cards::COLLECTION_CARD_WIDTH
            };
            cards::collection_grid(&id, cards, card_width, &self.router, &self.player, tidal)
        };
        column.child(body).into_any_element()
    }
}

/// As escolhas de ordem de uma página, com a atual marcada.
fn sort_choices(
    menu: PopupMenu,
    view: Entity<CollectionView>,
    shelf: Shelf,
    current: PageSort,
) -> PopupMenu {
    PageSort::choices(shelf)
        .iter()
        .fold(menu.min_w(px(200.0)), |menu, &sort| {
            let view = view.clone();
            menu.item(
                PopupMenuItem::new(sort.label(shelf))
                    .checked(sort == current)
                    .on_click(move |_, _, cx| {
                        view.update(cx, |view, cx| view.set_page_sort(shelf, sort, cx));
                    }),
            )
        })
}

pub(super) fn album_card(album: &model::Album) -> CollectionCard {
    CollectionCard {
        cover: album.cover.as_ref().map(cards::cover_url),
        round: false,
        wide: false,
        title: album.title.clone(),
        subtitle: cards::artists_names(&album.artists),
        subtitle_lines: 1,
        meta: album
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .unwrap_or_default()
            .to_string(),
        explicit: album.explicit,
        text_height: 102.0,
        route: Route::Album(album.id),
        play: PlayContext::Album(album.id),
        subject: Some(Subject::album(album)),
        extra: None,
    }
}

pub(super) fn artist_card(artist: &model::Artist) -> CollectionCard {
    CollectionCard {
        cover: artist.picture.as_ref().map(cards::cover_url),
        round: true,
        wide: false,
        title: artist.name.clone(),
        subtitle: String::new(),
        subtitle_lines: 1,
        meta: String::new(),
        explicit: false,
        text_height: 74.0,
        route: Route::Artist(artist.id),
        play: PlayContext::Artist(artist.id),
        subject: Some(Subject::artist(artist)),
        extra: None,
    }
}

pub(super) fn playlist_card(playlist: &model::Playlist, me: &str) -> CollectionCard {
    let tracks = playlist.number_of_tracks;
    CollectionCard {
        cover: playlist
            .square_image
            .as_ref()
            .or(playlist.image.as_ref())
            .map(cards::cover_url),
        round: false,
        wide: false,
        title: playlist.title.clone(),
        subtitle: playlist
            .creator_name
            .clone()
            .unwrap_or_else(|| me.to_string()),
        subtitle_lines: 1,
        meta: messages::TRACKS.fill(u64::from(tracks), &[]),
        explicit: false,
        text_height: 102.0,
        route: Route::Playlist(playlist.id.clone()),
        play: PlayContext::Playlist(playlist.id.clone()),
        subject: Some(Subject::playlist(playlist)),
        extra: None,
    }
}

/// O card de um vídeo: o clique toca e abre a rota do vídeo, e o play
/// do card toca e abre (como o Play do menu do card de fileira).
pub(super) fn video_card(video: &model::Video) -> CollectionCard {
    CollectionCard {
        cover: video.cover.as_ref().map(cards::cover_url),
        round: false,
        wide: true,
        title: video.title.clone(),
        subtitle: cards::artists_names(&video.artists),
        subtitle_lines: 1,
        meta: video
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .unwrap_or_default()
            .to_string(),
        explicit: false,
        text_height: 102.0,
        route: Route::Video(video.id),
        // Sem contexto de faixas: o play do card usa o vídeo do `extra`.
        play: PlayContext::List,
        subject: None,
        extra: Some(cards::CardExtra::Video(video.clone())),
    }
}

fn mix_card(mix: &model::Mix) -> CollectionCard {
    CollectionCard {
        cover: mix.image_url.clone(),
        round: false,
        wide: false,
        title: mix.title.clone(),
        subtitle: mix.subtitle.clone().unwrap_or_default(),
        subtitle_lines: 2,
        meta: String::new(),
        explicit: false,
        text_height: 111.0,
        route: Route::Mix(mix.id.clone()),
        play: PlayContext::Mix(mix.id.clone()),
        subject: Some(Subject::mix(mix)),
        extra: None,
    }
}

impl Render for CollectionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        v_flex()
            .id("collection-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(14.0))
            .child(self.page(&tidal, window, cx))
    }
}

/// A página "Liked Songs", despachada em `Route::LikedSongs`: a tabela
/// janelada das faixas favoritadas com o título da página — a mesma
/// entidade da seção Músicas da Coleção (a página de `Route::LikedSongs`
/// no armazenamento).
pub struct LikedSongsView {
    pages: Entity<Pages>,
    table: Entity<TrackTable>,
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    _pages: Subscription,
    _table: Subscription,
}

impl LikedSongsView {
    pub fn new(pages: Entity<Pages>, table: Entity<TrackTable>, cx: &mut Context<Self>) -> Self {
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        Self {
            pages,
            table,
            header_end: header::HeaderEnd::default(),
            _pages,
            _table,
        }
    }

    /// A tabela de músicas (a mesma entidade da Coleção).
    #[cfg(test)]
    pub fn songs_table(&self) -> &Entity<TrackTable> {
        &self.table
    }

    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// A barra fixa da página: o título e os dois pills (como o cabeçalho
    /// só tem Play e Shuffle).
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        Some(header::Sticky {
            title: messages::LIKED_SONGS.text().into(),
            cover: None,
            byline: String::new(),
            actions: h_flex()
                .items_center()
                .gap(px(space::SCALE[3]))
                .child(header::play_button("liked-sticky-play", &self.table, cx))
                .child(header::shuffle_button(
                    "liked-sticky-shuffle",
                    &self.table,
                    cx,
                ))
                .into_any_element(),
        })
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
    }
}

impl Render for LikedSongsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let state = self.pages.read(cx).page(&Route::LikedSongs).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton_rows(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank("liked-offline", &tidal)
                } else {
                    v_flex()
                        .id("liked-failed")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("liked-retry")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready {
                data: PageData::LikedSongs(liked),
                ..
            }) => v_flex()
                .id("liked-page-body")
                .w_full()
                .gap(px(space::SCALE[4]))
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .gap(px(space::SCALE[4]))
                        .child(
                            with_text_style(
                                div().child(messages::LIKED_SONGS.text()),
                                typography::PAGE_TITLE,
                            )
                            .text_color(tidal.text_10),
                        )
                        .child(
                            with_text_style(
                                div().child(format_songs(liked.tracks.total())),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_30),
                        ),
                )
                // Só os pills (b-paginas §8).
                .child(header::measured(
                    h_flex()
                        .id("liked-actions")
                        .test_support()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .child(header::play_button("liked-play", &self.table, cx))
                        .child(header::shuffle_button("liked-shuffle", &self.table, cx)),
                    &self.header_end,
                ))
                .child(self.table.clone())
                .into_any_element(),
            // A rota só traz as curtidas.
            Some(Loadable::Ready { .. }) => skeleton_rows(&tidal),
        };
        v_flex()
            .id("liked-songs-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// A contagem como o desktop do TIDAL: "1 song", "12 songs".
fn format_songs(count: u32) -> String {
    messages::SONGS.fill(u64::from(count), &[])
}

/// O pill de seção da Coleção.
fn section_pill(
    section: CollectionSection,
    active: bool,
    tidal: &Palette,
    cx: &mut Context<CollectionView>,
) -> AnyElement {
    h_flex()
        .id(format!("collection-section-{}", section.slug()))
        .test_support()
        .h(px(36.0))
        .px(px(space::SCALE[3]))
        .items_center()
        .cursor_pointer()
        .rounded_full()
        .bg(if active {
            tidal.fill_30
        } else {
            tidal.window_bg
        })
        .text_color(if active { tidal.text_10 } else { tidal.text_20 })
        .when(!active, |el| {
            el.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        })
        .on_click(cx.listener(move |this, _, _, cx| this.select_section(section, cx)))
        .child(with_text_style(div().child(section.label()), PILL_LABEL))
        .into_any_element()
}

/// O chip "Offline" da seção, com a contagem de baixados: ligado, a seção
/// mostra só eles; desligado, tudo de volta.
fn offline_chip(
    section: CollectionSection,
    on: bool,
    downloaded: usize,
    tidal: &Palette,
    cx: &mut Context<CollectionView>,
) -> AnyElement {
    let count = messages::OFFLINE_COUNT.fill(downloaded as u64, &[]);
    h_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[2]))
        .child(
            h_flex()
                .id(format!("collection-{}-offline-chip", section.slug()))
                .test_support()
                .h(px(32.0))
                .px(px(space::SCALE[3]))
                .items_center()
                .cursor_pointer()
                .rounded_full()
                .bg(if on { tidal.fill_30 } else { tidal.window_bg })
                .text_color(if on { tidal.text_10 } else { tidal.text_20 })
                .when(!on, |el| {
                    el.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_offline(section, cx)))
                .child(with_text_style(
                    div().child(messages::OFFLINE_FILTER.text()),
                    PILL_LABEL,
                )),
        )
        .child(
            with_text_style(
                div()
                    .id(format!("collection-{}-offline-count", section.slug()))
                    .aria_label(count.clone())
                    .test_support()
                    .child(count),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .into_any_element()
}

/// O vazio do chip "Offline" ligado sem nada baixado: explica com a
/// contagem, sem confundir com a página de sem-rede.
fn offline_empty(id: &str, downloaded: usize, tidal: &Palette) -> AnyElement {
    let body = messages::OFFLINE_COUNT.fill(downloaded as u64, &[]);
    v_flex()
        .id(format!("{id}-offline-empty"))
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon("wifi-off", 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(
                div()
                    .id(format!("{id}-offline-empty-title"))
                    .aria_label(messages::OFFLINE_FILTER.text())
                    .test_support()
                    .child(messages::OFFLINE_FILTER.text()),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div()
                    .id(format!("{id}-offline-empty-body"))
                    .aria_label(body.clone())
                    .test_support()
                    .child(body),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .into_any_element()
}

/// As linhas esqueleto enquanto a lista carrega.
fn skeleton_rows(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("collection-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[2]))
        .children((0..8).map(|_| {
            skeleton::block(tidal)
                .w_full()
                .h(px(48.0))
                .rounded(px(radius::EXTRA_SMALL))
        }))
        .into_any_element()
}

/// O grid esqueleto enquanto os grids carregam.
fn skeleton_grid(id: &str, tidal: &Palette) -> AnyElement {
    h_flex()
        .id(format!("{id}-skeleton"))
        .test_support()
        .w_full()
        .flex_wrap()
        .gap(px(cards::CARD_GAP))
        .children((0..5).map(|_| {
            skeleton::block(tidal)
                .size(px(cards::COLLECTION_CARD_WIDTH))
                .flex_shrink_0()
                .rounded(px(radius::EXTRA_SMALL))
        }))
        .into_any_element()
}

/// O aviso de uma leitura que falhou, com o "Try again".
fn failed_blank(
    id: impl Into<gpui_kit::SharedString>,
    retry: Button,
    notice: String,
    tidal: &Palette,
) -> AnyElement {
    v_flex()
        .id(id.into())
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[3]))
        .py(px(space::SCALE[10]))
        .child(
            with_text_style(div().child(notice), typography::PARAGRAPH_20)
                .text_color(tidal.text_20),
        )
        .child(retry.ghost().label(messages::TRY_AGAIN.text()))
        .into_any_element()
}

/// O vazio próprio de cada grid.
fn empty_blank(id: &str, shelf: Shelf, tidal: &Palette) -> AnyElement {
    let (glyph, title, body) = empty_words(shelf);
    v_flex()
        .id(format!("{id}-empty"))
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon(glyph, 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(
                div()
                    .id(format!("{id}-empty-title"))
                    .aria_label(title)
                    .test_support()
                    .child(title),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div()
                    .id(format!("{id}-empty-body"))
                    .aria_label(body)
                    .test_support()
                    .child(body),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem
/// spinner — o `id` identifica a página.
fn offline_blank(id: impl Into<gpui_kit::SharedString>, tidal: &Palette) -> AnyElement {
    let id: gpui_kit::SharedString = id.into();
    v_flex()
        .id(id.clone())
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon("wifi-off", 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(
                div().child(messages::OFFLINE_TITLE.text()),
                typography::HEADING_20,
            )
            .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div().child(messages::COLLECTION_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online(format!("{id}-go-online")))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `liked_songs_list_loads`: a rota "Liked Songs" renderiza a
    //! tabela janelada das faixas favoritadas, com as linhas da resposta
    //! do servidor local (janela real, rede só contra ele).

    use std::sync::Arc;
    use std::time::Duration;

    use desktop_platform::paths::AppDirs;
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
        point, px, size,
    };
    use tidalgpui_engine::{Fetch, FetchError};
    use tidalgpui_model::AudioQuality;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory};

    use super::*;
    use crate::player::Player;
    use crate::session::tests::{USER_JSON, endpoints, local_server};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// As duas faixas favoritadas da conta (a segunda sem capa — o
    /// placeholder serve).
    const FAVORITES_TRACKS: &str = r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"created":"2026-10-01T12:00:00.000+0000","item":{"id":31,"title":"Liked One","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}],"album":{"id":1,"title":"Album Um","cover":"cccc1111-2222-3333-4444-555566667780"}}},{"created":"2026-10-02T12:00:00.000+0000","item":{"id":32,"title":"Liked Two","duration":210,"artists":[{"id":8847,"name":"Daft Punk"}]}}]}"#;

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
    }

    /// O grant no cofre, válido por uma hora: o restore não refresca.
    fn grant_json() -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
    async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json())
            .expect("grant no cofre de teste");
        let session = cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        });
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        session
    }

    /// Diretórios de teste isolados por teste.
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
    }

    /// A fábrica de saída falsa do teste (nada é tocado aqui).
    struct FakeFactory;

    impl OutputFactory for FakeFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            let (output, _stats) = audio_out::fake::FakeOutput::shared();
            Ok(output)
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    /// Um fetch que não serve nada (nada é tocado nestes testes).
    struct NoFetch;

    impl Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent("sem stream nos testes".into()))
        }
    }

    /// O player sobre a sessão, com saída e fetch falsos.
    fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
        cx.update(|cx| {
            cx.new(|cx| {
                Player::with_parts(
                    Box::new(FakeFactory),
                    Arc::new(NoFetch),
                    session.clone(),
                    AudioQuality::Lossless,
                    cx,
                )
            })
        })
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell`.
    fn open_shell(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
    ) -> (AnyWindowHandle, Entity<Shell>) {
        open_shell_sized(cx, session, player, dirs, size(px(1200.), px(800.)))
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell` no tamanho
    /// dado.
    fn open_shell_sized(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
        window_size: gpui_kit::Size<gpui_kit::Pixels>,
    ) -> (AnyWindowHandle, Entity<Shell>) {
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: window_size,
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx))
                },
            )
        })
        .expect("janela de teste")
    }

    /// Espera o elemento com o id dado aparecer na janela.
    async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        for _ in 0..500 {
            let found = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id.clone()).is_some()
                })
                .unwrap();
            if found {
                return;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("o elemento {id} não apareceu na janela");
    }

    /// `liked_songs_list_loads`: a rota "Liked Songs" carrega a página
    /// das curtidas no armazenamento e a tabela renderiza as linhas da
    /// resposta — com o coração de cada linha (estado local, sem toggle:
    /// favoritar é F6).
    #[gpui_kit::test]
    async fn liked_songs_list_loads(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(200, FAVORITES_TRACKS),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Navega para "Liked Songs": a página carrega e a tabela pinta as
        // duas linhas das curtidas.
        router.update(cx, |router, cx| router.open(Route::LikedSongs, cx));
        until_visible(cx, window, "liked-songs-page").await;
        until_visible(cx, window, "liked-row-0").await;
        until_visible(cx, window, "liked-row-1").await;

        // A página das curtidas está pronta no armazenamento (a lista
        // é janelada: o scroll fundo segue por `request_window`).
        let pages = shell.read_with(cx, |shell, _| shell.pages().clone());
        pages.read_with(cx, |pages, _| {
            assert!(
                matches!(pages.page(&Route::LikedSongs), Some(Loadable::Ready { .. })),
                "a página das curtidas carregou: {:?}",
                pages
                    .page(&Route::LikedSongs)
                    .map(|page| matches!(page, Loadable::Loading))
            );
        });
    }

    /// `liked_songs_table_rows_visible_in_window`: numa janela 1200x800 as
    /// linhas das curtidas aparecem com altura, abaixo do título.
    #[gpui_kit::test]
    async fn liked_songs_table_rows_visible_in_window(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(200, FAVORITES_TRACKS),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::LikedSongs, cx));
        until_visible(cx, window, "liked-row-1").await;

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let page = window.find("liked-songs-page").bounds();
            let first = window.find("liked-row-0");
            let second = window.find("liked-row-1");
            assert!(first.visible(), "a linha 0 está recortada: {first:?}");
            assert!(second.visible(), "a linha 1 está recortada: {second:?}");
            assert_eq!(first.bounds().size.height, px(48.));
            assert!(first.bounds().size.width > px(0.));
            assert!(
                first.bounds().top() >= page.top() + px(40.),
                "a linha 0 vem abaixo do título: {first:?}"
            );
            assert_eq!(second.bounds().top(), first.bounds().bottom());
        })
        .unwrap();
    }

    /// Clica no elemento com o id dado e espera a interface assentar.
    fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Põe o ponteiro sobre o elemento com o id dado (revela o play do card).
    fn hover(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.hover(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// `collection_videos_grid_shows_favorites`: a seção Videos lista os
    /// vídeos favoritados em cards, e o clique no card abre a rota do vídeo.
    #[gpui_kit::test]
    async fn collection_videos_grid_shows_favorites(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        for path in [
            "/v1/users/12345678/favorites/tracks",
            "/v1/users/12345678/favorites/albums",
            "/v1/users/12345678/favorites/artists",
            "/v1/users/12345678/playlists",
        ] {
            server.on(
                "GET",
                path,
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "GET",
            "/v1/users/12345678/favorites/videos",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":2,"items":[
                    {"created":"2026-10-01T12:00:00.000+0000",
                     "item":{"id":113264,"title":"Around the World","duration":244,
                      "imageId":"9a8b7c6d-5e4f-3a2b-1c0d-9e8f7a6b5c4d",
                      "artists":[{"id":8847,"name":"Daft Punk"}],
                      "releaseDate":"2007-05-14"}},
                    {"created":"2026-09-20T18:30:00.000+0000",
                     "item":{"id":208625,"title":"Starboy","duration":281,
                      "artists":[{"id":5534200,"name":"The Weeknd"}]}}
                ]}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;
        click(cx, window, "collection-section-videos");
        until_visible(cx, window, "collection-videos-card-0").await;
        until_visible(cx, window, "collection-videos-card-1").await;

        // Os grids carregam os dois vídeos favoritados.
        shell.read_with(cx, |shell, cx| {
            let grids = shell
                .collection_view()
                .read(cx)
                .grids
                .as_ref()
                .expect("grids da conta");
            assert_eq!(grids.videos.len(), 2, "os vídeos favoritados");
            assert_eq!(grids.videos[0].id, model::VideoId(113_264));
        });

        // O clique no card abre a rota do vídeo.
        click(cx, window, "collection-videos-card-0");
        router.read_with(cx, |router, _| {
            assert_eq!(
                *router.current(),
                Route::Video(model::VideoId(113_264)),
                "o card de vídeo abre a rota do vídeo"
            );
        });

        // De volta à Coleção: o play do card toca o vídeo e abre a rota dele.
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-videos-card-1").await;
        hover(cx, window, "collection-videos-card-1");
        click(cx, window, "collection-videos-card-1-play");
        router.read_with(cx, |router, _| {
            assert_eq!(
                *router.current(),
                Route::Video(model::VideoId(208_625)),
                "o play do card abre a rota do vídeo"
            );
        });
        player.read_with(cx, |player, _| {
            assert_eq!(
                player.current_video(),
                Some(model::VideoId(208_625)),
                "o play do card marca o vídeo corrente"
            );
        });
    }

    /// `video_card_click_plays_route_video` (D1): a shelf de vídeos com um
    /// card — clicar no corpo do card toca o vídeo e abre a rota dele
    /// (não a tela do que já tocava, nem vazia).
    #[gpui_kit::test]
    async fn video_card_click_plays_route_video(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        for path in [
            "/v1/users/12345678/favorites/tracks",
            "/v1/users/12345678/favorites/albums",
            "/v1/users/12345678/favorites/artists",
            "/v1/users/12345678/playlists",
        ] {
            server.on(
                "GET",
                path,
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "GET",
            "/v1/users/12345678/favorites/videos",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[
                    {"created":"2026-10-01T12:00:00.000+0000",
                     "item":{"id":113264,"title":"Around the World","duration":244,
                      "imageId":"9a8b7c6d-5e4f-3a2b-1c0d-9e8f7a6b5c4d",
                      "artists":[{"id":8847,"name":"Daft Punk"}],
                      "releaseDate":"2007-05-14"}}
                ]}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;
        click(cx, window, "collection-section-videos");
        until_visible(cx, window, "collection-videos-card-0").await;

        // O clique no corpo do card toca e abre a rota do vídeo.
        click(cx, window, "collection-videos-card-0");
        router.read_with(cx, |router, _| {
            assert_eq!(
                *router.current(),
                Route::Video(model::VideoId(113_264)),
                "o clique no card abre a rota do vídeo"
            );
        });
        player.read_with(cx, |player, _| {
            assert_eq!(
                player.current_video(),
                Some(model::VideoId(113_264)),
                "o clique no card marca o vídeo corrente"
            );
        });
    }

    /// `collection_videos_grid_is_16_by_9`: a aba Vídeos mostra miniaturas
    /// 16:9 — a capa do 1.º card mede largura × 9/16 (±1 px), não o
    /// quadrado 232×232.
    #[gpui_kit::test]
    async fn collection_videos_grid_is_16_by_9(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        for path in [
            "/v1/users/12345678/favorites/tracks",
            "/v1/users/12345678/favorites/albums",
            "/v1/users/12345678/favorites/artists",
            "/v1/users/12345678/playlists",
        ] {
            server.on(
                "GET",
                path,
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "GET",
            "/v1/users/12345678/favorites/videos",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[
                    {"created":"2026-10-01T12:00:00.000+0000",
                     "item":{"id":113264,"title":"Around the World","duration":244,
                      "imageId":"9a8b7c6d-5e4f-3a2b-1c0d-9e8f7a6b5c4d",
                      "artists":[{"id":8847,"name":"Daft Punk"}],
                      "releaseDate":"2007-05-14"}}
                ]}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;
        click(cx, window, "collection-section-videos");
        until_visible(cx, window, "collection-videos-card-0-cover").await;

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let cover = window.find("collection-videos-card-0-cover").bounds();
            let width = f32::from(cover.size.width);
            let height = f32::from(cover.size.height);
            assert!(
                (height - width * 9.0 / 16.0).abs() <= 1.0,
                "a capa do vídeo é 16:9 ({width}×{height})"
            );
        })
        .unwrap();
    }

    /// `profiles_grid_stretches_cells` (D1): o grid de perfis estica a
    /// célula para encher a largura — as colunas saem da mínima de 212
    /// (`floor((w+16)/(212+16))`) e a borda direita do último card da
    /// linha fica a < 1 px da borda do grid, em 1000 e em 1200 px.
    #[gpui_kit::test]
    async fn profiles_grid_stretches_cells(cx: &mut TestAppContext) {
        let card = artist_card(&model::Artist {
            id: model::ArtistId(8847),
            name: "Daft Punk".to_string(),
            picture: None,
        });
        assert!(card.round, "a capa do perfil é redonda");
        assert_eq!(card.title, "Daft Punk");

        for width in [1000.0, 1200.0] {
            cx.executor().allow_parking();
            let server = local_server();
            server.on(
                "GET",
                "/v1/users/12345678",
                ScriptedResponse::json(200, USER_JSON),
            );
            for path in [
                "/v1/users/12345678/favorites/tracks",
                "/v1/users/12345678/favorites/albums",
                "/v1/users/12345678/favorites/videos",
                "/v1/users/12345678/playlists",
            ] {
                server.on(
                    "GET",
                    path,
                    ScriptedResponse::json(
                        200,
                        r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                    ),
                );
            }
            let artists: String = (0..8)
                .map(|index| {
                    let id = 8847 + index;
                    format!(r#"{{"item":{{"id":{id},"name":"Artista {id}"}}}}"#)
                })
                .collect::<Vec<_>>()
                .join(",");
            server.on(
                "GET",
                "/v1/users/12345678/favorites/artists",
                ScriptedResponse::json(
                    200,
                    &format!(
                        r#"{{"limit":50,"offset":0,"totalNumberOfItems":8,"items":[{artists}]}}"#
                    ),
                ),
            );
            server.on(
                "GET",
                "/v2/favorites/mixes",
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
            let session = signed_in_session(cx, &server).await;
            let player = test_player(cx, &session);
            let (_dir, dirs) = test_dirs();
            let (window, shell) =
                open_shell_sized(cx, session, player, dirs, size(px(width), px(800.)));
            let router = shell.read_with(cx, |shell, _| shell.router().clone());

            router.update(cx, |router, cx| router.open(Route::Collection, cx));
            until_visible(cx, window, "collection-page").await;
            click(cx, window, "collection-section-artists");
            until_visible(cx, window, "collection-artists-card-7").await;

            // A célula enche a largura: as colunas saem da mínima e o
            // último card da linha termina junto com o grid.
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let grid = window.find("collection-artists").bounds();
                let grid_width = f32::from(grid.size.width);
                let expected =
                    ((grid_width + 16.0) / (cards::PROFILE_CARD_MIN + 16.0)).floor() as usize;
                let first = window.find("collection-artists-card-0").bounds();
                let mut row = 0;
                for index in 0..8 {
                    let card = window
                        .find(format!("collection-artists-card-{index}"))
                        .bounds();
                    if (f32::from(card.origin.y) - f32::from(first.origin.y)).abs() < 1.0 {
                        row += 1;
                    }
                }
                assert_eq!(row, expected.max(1), "colunas em {width}: {expected}");
                let last = window
                    .find(format!("collection-artists-card-{}", expected.max(1) - 1))
                    .bounds();
                let grid_right = f32::from(grid.origin.x) + grid_width;
                let last_right = f32::from(last.origin.x) + f32::from(last.size.width);
                assert!(
                    (last_right - grid_right).abs() < 1.0,
                    "o último card termina com o grid em {width}: card {last_right}, grid {grid_right}"
                );
                assert!(
                    f32::from(first.size.width) >= cards::PROFILE_CARD_MIN,
                    "a célula nunca encolhe da mínima"
                );
            })
            .unwrap();
        }
    }

    /// O grant no cofre para a conta dada (id do usuário), válido por uma
    /// hora: o restore não refresca.
    fn grant_json_user(user_id: u64) -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":{user_id},"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão sobre o cofre dado (o teste troca de conta guardando
    /// grants nele, como o app faz com o cofre do sistema).
    fn session_with_store(
        cx: &mut TestAppContext,
        server: &TestServer,
        store: Arc<MemoryStore>,
    ) -> Entity<Session> {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        })
    }

    /// GETs de um caminho exato (a query fica de fora do casamento).
    fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
        server
            .requests()
            .into_iter()
            .filter(|request| {
                request.method == "GET" && request.path.split('?').next() == Some(path)
            })
            .map(|request| request.path)
            .collect()
    }

    /// A página de uma lista com um álbum (o caminho de `favorites` é por
    /// conta: cada uma tem a sua resposta; os favoritos vêm embrulhados
    /// em `{item}`, como os curtidos).
    fn albums_json(album_id: u64, title: &str) -> String {
        format!(
            r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"item":{{"id":{album_id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":10,"duration":600}}}}]}}"#
        )
    }

    /// O rótulo acessível de um elemento da janela (o texto do chip).
    fn chip_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id.to_string())
                .unwrap_or_else(|| panic!("falta o elemento {id}"))
                .label()
                .unwrap_or_default()
                .to_string()
        })
        .unwrap()
    }

    /// `offline_chip_excludes_pending_collection` (D1): a playlist com o
    /// download pedido e o job pendente não entra no chip (conta 0);
    /// concluídos os jobs, conta 1.
    #[gpui_kit::test]
    async fn offline_chip_excludes_pending_collection(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        for path in [
            "/v1/users/12345678/favorites/tracks",
            "/v1/users/12345678/favorites/albums",
            "/v1/users/12345678/favorites/artists",
            "/v1/users/12345678/favorites/videos",
            "/v1/users/12345678/playlistsAndFavoritePlaylists",
        ] {
            server.on(
                "GET",
                path,
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "GET",
            "/v2/favorites/mixes",
            ScriptedResponse::json(200, r#"{"limit":50,"offset":0,"total":0,"items":[]}"#),
        );
        const PLAYLIST: &str = "bbbbbbbb-0000-4000-8000-000000000001";
        server.on(
            "GET",
            "/v1/users/12345678/playlists",
            ScriptedResponse::json(
                200,
                &format!(
                    r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"uuid":"{PLAYLIST}","title":"Fim de semana","numberOfTracks":2,"duration":400,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}]}}"#
                ),
            ),
        );
        server.on(
            "GET",
            &format!("/v1/playlists/{PLAYLIST}/items"),
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[
                    {"type":"track","item":{"id":91,"title":"Faixa 91","duration":200,"allowStreaming":true,"streamReady":true,"artists":[{"id":1,"name":"Artista"}]}},
                    {"type":"track","item":{"id":92,"title":"Faixa 92","duration":200,"allowStreaming":true,"streamReady":true,"artists":[{"id":1,"name":"Artista"}]}}
                ]}"#,
            ),
        );
        for id in [91, 92] {
            let bts = format!(
                r#"{{"mimeType":"audio/flac","codecs":"flac","encryptionType":"NONE","urls":["{}{}?token=segredo"]}}"#,
                server.base_url(),
                format!("/audio/{id}")
            );
            server.on(
                "GET",
                &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
                ScriptedResponse::json(
                    200,
                    &format!(
                        r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"LOSSLESS","manifestMimeType":"application/vnd.tidal.bts","manifest":"{}"}}"#,
                        base64::Engine::encode(
                            &base64::engine::general_purpose::STANDARD,
                            bts
                        )
                    ),
                )
                .with_delay(Duration::from_millis(1200)),
            );
            server.on(
                "GET",
                &format!("/audio/{id}"),
                ScriptedResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: format!("audio da faixa {id}").into_bytes(),
                    delay: None,
                },
            );
        }
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session.clone(), player, dirs);

        // Os downloads sobre a sessão, com espaço livre (a fila anda).
        let library_root = tempfile::tempdir().expect("diretório temporário");
        cx.update(|cx| {
            crate::shared_library::install(
                session.clone(),
                Some(library_root.path().to_path_buf()),
                cx,
            );
        });
        let settings = shell.read_with(cx, |shell, _| shell.settings().clone());
        let downloads = cx.update(|cx| {
            let downloads = crate::downloads::install(session.clone(), settings, cx);
            downloads.update(cx, |downloads, _| {
                downloads.set_free_space(std::sync::Arc::new(|_| Some(u64::MAX)));
            });
            downloads
        });
        cx.condition(&downloads, |downloads, _| downloads.ready())
            .await;

        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;
        click(cx, window, "collection-section-playlists");
        until_visible(cx, window, "collection-playlists-offline-chip").await;

        // Pede o download: mantida na hora, com os jobs na fila.
        let collection = CollectionRef::new(CollectionKind::Playlist, PLAYLIST.to_string());
        downloads.update(cx, |downloads, cx| {
            downloads.download_collection(collection.clone(), "Fim de semana".into(), cx);
        });
        cx.condition(&downloads, |downloads, _| !downloads.queue().is_empty())
            .await;
        assert!(
            downloads.read_with(cx, |downloads, _| downloads.keeps(&collection)),
            "pedida: mantida na hora"
        );
        assert_eq!(
            chip_label(cx, window, "collection-playlists-offline-count"),
            "0 offline",
            "com o job pendente, o chip conta 0"
        );

        // Concluídos os jobs, conta 1.
        cx.condition(&downloads, |downloads, _| downloads.downloaded().len() == 2)
            .await;
        for _ in 0..400 {
            if chip_label(cx, window, "collection-playlists-offline-count") == "1 offline" {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        assert_eq!(
            chip_label(cx, window, "collection-playlists-offline-count"),
            "1 offline",
            "concluído o download, o chip conta 1"
        );
    }

    /// `offline_filter_keeps_input_visible` (D1): com o chip ligado e 2
    /// baixadas, digitar no filtro algo que não casa nenhuma ("zzz") não
    /// some com o campo nem mostra o vazio offline — a tabela mostra o
    /// "sem resultados" dela.
    #[gpui_kit::test]
    async fn offline_filter_keeps_input_visible(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(200, FAVORITES_TRACKS),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session.clone(), player, dirs);

        // Os downloads com as 2 curtidas baixadas.
        let library_root = tempfile::tempdir().expect("diretório temporário");
        cx.update(|cx| {
            crate::shared_library::install(
                session.clone(),
                Some(library_root.path().to_path_buf()),
                cx,
            );
        });
        let settings = shell.read_with(cx, |shell, _| shell.settings().clone());
        let downloads = cx.update(|cx| crate::downloads::install(session.clone(), settings, cx));
        cx.condition(&downloads, |downloads, _| downloads.ready())
            .await;
        // Semeia DEPOIS da loja pronta (a carga assíncrona dela parte do
        // disco e apagaria o seed).
        downloads.update(cx, |downloads, cx| {
            downloads.seed_downloaded(&[31, 32], cx);
        });

        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-tracks-offline-chip").await;

        // Liga o chip e filtra por algo que não casa nenhuma baixada.
        click(cx, window, "collection-tracks-offline-chip");
        until_visible(cx, window, "liked-row-0").await;
        let table = shell.read_with(cx, |shell, cx| {
            shell.collection_view().read(cx).tracks_table().clone()
        });
        table.update(cx, |table, cx| table.set_filter("zzz", cx));
        cx.run_until_parked();

        // O campo segue na árvore e a tabela mostra o "sem resultados"
        // dela — não o vazio offline.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("liked-filter").is_some(),
                "o campo de filtro não some no meio da digitação"
            );
            assert!(
                window.try_find("liked-no-match").is_some(),
                "a tabela mostra o sem resultados dela"
            );
            assert!(
                window.try_find("collection-tracks-offline-empty").is_none(),
                "o vazio offline não toma a seção com filtro ativo"
            );
        })
        .unwrap();
    }

    /// `album_tracks_failure_retries` (D1): a 1.ª leitura das faixas falha
    /// (500) — a chave não é gravada e o pedido sai do ar; reabrir o chip
    /// pede de novo e guarda.
    #[gpui_kit::test]
    async fn album_tracks_failure_retries(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        for path in [
            "/v1/users/12345678/favorites/tracks",
            "/v1/users/12345678/favorites/artists",
            "/v1/users/12345678/favorites/videos",
            "/v1/users/12345678/playlists",
            "/v1/users/12345678/playlistsAndFavoritePlaylists",
        ] {
            server.on(
                "GET",
                path,
                ScriptedResponse::json(
                    200,
                    r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "GET",
            "/v2/favorites/mixes",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/albums",
            ScriptedResponse::json(200, &albums_json(501, "Album X")),
        );
        // A 1.ª leitura falha (o 500 retenta no cliente e cai), a 2.ª vem.
        server.on(
            "GET",
            "/v1/albums/501/tracks",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v1/albums/501/tracks",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v1/albums/501/tracks",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v1/albums/501/tracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"id":71001,"title":"Faixa 1","duration":200}]}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;
        click(cx, window, "collection-section-albums");
        until_visible(cx, window, "collection-albums-offline-chip").await;

        // Liga o chip: a leitura falha — chave ausente, pedido fora do ar.
        click(cx, window, "collection-albums-offline-chip");
        for _ in 0..500 {
            let (loading, known) = shell.read_with(cx, |shell, cx| {
                let view = shell.collection_view().read(cx);
                (
                    view.album_tracks_loading,
                    view.album_tracks.contains_key(&501),
                )
            });
            if !loading {
                assert!(!known, "a falha não grava a chave (reabrir pede de novo)");
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        shell.read_with(cx, |shell, cx| {
            let view = shell.collection_view().read(cx);
            assert!(
                !view.album_tracks_loading,
                "o pedido saiu do ar inclusive no erro"
            );
            assert!(
                !view.album_tracks.contains_key(&501),
                "a falha não grava a chave"
            );
        });

        // Desliga e religa o chip: pede de novo e guarda.
        click(cx, window, "collection-albums-offline-chip");
        click(cx, window, "collection-albums-offline-chip");
        for _ in 0..500 {
            let known = shell.read_with(cx, |shell, cx| {
                shell
                    .collection_view()
                    .read(cx)
                    .album_tracks
                    .contains_key(&501)
            });
            if known {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        shell.read_with(cx, |shell, cx| {
            let view = shell.collection_view().read(cx);
            assert_eq!(
                view.album_tracks.get(&501),
                Some(&vec![71001]),
                "reabrir o chip pede de novo e guarda"
            );
            assert!(!view.album_tracks_loading, "o pedido saiu do ar no sucesso");
        });
        assert!(
            gets_to(&server, "/v1/albums/501/tracks").len() >= 2,
            "a releitura pediu de novo"
        );
    }

    /// `collection_resets_between_accounts`: os grids da Coleção são da
    /// conta corrente — depois do logout da A e do login da B (com a
    /// Coleção ABERTA na tela), os grids são re-pedidos e mostram o dado
    /// de B, nunca o de A (uma conta não vê o que é da outra; e o login
    /// chegando com a tela parada carrega as seções — nada fica preso).
    #[gpui_kit::test]
    async fn collection_resets_between_accounts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        // As duas contas: A é a 12345678, B é a 87654321.
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/87654321",
            ScriptedResponse::json(
                200,
                r#"{"id":87654321,"firstName":"Grace","lastName":"Hopper","countryCode":"BR"}"#,
            ),
        );
        // Os grids de cada conta (caminhos por conta).
        server.on(
            "GET",
            "/v1/users/12345678/favorites/albums",
            ScriptedResponse::json(200, &albums_json(501, "Album A")),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/albums",
            ScriptedResponse::json(200, &albums_json(601, "Album B")),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/artists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":11,"name":"Artist A"}}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/artists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":22,"name":"Artist B"}}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/12345678/playlists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/playlists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        // As curtidas (a seção Tracks): página vazia para as duas.
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/tracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );

        // Entra a conta A e abre a Coleção.
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json_user(12345678))
            .expect("grant A no cofre");
        let session = session_with_store(cx, &server, store.clone());
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session.clone(), player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;

        // Os grids de A chegam.
        crate::session::tests::until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                shell
                    .collection_view()
                    .read(cx)
                    .grids
                    .as_ref()
                    .is_some_and(|grids| grids.albums.first().map(|a| a.id.0) == Some(501))
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let grids = shell.collection_view().read(cx).grids.as_ref().unwrap();
            assert_eq!(grids.albums[0].id, model::AlbumId(501), "albums de A");
            assert_eq!(grids.artists[0].id, model::ArtistId(11), "artistas de A");
        });

        // Sai da conta A — o cofre esvazia antes do próximo login.
        session.update(cx, |session, cx| session.sign_out(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedOut { .. })
        })
        .await;
        crate::session::tests::until(cx, Duration::from_secs(2), || {
            store.load(VAULT_KEY).unwrap().is_none()
        })
        .await;

        // Entra a conta B SEM SAIR da Coleção: a tela está parada na
        // rota — os grids são re-pedidos e mostram B.
        store
            .save(VAULT_KEY, &grant_json_user(87654321))
            .expect("grant B no cofre");
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { user, .. } if user.id.0 == 87654321)
        })
        .await;
        crate::session::tests::until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                shell
                    .collection_view()
                    .read(cx)
                    .grids
                    .as_ref()
                    .is_some_and(|grids| grids.albums.first().map(|a| a.id.0) == Some(601))
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let grids = shell.collection_view().read(cx).grids.as_ref().unwrap();
            assert_eq!(
                grids.albums[0].id,
                model::AlbumId(601),
                "albums de B (o de A não sobrou)"
            );
            assert_eq!(grids.artists[0].id, model::ArtistId(22), "artistas de B");
            assert!(
                !grids.albums.iter().any(|album| album.id.0 == 501),
                "nada de A nos grids de B"
            );
        });
        assert_eq!(
            gets_to(&server, "/v1/users/87654321/favorites/albums").len(),
            2,
            "os grids foram re-pedidos para a conta B (e a sincronização \
             dos corações lê a página para o cache, com nomes)"
        );
    }
}
