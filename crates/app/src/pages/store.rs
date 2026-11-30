//! O armazenamento de páginas da navegação: a entidade [`Pages`] guarda,
//! por [`Route`], os dados de cada página (`PageData`) com a **geração**
//! que os buscou — resposta atrasada nunca sobrescreve a navegação do
//! usuário (o padrão de guarda da F2, aplicado a cada fluxo por página).
//!
//! As listas longas (faixas de álbum, de playlist, top tracks do artista
//! e itens de mix) vivem em [`WindowedList`] e o scroll fundo pede as
//! janelas por [`Pages::request_window`] — a janela que falta é pedida
//! UMA vez; o pedido em voo cobre as visões repetidas, e a resposta só
//! entra na geração que a pediu (uma página renovada substitui a lista
//! inteira; a janela velha nunca é reabsorvida).
//!
//! O despejo é LRU pelas capas do desktop do TIDAL (12 playlists, 16
//! álbuns, 10 artistas, 8 mixes, 8 shelves), com o relógio de uso de
//! cada visita: a página recém-aberta é sempre a mais usada — voltar
//! para ela nunca a deixa cair.
//!
//! A Home é offline-first: o snapshot da conta
//! ([`crate::account_cache`]) pinta a página na hora e a resposta viva
//! vem por cima, com a MESMA geração — quem chega primeiro na tela é
//! substituído por quem chega vivo. A saída da conta purga o cache dela
//! e derruba as páginas: uma conta não vê o que é da outra.

use std::collections::HashMap;
use std::sync::Arc;

use desktop_platform::paths::AppDirs;
use gpui_kit::{Context, Entity, Subscription, Task};
use tidalgpui_model as model;
use tidalgpui_model::{WindowNeed, WindowedList};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;

use crate::account_cache::{AccountCache, HomeSnapshot};
use crate::error_text::api_error_text;
use crate::messages;
use crate::router::Route;
use crate::session::{AuthState, Session};

#[cfg(test)]
mod tests;

/// A página Explore na API.
const EXPLORE_PATH: &str = "pages/explore";

/// A janela pedida ao abrir cada página de lista; o scroll fundo pede as
/// outras (o `playlist_items` da API cala em 100).
const WINDOW: u32 = 100;

/// Quantas faixas e créditos por faixa a página de créditos lê, no máximo
/// (como o TidalFast: cem por página, até mil).
const MAX_CREDITS_TRACKS: u32 = 1000;

/// Quantos itens de discografia/vídeos a página do artista traz de cada
/// grupo (o teto do `artists/{id}/albums` do v1): as grades de cards não
/// são janeladas nesta fase — a primeira página de cada filtro basta.
const ARTIST_ITEMS: u32 = 100;

/// Quantos resultados a busca v2 pede de cada tipo (como a página de
/// resultados do player web).
const SEARCH_LIMIT: u32 = 50;

/// Capas do despejo LRU, por tipo de página (como no desktop do TIDAL).
const MAX_PLAYLISTS: usize = 12;
const MAX_ALBUMS: usize = 16;
const MAX_ARTISTS: usize = 10;
const MAX_MIXES: usize = 8;
const MAX_SHELVES: usize = 8;

/// O estado de uma página: a caminho, pronta com a geração que a
/// buscou, ou falhou com o aviso legível da geração que falhou. A
/// geração é o guardião: uma resposta (dado ou falha) de geração velha
/// é descartada, nunca desfaz a navegação do usuário.
#[derive(Debug, Clone, PartialEq)]
pub enum Loadable<T> {
    /// Buscando: a tela mostra o esqueleto (a revisita re-emite).
    Loading,
    /// A busca falhou com este aviso legível (sem segredos nem URLs — o
    /// crate `tidal` garante no `Display`); a revisita da rota tenta de
    /// novo. A geração é a da busca que falhou — uma falha atrasada de
    /// geração velha nunca sobrescreve um estado mais novo. `offline`
    /// marca a falha de REDE (DNS/conexão recusada): a tela mostra o
    /// estado vazio offline em vez do aviso com retry.
    Failed {
        notice: String,
        offline: bool,
        generation: u64,
    },
    /// Pronta, com os dados e a geração que a buscou.
    Ready { data: T, generation: u64 },
}

/// O que uma página mostra, por tipo de rota.
#[derive(Debug, Clone, PartialEq)]
pub enum PageData {
    Home(HomeData),
    Album(AlbumData),
    AlbumCredits(AlbumCreditsData),
    Playlist(PlaylistData),
    Artist(ArtistData),
    ArtistTopTracks(ArtistTopTracksData),
    Mix(MixData),
    Shelf(ShelfData),
    Search(SearchData),
    LikedSongs(LikedSongsData),
    /// A tela de um vídeo aberto por id (card, busca ou deep link).
    Video(VideoData),
}

/// A Home: as shelves do feed — offline-first: o snapshot da conta pinta
/// a página na hora e a resposta viva vem por cima.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeData {
    pub shelves: Vec<model::Shelf>,
}

impl From<HomeSnapshot> for HomeData {
    fn from(snapshot: HomeSnapshot) -> Self {
        Self {
            shelves: snapshot.shelves,
        }
    }
}

/// A página de vídeo: os metadados da rota `Video(id)` (o stream é uma
/// chamada à parte e fica no player).
#[derive(Debug, Clone, PartialEq)]
pub struct VideoData {
    pub video: model::Video,
}

/// A página de álbum: o herói e as faixas na ordem do disco.
#[derive(Debug, Clone, PartialEq)]
pub struct AlbumData {
    pub album: model::Album,
    pub tracks: WindowedList<model::Track>,
    /// As shelves do rodapé (`album_page`: outras versões, mais álbuns do
    /// artista, relacionados) — esforço melhor: o erro nelas não derruba a
    /// página.
    pub shelves: Vec<model::Shelf>,
}

/// A página de créditos do álbum: o mesmo herói (com a data por extenso e
/// sem o botão Créditos), as abas Créditos e Info.
#[derive(Debug, Clone, PartialEq)]
pub struct AlbumCreditsData {
    /// O álbum do herói.
    pub album: model::Album,
    /// As faixas na ordem do disco (número, título e artistas dos cards).
    pub tracks: Vec<model::Track>,
    /// A resenha do TIDAL (`None` quando ele não tem — a Info mostra só
    /// os créditos gerais).
    pub review: Option<String>,
    /// Os créditos do lançamento (a seção geral da Info).
    pub credits: Vec<model::Credit>,
    /// Os créditos por faixa (a aba Créditos), na ordem da API.
    pub track_credits: Vec<model::TrackCredits>,
}

/// A página de playlist: o herói e os itens na ordem em que foram
/// adicionados.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistData {
    pub playlist: model::Playlist,
    pub tracks: WindowedList<model::Track>,
}

/// A página de artista: o herói (com os seguidores e a bio), as top
/// tracks (as primeiras 10 na tela; o resto é a rota
/// [`Route::ArtistTopTracks`]) e as seções da página — a discografia
/// pelos TRÊS filtros do v1, os similares e os vídeos (sem botão de
/// tocar: vídeo é F8).
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistData {
    pub artist: model::Artist,
    /// Quantas pessoas seguem o artista (`None` quando o TIDAL não dá
    /// contagem — a linha some do herói).
    pub followers: Option<u64>,
    /// A biografia em texto corrido (`None` quando o TIDAL não tem).
    pub bio: Option<String>,
    pub top_tracks: WindowedList<model::Track>,
    pub discography: Discography,
    pub similar: Vec<model::Artist>,
    pub videos: Vec<model::Video>,
}

/// A discografia do artista pelos TRÊS filtros que o v1 tem (ruling da
/// revisão do T3): o v1 não tem `APPEARS_ON` — o `COMPILATIONS` dele é a
/// lista "Appears On". Os chips da página são estes três grupos, já
/// carregados com a página (trocar de chip é client-side).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Discography {
    pub albums: Vec<model::Album>,
    pub ep_singles: Vec<model::Album>,
    pub compilations: Vec<model::Album>,
}

/// A página de busca (T5): os resultados da busca v2 — o primeiro hit
/// ranqueado, uma página por tipo e a correção sugerida.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchData {
    pub results: model::SearchResultsV2,
}

/// As curtidas da conta: as faixas favoritadas na ordem em que foram
/// adicionadas (a mais recente primeiro) — a tabela de "Liked Songs" e a
/// seção de faixas da Coleção; o scroll fundo segue janelado como nas
/// outras listas.
#[derive(Debug, Clone, PartialEq)]
pub struct LikedSongsData {
    pub tracks: WindowedList<model::Track>,
}

/// O "show all" das top tracks do artista: a lista inteira.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistTopTracksData {
    pub artist: model::Artist,
    pub tracks: WindowedList<model::Track>,
}

/// A página de mix: o cabeçalho (`pages/mix`) e as faixas de `mix_items`.
#[derive(Debug, Clone, PartialEq)]
pub struct MixData {
    pub mix: Option<model::Mix>,
    pub tracks: WindowedList<model::Track>,
}

/// A shelf do "View all" (`pages/data/<uuid>`, `v2/...`): as shelves da
/// página de dados.
#[derive(Debug, Clone, PartialEq)]
pub struct ShelfData {
    pub shelves: Vec<model::Shelf>,
}

/// O armazenamento de páginas da navegação: o dono dos dados de cada
/// rota, com a geração de cada busca e o despejo LRU.
///
/// Sem `Debug` de propósito: os dados carregam a API viva da sessão nas
/// tarefas em voo.
pub struct Pages {
    session: Entity<Session>,
    /// Os diretórios do app — o cache de conta mora no de cache.
    dirs: AppDirs,
    /// As páginas, por rota.
    pages: HashMap<Route, Loadable<PageData>>,
    /// A geração esperada da resposta de cada rota (a da última emissão).
    era_of: HashMap<Route, u64>,
    /// O relógio das gerações (global: cada emissão abre uma nova).
    next_era: u64,
    /// O carimbo de uso de cada rota (o relógio do despejo LRU).
    used: HashMap<Route, u64>,
    used_clock: u64,
    /// O texto do cabeçalho que a releitura de uma playlist não sobrescreve
    /// (ver [`Pages::refresh`]).
    kept_headers: HashMap<Route, model::Playlist>,
    /// As janelas em voo por rota: `(offset, limit)` — o pedido em voo
    /// cobre as visões repetidas do scroll.
    windows_in_flight: HashMap<Route, Vec<(u32, u32)>>,
    /// O cache em disco da conta corrente (no `SignedIn`).
    account: Option<AccountCache>,
    /// O snapshot da Home da conta, JÁ NA MEMÓRIA: lido no runtime quando
    /// a conta entra (nada de disco na thread da UI) e daí em diante é
    /// disto que a Home pinta — offline-first sem rede e sem disco no
    /// caminho de render.
    home_snapshot: Option<HomeSnapshot>,
    /// A geração da leitura do snapshot em voo (a conta trocar durante
    /// a leitura descarta o que leu).
    snapshot_era: u64,
    /// Observa a sessão: a conta entra no `SignedIn` e a saída purga o
    /// cache dela e derruba as páginas.
    _observe: Subscription,
    /// As pontes das respostas em voo.
    _tasks: Vec<Task<()>>,
}

impl Pages {
    /// O armazenamento sobre a sessão dada. Observa a sessão: no
    /// `SignedIn` o cache da conta entra; fora dele, o cache da conta é
    /// purgado e as páginas caem — nada de uma conta sobra para a outra.
    pub fn new(session: Entity<Session>, dirs: AppDirs, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&session, |pages, _session, cx| {
            pages.session_changed(cx);
        });
        let mut pages = Self {
            session,
            dirs,
            pages: HashMap::new(),
            era_of: HashMap::new(),
            next_era: 0,
            used: HashMap::new(),
            used_clock: 0,
            kept_headers: HashMap::new(),
            windows_in_flight: HashMap::new(),
            account: None,
            home_snapshot: None,
            snapshot_era: 0,
            _observe: observe,
            _tasks: Vec::new(),
        };
        pages.session_changed(cx);
        pages
    }

    /// Garante que a página de `route` esteja carregada. Só dispara
    /// requisição quando a rota está `Loading`, `Failed` ou ausente —
    /// página `Ready` NUNCA é buscada de novo (voltar/avançar reusa a
    /// página viva).
    ///
    /// Chame na navegação (o `open`/`back`/`forward` do roteador), não a
    /// cada quadro: `Loading` e `Failed` re-emitem com uma geração nova
    /// — a resposta velha é descartada pela geração, e a nova vence. É
    /// também o "tentar de novo" de uma carga que falhou: a revisita da
    /// rota (voltar, reabrir) refaz o pedido.
    pub fn ensure_loaded(&mut self, route: &Route, cx: &mut Context<Self>) {
        self.touch(route);
        // Pronta é pronta: voltar/avançar reusa a página viva, sem re-fetch.
        if matches!(self.pages.get(route), Some(Loadable::Ready { .. })) || !has_page(route) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            // Sem sessão não há nada a buscar; a tela re-age quando o
            // `SignedIn` chegar.
            return;
        };
        // Cada emissão abre uma geração: a resposta dela só vale se
        // ninguém re-emitiu enquanto isso.
        self.next_era = self.next_era.wrapping_add(1);
        let era = self.next_era;
        self.era_of.insert(route.clone(), era);
        self.kept_headers.remove(route);
        // A Home é offline-first: o snapshot da conta — JÁ NA MEMÓRIA (lido
        // no runtime quando a conta entrou) — pinta a página NA HORA; a
        // resposta viva vem por cima, com a MESMA geração: quem chega
        // primeiro na tela é substituído por quem chega vivo. Antes de o
        // fundo ler o disco, fica o esqueleto — a leitura pinta em voo.
        let cached_home = (route == &Route::Home)
            .then(|| self.home_snapshot.clone())
            .flatten()
            .map(|snapshot| Loadable::Ready {
                data: PageData::Home(HomeData::from(snapshot)),
                generation: era,
            });
        self.pages
            .insert(route.clone(), cached_home.unwrap_or(Loadable::Loading));
        self.fetch_page(route.clone(), api, era, cx);
    }

    /// A visão `[offset, offset + limit)` da lista da página, para o
    /// scroll fundo. O que já é conhecido não pede nada; a janela que
    /// falta é pedida UMA vez — o pedido em voo cobre a mesma visão
    /// pedida de novo, e a resposta só entra na geração que a pediu.
    pub fn request_window(
        &mut self,
        route: &Route,
        offset: u32,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
        // A página precisa estar pronta e ter lista: a carga inicial já
        // cobre a primeira janela. A visão pedida vira um par (geração,
        // falta?) — o empréstimo da página acaba aqui.
        let (era, missing) = {
            let Some(Loadable::Ready { data, generation }) = self.pages.get_mut(route) else {
                return;
            };
            let Some(list) = windowed_tracks_mut(data) else {
                return;
            };
            (
                *generation,
                matches!(list.window_at(offset, limit), WindowNeed::Missing(..)),
            )
        };
        if !missing {
            return;
        }
        // O pedido em voo cobre esta visão? Então não dispara outro.
        let covered = self.windows_in_flight.get(route).is_some_and(|windows| {
            windows.iter().any(|&(start, len)| {
                start <= offset && start.saturating_add(len) >= offset.saturating_add(limit)
            })
        });
        if covered {
            return;
        }
        self.windows_in_flight
            .entry(route.clone())
            .or_default()
            .push((offset, limit));
        let Some(api) = self.session.read(cx).api() else {
            self.remove_window(route, offset, limit);
            return;
        };
        self.fetch_window(route.clone(), era, offset, limit, api, cx);
    }

    /// Relê uma página já pedida sem tirá-la da tela: a pronta fica até a
    /// resposta nova entrar (e fica se ela falhar). Com `header`, o
    /// cabeçalho da playlist mostrado vale sobre o que a releitura trouxer.
    pub fn refresh(
        &mut self,
        route: &Route,
        header: Option<model::Playlist>,
        cx: &mut Context<Self>,
    ) {
        if !self.pages.contains_key(route) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.next_era = self.next_era.wrapping_add(1);
        let era = self.next_era;
        self.era_of.insert(route.clone(), era);
        if !matches!(self.pages.get(route), Some(Loadable::Ready { .. })) {
            self.pages.insert(route.clone(), Loadable::Loading);
        }
        match header {
            Some(header) => {
                self.kept_headers.insert(route.clone(), header);
            }
            None => {
                self.kept_headers.remove(route);
            }
        }
        self.fetch_page(route.clone(), api, era, cx);
        cx.notify();
    }

    /// Refaz todas as páginas guardadas (a troca de idioma muda o que o
    /// TIDAL responde): a pronta fica na tela até a nova chegar, e a que
    /// falhou tenta de novo — como [`Pages::refresh`], por rota.
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        let routes: Vec<Route> = self.pages.keys().cloned().collect();
        for route in &routes {
            self.refresh(route, None, cx);
        }
    }

    /// Derruba a página da rota (e a resposta dela em voo).
    pub fn forget(&mut self, route: &Route, cx: &mut Context<Self>) {
        self.pages.remove(route);
        self.used.remove(route);
        self.era_of.remove(route);
        self.windows_in_flight.remove(route);
        self.kept_headers.remove(route);
        cx.notify();
    }

    fn ready_playlist(&self, id: &model::PlaylistId) -> Option<&PlaylistData> {
        match self.pages.get(&Route::Playlist(id.clone())) {
            Some(Loadable::Ready {
                data: PageData::Playlist(page),
                ..
            }) => Some(page),
            _ => None,
        }
    }

    /// O cabeçalho da página da playlist, se ela está pronta.
    pub fn playlist_header(&self, id: &model::PlaylistId) -> Option<&model::Playlist> {
        self.ready_playlist(id).map(|page| &page.playlist)
    }

    /// Os ids de todos os itens, se a página tem a playlist inteira.
    pub fn whole_playlist(&self, id: &model::PlaylistId) -> Option<Vec<model::TrackId>> {
        let list = &self.ready_playlist(id)?.tracks;
        (0..list.total() as usize)
            .map(|index| list.item_at(index).map(|track| track.id))
            .collect()
    }

    /// Todas as faixas de um álbum, playlist ou mix cuja página pronta as
    /// tem inteiras.
    pub fn whole_tracks(&self, route: &Route) -> Option<Vec<model::Track>> {
        let Some(Loadable::Ready { data, .. }) = self.pages.get(route) else {
            return None;
        };
        let list = match data {
            PageData::Album(page) => &page.tracks,
            PageData::Playlist(page) => &page.tracks,
            PageData::Mix(page) => &page.tracks,
            _ => return None,
        };
        if list.total() == 0 {
            return None;
        }
        (0..list.total() as usize)
            .map(|index| list.item_at(index).cloned())
            .collect()
    }

    /// A faixa na linha `index` e quantas vezes ela aparece antes (entre as
    /// linhas carregadas).
    pub fn playlist_row(
        &self,
        id: &model::PlaylistId,
        index: usize,
    ) -> Option<(model::Track, usize)> {
        let list = &self.ready_playlist(id)?.tracks;
        let track = list.item_at(index)?.clone();
        let before = (0..index)
            .filter(|row| list.item_at(*row).is_some_and(|other| other.id == track.id))
            .count();
        Some((track, before))
    }

    /// A playlist da página já chegou por inteiro (todas as janelas)?
    pub fn playlist_loaded(&self, id: &model::PlaylistId) -> bool {
        self.ready_playlist(id)
            .is_some_and(|page| all_windows_arrived(&page.tracks))
    }

    /// Os ids de TODAS as linhas da playlist, na ordem da página, quando
    /// estão todas carregadas (`None` com janela faltando).
    pub fn playlist_track_ids(&self, id: &model::PlaylistId) -> Option<Vec<model::TrackId>> {
        let list = &self.ready_playlist(id)?.tracks;
        (0..list.total() as usize)
            .map(|index| list.item_at(index).map(|track| track.id))
            .collect()
    }

    /// Mexe na página da playlist pronta. A releitura que estava em voo é
    /// descartada: ela saiu antes desta mudança.
    fn edit_playlist(
        &mut self,
        id: &model::PlaylistId,
        edit: impl FnOnce(&mut PlaylistData),
        cx: &mut Context<Self>,
    ) {
        let route = Route::Playlist(id.clone());
        let Some(Loadable::Ready {
            data: PageData::Playlist(page),
            ..
        }) = self.pages.get_mut(&route)
        else {
            return;
        };
        edit(page);
        self.next_era = self.next_era.wrapping_add(1);
        self.era_of.insert(route, self.next_era);
        cx.notify();
    }

    pub fn set_playlist_header(&mut self, header: model::Playlist, cx: &mut Context<Self>) {
        let id = header.id.clone();
        self.edit_playlist(&id, |page| page.playlist = header, cx);
    }

    /// As faixas entram no fim; com a lista incompleta, só o total cresce e
    /// as linhas vêm na releitura.
    pub fn append_to_playlist(
        &mut self,
        id: &model::PlaylistId,
        tracks: Vec<model::Track>,
        cx: &mut Context<Self>,
    ) {
        let whole = self.whole_playlist(id).is_some();
        self.edit_playlist(
            id,
            |page| {
                let end = page.tracks.total();
                let total = end + tracks.len() as u32;
                if whole {
                    page.tracks.absorb(end, tracks, total);
                } else {
                    page.tracks.absorb(end, Vec::new(), total);
                }
            },
            cx,
        );
    }

    /// Desfaz um [`Self::append_to_playlist`]: tira a última ocorrência de
    /// cada uma das faixas.
    pub fn take_last_from_playlist(
        &mut self,
        id: &model::PlaylistId,
        tracks: &[model::TrackId],
        cx: &mut Context<Self>,
    ) {
        self.edit_playlist(
            id,
            |page| {
                for track in tracks.iter().rev() {
                    let last = (0..page.tracks.total() as usize).rev().find(|index| {
                        page.tracks
                            .item_at(*index)
                            .is_some_and(|row| row.id == *track)
                    });
                    if let Some(index) = last {
                        page.tracks = without(&page.tracks, index as u32);
                    }
                }
            },
            cx,
        );
    }

    pub fn remove_from_playlist(
        &mut self,
        id: &model::PlaylistId,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.edit_playlist(
            id,
            |page| page.tracks = without(&page.tracks, index as u32),
            cx,
        );
    }

    pub fn insert_into_playlist(
        &mut self,
        id: &model::PlaylistId,
        index: usize,
        track: model::Track,
        cx: &mut Context<Self>,
    ) {
        self.edit_playlist(
            id,
            |page| page.tracks = with(&page.tracks, index as u32, track),
            cx,
        );
    }

    /// A conta dona das páginas, no `SignedIn`.
    pub fn account_id(&self) -> Option<&str> {
        self.account.as_ref().map(AccountCache::account_id)
    }

    /// O estado da página da rota (a tela observa: `Loading` esqueleto,
    /// `Failed` o aviso legível com o tentar-de-novo da revisita,
    /// `Ready` os dados).
    pub fn page(&self, route: &Route) -> Option<&Loadable<PageData>> {
        self.pages.get(route)
    }

    /// A sessão mudou: no `SignedIn` o cache da conta entra; fora dele,
    /// o cache da conta é purgado e as páginas caem — o dado de uma
    /// conta não sobra para a outra.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        };
        match account {
            // A mesma conta seguida: nada a fazer (a observação dispara
            // para mais que trocas de estado).
            Some(id) if self.account.as_ref().is_some_and(|c| c.account_id() == id) => {}
            Some(id) => {
                self.account = Some(AccountCache::new(&self.dirs, &id));
                // O snapshot da conta nova é lido no FUNDO (nada de disco
                // na thread da UI) e fica na memória.
                self.home_snapshot = None;
                self.read_home_snapshot(&id, cx);
                cx.notify();
            }
            None => {
                // Saiu (ou nunca entrou): o cache da conta que saiu é
                // purgado, as páginas caem e o snapshot em memória sai
                // com elas.
                if let Some(cache) = self.account.take() {
                    cache.purge();
                }
                self.home_snapshot = None;
                self.pages.clear();
                self.used.clear();
                self.era_of.clear();
                self.windows_in_flight.clear();
                self.kept_headers.clear();
                // Quem guarda estado sobre as páginas (a seleção das
                // tabelas) fica sabendo na hora.
                cx.notify();
            }
        }
    }

    /// Lê o snapshot da Home da conta no runtime — a leitura de disco
    /// fica FORA da thread da UI — e o deixa NA MEMÓRIA: daqui em diante
    /// a Home pinta dele sem tocar o disco de novo. Atrás da geração: a
    /// conta trocar durante a leitura descarta o que leu.
    fn read_home_snapshot(&mut self, account: &str, cx: &mut Context<Self>) {
        self.snapshot_era = self.snapshot_era.wrapping_add(1);
        let era = self.snapshot_era;
        let dirs = self.dirs.clone();
        let account = account.to_string();
        let task = cx.spawn(async move |this, cx| {
            let read = crate::runtime::spawn(async move {
                let cache = AccountCache::new(&dirs, &account);
                tokio::task::spawn_blocking(move || cache.load_home()).await
            })
            .await;
            // Leitura morta é o mesmo que ausente: como se não houvesse
            // cache — a Home segue a carga viva.
            let snapshot = match read {
                Ok(Ok(snapshot)) => snapshot,
                _ => None,
            };
            let _ = this.update(cx, |pages, cx| pages.apply_home_snapshot(era, snapshot, cx));
        });
        self._tasks.push(task);
    }

    /// O snapshot da Home leu no disco (fundo): fica na memória e, se a
    /// Home ainda está a caminho, pinta o cache com a geração do pedido
    /// vivo em voo — a resposta viva vem por cima; offline, o cache fica.
    fn apply_home_snapshot(
        &mut self,
        era: u64,
        snapshot: Option<HomeSnapshot>,
        cx: &mut Context<Self>,
    ) {
        if self.snapshot_era != era {
            return; // a conta trocou enquanto o disco era lido
        }
        let Some(snapshot) = snapshot else {
            return; // sem cache: a Home segue a carga viva
        };
        self.home_snapshot = Some(snapshot.clone());
        if let Some(&page_era) = self.era_of.get(&Route::Home)
            && matches!(self.pages.get(&Route::Home), Some(Loadable::Loading))
        {
            self.pages.insert(
                Route::Home,
                Loadable::Ready {
                    data: PageData::Home(HomeData::from(snapshot)),
                    generation: page_era,
                },
            );
            cx.notify();
        }
    }

    /// O snapshot da Home na memória (os testes esperam a leitura de
    /// fundo por aqui).
    #[cfg(test)]
    pub fn home_snapshot(&self) -> Option<&HomeSnapshot> {
        self.home_snapshot.as_ref()
    }

    /// Marca a rota como usada — o relógio do despejo LRU (toda visita
    /// conta, inclusive à página que já está pronta).
    fn touch(&mut self, route: &Route) {
        self.used_clock += 1;
        self.used.insert(route.clone(), self.used_clock);
    }

    /// Busca a página da rota no runtime e aplica pela geração: resposta
    /// de geração velha é descartada — a navegação do usuário vence.
    fn fetch_page(&mut self, route: Route, api: Arc<TidalApi>, era: u64, cx: &mut Context<Self>) {
        let load = crate::runtime::spawn({
            let route = route.clone();
            async move { load_page(&api, &route).await }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| (messages::SOMETHING_WRONG.text().to_string(), false))
                .and_then(|page| {
                    page.map_err(|error| {
                        let offline = matches!(error, ApiError::Network(_) | ApiError::Offline);
                        (api_error_text(&error), offline)
                    })
                });
            // A entidade pode ter sumido; a resposta morre com ela.
            let _ = this.update(cx, |pages, cx| pages.apply_page(route, era, result, cx));
        });
        self._tasks.push(task);
    }

    /// A resposta da página chegou: SE a geração ainda é a corrente da
    /// rota, os dados entram (com o despejo LRU); geração velha é
    /// descartada — dado ou falha. Falha em `Loading` vira `Failed` com
    /// o aviso; no cache da Home pintado, o cache fica.
    fn apply_page(
        &mut self,
        route: Route,
        era: u64,
        result: Result<PageData, (String, bool)>,
        cx: &mut Context<Self>,
    ) {
        // Geração velha: a rota foi re-emissa (ou caiu) — a resposta não
        // sobrescreve nada.
        if self.era_of.get(&route) != Some(&era) {
            return;
        }
        let kept = self.kept_headers.remove(&route);
        match result {
            Ok(mut data) => {
                if let Some(kept) = kept
                    && let PageData::Playlist(page) = &mut data
                {
                    page.playlist.title = kept.title;
                    page.playlist.description = kept.description;
                }
                // A resposta viva da Home vira o novo snapshot da conta
                // (o cache é o que o usuário viu por último).
                if let (PageData::Home(home), Some(cache)) = (&data, &self.account) {
                    cache.save_home(&HomeSnapshot {
                        shelves: home.shelves.clone(),
                    });
                }
                self.pages.insert(
                    route.clone(),
                    Loadable::Ready {
                        data,
                        generation: era,
                    },
                );
                // Uma busca só: a página da consulta nova despeja as de
                // consultas velhas (o balde da Busca não tem capa de
                // despejo LRU — "uma página só", como a Home).
                if matches!(route, Route::Search { .. }) {
                    let stale: Vec<Route> = self
                        .pages
                        .keys()
                        .filter(|other| matches!(other, Route::Search { .. }) && *other != &route)
                        .cloned()
                        .collect();
                    for evicted in stale {
                        self.pages.remove(&evicted);
                        self.used.remove(&evicted);
                        self.era_of.remove(&evicted);
                        self.windows_in_flight.remove(&evicted);
                    }
                }
                // Cada entrada despeja além da capa — e a geração das
                // despejadas morre com elas.
                for evicted in evict_over_cap(&mut self.pages, &mut self.used) {
                    self.era_of.remove(&evicted);
                    self.windows_in_flight.remove(&evicted);
                }
            }
            // Falhou: com a página em `Loading`, o estado vira `Failed`
            // com o aviso legível — a tela mostra e a revisita tenta de
            // novo. Com o cache da Home pintado (mesma geração), o cache
            // fica: offline segue mostrando o que a conta viu por
            // último. Falha de geração velha nem chega aqui — o guarda
            // acima já a descartou.
            Err((notice, offline)) => {
                log::warn!("a página {} não carregou: {}", log_key(&route), notice);
                if matches!(self.pages.get(&route), Some(Loadable::Loading)) {
                    self.pages.insert(
                        route.clone(),
                        Loadable::Failed {
                            notice,
                            offline,
                            generation: era,
                        },
                    );
                }
            }
        }
        cx.notify();
    }

    /// Busca a janela da lista da rota no runtime; a resposta volta pela
    /// geração da página que a pediu.
    fn fetch_window(
        &mut self,
        route: Route,
        era: u64,
        offset: u32,
        limit: u32,
        api: Arc<TidalApi>,
        cx: &mut Context<Self>,
    ) {
        let load = crate::runtime::spawn({
            let route = route.clone();
            async move { load_window(&api, &route, offset, limit).await }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| messages::SOMETHING_WRONG.text().to_string())
                .and_then(|window| window.map_err(|error| api_error_text(&error)));
            let _ = this.update(cx, |pages, cx| {
                pages.apply_window(route, era, offset, limit, result, cx)
            });
        });
        self._tasks.push(task);
    }

    /// A janela chegou: entra na lista SE a página ainda for a geração
    /// que a pediu — uma página renovada substitui a lista inteira; a
    /// janela velha nunca é reabsorvida.
    fn apply_window(
        &mut self,
        route: Route,
        era: u64,
        offset: u32,
        limit: u32,
        result: Result<model::Page<model::Track>, String>,
        cx: &mut Context<Self>,
    ) {
        // Chegou: o lugar na fila de pedidos em voo fica livre, tenha a
        // janela entrado ou não.
        self.remove_window(&route, offset, limit);
        let Some(Loadable::Ready { data, generation }) = self.pages.get_mut(&route) else {
            return; // a página caiu (despejo/saída): a janela morre com ela
        };
        if *generation != era {
            return; // geração velha: a lista foi substituída, nunca reabsorve
        }
        match result {
            Ok(window) => {
                if let Some(list) = windowed_tracks_mut(data) {
                    list.absorb(offset, window.items, window.total);
                }
            }
            Err(notice) => {
                log::warn!(
                    "a janela {offset}..{} de {} não veio: {}",
                    offset.saturating_add(limit),
                    log_key(&route),
                    notice
                );
            }
        }
        cx.notify();
    }

    /// Tira a janela da lista de pedidos em voo (chegou — aplicada ou
    /// não, o lugar fica livre para o próximo scroll).
    fn remove_window(&mut self, route: &Route, offset: u32, limit: u32) {
        if let Some(windows) = self.windows_in_flight.get_mut(route) {
            windows.retain(|&(start, len)| start != offset || len != limit);
        }
    }
}

/// Cada janela da lista já chegou? (Um vídeo pulado deixa um buraco no fim
/// da janela dele, que não conta como falta.)
pub fn all_windows_arrived(list: &WindowedList<model::Track>) -> bool {
    (0..list.total())
        .step_by(WINDOW as usize)
        .all(|offset| list.item_at(offset as usize).is_some())
}

/// A página inteira da rota: os dados de cabeçalho e a primeira janela
/// das listas (o scroll fundo pede as outras).
async fn load_page(api: &TidalApi, route: &Route) -> Result<PageData, ApiError> {
    match route {
        Route::Album(id) => {
            let (album, tracks, shelves) = tokio::join!(
                api.album(*id),
                api.album_tracks(*id, 0, WINDOW),
                api.album_page(*id),
            );
            Ok(PageData::Album(AlbumData {
                album: album?,
                tracks: windowed(tracks?),
                // O rodapé é esforço melhor: sem shelves, a página segue.
                shelves: shelves.unwrap_or_default(),
            }))
        }
        Route::AlbumCredits(id) => {
            let (album, first) = tokio::join!(api.album(*id), api.album_tracks(*id, 0, WINDOW));
            let album = album?;
            let first = first?;
            // A lista cheia das faixas (os cards precisam de todas): até
            // mil, em janelas.
            let total = first.total.min(MAX_CREDITS_TRACKS);
            let mut tracks = first.items;
            let mut offset = tracks.len() as u32;
            while offset < total {
                let page = api.album_tracks(*id, offset, WINDOW).await?;
                if page.items.is_empty() {
                    break;
                }
                offset += page.items.len() as u32;
                tracks.extend(page.items);
            }
            let (review, credits, track_credits) = tokio::join!(
                api.album_review(*id),
                api.album_credits(*id),
                album_track_credits_all(api, *id),
            );
            Ok(PageData::AlbumCredits(AlbumCreditsData {
                album,
                tracks,
                // O 404 da resenha é `None` na API; outro erro também não
                // derruba a página — a Info mostra só os créditos gerais.
                review: review.ok().flatten(),
                credits: credits.unwrap_or_default(),
                track_credits: track_credits.unwrap_or_default(),
            }))
        }
        Route::Playlist(id) => {
            let (playlist, tracks) =
                tokio::join!(api.playlist(id), api.playlist_items(id, 0, WINDOW));
            Ok(PageData::Playlist(PlaylistData {
                playlist: playlist?,
                tracks: windowed(tracks?),
            }))
        }
        Route::Artist(id) => {
            // O herói e as top tracks são o núcleo; as seções são esforço
            // melhor: o que falhar soma a seção vazia (como o cabeçalho
            // do mix), e a página segue viva.
            let (artist, top, followers, bio, albums, singles, compilations, similar, videos) = tokio::join!(
                api.artist(*id),
                api.artist_top_tracks(*id, 0, WINDOW),
                api.artist_followers(*id),
                api.artist_bio(*id),
                api.artist_albums(*id, model::ReleaseFilter::Albums, 0, ARTIST_ITEMS),
                api.artist_albums(*id, model::ReleaseFilter::EpSingles, 0, ARTIST_ITEMS),
                api.artist_albums(*id, model::ReleaseFilter::Compilations, 0, ARTIST_ITEMS),
                api.similar_artists(*id),
                api.artist_videos(*id, 0, ARTIST_ITEMS),
            );
            Ok(PageData::Artist(ArtistData {
                artist: artist?,
                top_tracks: windowed(top?),
                followers: followers.ok().flatten(),
                bio: bio.ok().flatten(),
                discography: Discography {
                    albums: albums.map(|page| page.items).unwrap_or_default(),
                    ep_singles: singles.map(|page| page.items).unwrap_or_default(),
                    compilations: compilations.map(|page| page.items).unwrap_or_default(),
                },
                similar: similar.unwrap_or_default(),
                videos: videos.map(|page| page.items).unwrap_or_default(),
            }))
        }
        Route::ArtistTopTracks(id) => {
            let (artist, top) =
                tokio::join!(api.artist(*id), api.artist_top_tracks(*id, 0, WINDOW));
            Ok(PageData::ArtistTopTracks(ArtistTopTracksData {
                artist: artist?,
                tracks: windowed(top?),
            }))
        }
        Route::Mix(id) => {
            // O cabeçalho do mix (`pages/mix`, T4) junto das faixas; se só
            // o herói falhar, as faixas seguem — o cabeçalho é esforço
            // melhor.
            let (mix, tracks) = tokio::join!(api.mix(id), api.mix_items(id, 0, WINDOW));
            Ok(PageData::Mix(MixData {
                mix: mix.ok(),
                tracks: windowed(tracks?),
            }))
        }
        Route::Home => Ok(PageData::Home(HomeData {
            shelves: api.home().await?,
        })),
        Route::Shelf { path, .. } => Ok(PageData::Shelf(ShelfData {
            shelves: api.page_shelves(path).await?,
        })),
        Route::Explore => Ok(PageData::Shelf(ShelfData {
            shelves: api.page_shelves(EXPLORE_PATH).await?,
        })),
        Route::Search { query } => Ok(PageData::Search(SearchData {
            // A consulta vazia nem sai daqui (a busca v2 devolve
            // resultados vazios sem requisição).
            results: api.search_v2(query, SEARCH_LIMIT).await?,
        })),
        Route::LikedSongs => {
            let tracks = api.favorite_tracks(0, WINDOW).await?;
            Ok(PageData::LikedSongs(LikedSongsData {
                tracks: windowed(tracks),
            }))
        }
        Route::Video(id) => Ok(PageData::Video(VideoData {
            video: api.video(*id).await?,
        })),
        Route::Feed
        | Route::Uploads
        | Route::MyActivity
        | Route::TopArtists
        | Route::Collection
        | Route::Radio(_)
        | Route::Downloads
        | Route::History
        | Route::SaveForLater
        | Route::Equalizer
        | Route::Blocked
        | Route::Settings
        | Route::Profile => unreachable!("rota sem página: o ensure_loaded não dispara"),
    }
}

/// A janela pedida da lista da rota.
async fn load_window(
    api: &TidalApi,
    route: &Route,
    offset: u32,
    limit: u32,
) -> Result<model::Page<model::Track>, ApiError> {
    match route {
        Route::Album(id) => api.album_tracks(*id, offset, limit).await,
        Route::Playlist(id) => api.playlist_items(id, offset, limit).await,
        Route::Artist(id) | Route::ArtistTopTracks(id) => {
            api.artist_top_tracks(*id, offset, limit).await
        }
        Route::Mix(id) => api.mix_items(id, offset, limit).await,
        Route::LikedSongs => api.favorite_tracks(offset, limit).await,
        _ => unreachable!("rota sem lista: o request_window não dispara"),
    }
}

/// As rotas que o armazenamento sabe carregar. A Coleção é a exceção: os
/// grids são da própria tela e as faixas vêm da página das curtidas
/// (`Route::LikedSongs`), que a tela garante carregada. A rádio (T12) tem
/// página própria, que ainda não existe.
fn has_page(route: &Route) -> bool {
    !matches!(
        route,
        Route::Feed
            | Route::Uploads
            | Route::MyActivity
            | Route::TopArtists
            | Route::Collection
            | Route::Radio(_)
            | Route::Downloads
            | Route::History
            | Route::SaveForLater
            | Route::Equalizer
            | Route::Blocked
            | Route::Settings
            | Route::Profile
    )
}

/// A chave da rota para o LOG: a rota inteira, MENOS a consulta do
/// usuário — a busca loga só o tipo (`search:*`), nunca o que o usuário
/// digitou.
fn log_key(route: &Route) -> String {
    match route {
        Route::Search { .. } => "search:*".into(),
        other => other.encode(),
    }
}

/// Os créditos por faixa do álbum, em janelas de cem, até mil (como o
/// TidalFast): o vídeo que anda junto nas listas sai na conversão.
async fn album_track_credits_all(
    api: &TidalApi,
    id: model::AlbumId,
) -> Result<Vec<model::TrackCredits>, ApiError> {
    let mut all = Vec::new();
    let mut offset = 0;
    loop {
        let page = api.album_track_credits(id, offset, WINDOW).await?;
        let total = page.total.min(MAX_CREDITS_TRACKS);
        let count = page.items.len() as u32;
        if count == 0 {
            break;
        }
        offset += count;
        all.extend(page.items);
        if offset >= total {
            break;
        }
    }
    Ok(all)
}

/// A primeira janela de uma lista como `WindowedList`.
fn windowed(page: model::Page<model::Track>) -> WindowedList<model::Track> {
    let mut list = WindowedList::new();
    list.absorb(0, page.items, page.total);
    list
}

/// A lista sem o item `index`: o que vem depois sobe uma posição.
fn without(list: &WindowedList<model::Track>, index: u32) -> WindowedList<model::Track> {
    let total = list.total().saturating_sub(1);
    let mut next = WindowedList::new();
    next.absorb(0, Vec::new(), total);
    for (&start, items) in list.windows() {
        let mut items = items.clone();
        if let Some(inside) = index.checked_sub(start)
            && (inside as usize) < items.len()
        {
            items.remove(inside as usize);
        }
        let start = if start > index { start - 1 } else { start };
        next.absorb(start, items, total);
    }
    next
}

/// A lista com `track` na posição `index`: o que estava dali em diante desce
/// uma posição.
fn with(
    list: &WindowedList<model::Track>,
    index: u32,
    track: model::Track,
) -> WindowedList<model::Track> {
    let total = list.total() + 1;
    let mut track = Some(track);
    let mut next = WindowedList::new();
    next.absorb(0, Vec::new(), total);
    for (&start, items) in list.windows() {
        let mut items = items.clone();
        let end = start + items.len() as u32;
        let start = if start <= index && index <= end {
            if let Some(track) = track.take() {
                items.insert((index - start) as usize, track);
            }
            start
        } else if start > index {
            start + 1
        } else {
            start
        };
        next.absorb(start, items, total);
    }
    if let Some(track) = track {
        next.absorb(index, vec![track], total);
    }
    next
}

/// A lista de faixas da página, se o tipo tem uma (para o scroll fundo).
fn windowed_tracks_mut(data: &mut PageData) -> Option<&mut WindowedList<model::Track>> {
    match data {
        PageData::Album(page) => Some(&mut page.tracks),
        PageData::Playlist(page) => Some(&mut page.tracks),
        PageData::Artist(page) => Some(&mut page.top_tracks),
        PageData::ArtistTopTracks(page) => Some(&mut page.tracks),
        PageData::Mix(page) => Some(&mut page.tracks),
        PageData::LikedSongs(page) => Some(&mut page.tracks),
        PageData::Home(_)
        | PageData::Shelf(_)
        | PageData::Search(_)
        | PageData::Video(_)
        | PageData::AlbumCredits(_) => None,
    }
}

/// Os tipos com capa de despejo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Playlist,
    Album,
    Artist,
    Mix,
    Shelf,
}

/// O tipo de despejo da rota; `None` = sem despejo (Home, Busca, Coleção
/// e Curtidas: uma página só — as buscas velhas caem quando a consulta
/// nova fica pronta, em [`Pages::apply_page`]).
fn bucket_of(route: &Route) -> Option<Bucket> {
    match route {
        Route::Playlist(_) => Some(Bucket::Playlist),
        Route::Album(_) | Route::AlbumCredits(_) => Some(Bucket::Album),
        Route::Artist(_) | Route::ArtistTopTracks(_) => Some(Bucket::Artist),
        Route::Mix(_) => Some(Bucket::Mix),
        Route::Shelf { .. } => Some(Bucket::Shelf),
        Route::Home
        | Route::Explore
        | Route::Search { .. }
        | Route::Collection
        | Route::LikedSongs => None,
        Route::Feed
        | Route::Uploads
        | Route::MyActivity
        | Route::TopArtists
        | Route::Radio(_)
        | Route::Video(_)
        | Route::Downloads
        | Route::History
        | Route::SaveForLater
        | Route::Equalizer
        | Route::Blocked
        | Route::Settings
        | Route::Profile => None,
    }
}

/// A capa do tipo de despejo.
fn cap_of(bucket: Bucket) -> usize {
    match bucket {
        Bucket::Playlist => MAX_PLAYLISTS,
        Bucket::Album => MAX_ALBUMS,
        Bucket::Artist => MAX_ARTISTS,
        Bucket::Mix => MAX_MIXES,
        Bucket::Shelf => MAX_SHELVES,
    }
}

/// Despeja as páginas além da capa do seu tipo, as menos usadas primeiro
/// (o carimbo de [`Pages::touch`]). Devolve as rotas despejadas — quem
/// despejou mata a geração delas (a resposta em voo não ressuscita
/// página).
fn evict_over_cap(
    pages: &mut HashMap<Route, Loadable<PageData>>,
    used: &mut HashMap<Route, u64>,
) -> Vec<Route> {
    let mut evicted = Vec::new();
    for bucket in [
        Bucket::Playlist,
        Bucket::Album,
        Bucket::Artist,
        Bucket::Mix,
        Bucket::Shelf,
    ] {
        let cap = cap_of(bucket);
        let mut routes: Vec<Route> = pages
            .keys()
            .filter(|route| bucket_of(route) == Some(bucket))
            .cloned()
            .collect();
        if routes.len() <= cap {
            continue;
        }
        // As menos usadas primeiro; a recém-aberta é sempre a mais usada.
        routes.sort_by_key(|route| used.get(route).copied().unwrap_or(0));
        for route in routes.drain(..routes.len() - cap) {
            pages.remove(&route);
            used.remove(&route);
            evicted.push(route);
        }
    }
    evicted
}
