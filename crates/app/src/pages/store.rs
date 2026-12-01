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
use tidalgpui_tidal::pages::HomeFeed;

use crate::account_cache::{AccountCache, HomeSnapshot};
use crate::error_text::api_error_text;
use crate::messages;
use crate::router::{ArtistSection, Route};
use crate::session::{AuthState, Session};

#[cfg(test)]
mod tests;

/// A página Explore na API.
const EXPLORE_PATH: &str = "pages/explore";

/// A janela pedida ao abrir cada página de lista; o scroll fundo pede as
/// outras (o `playlist_items` da API cala em 100).
const WINDOW: u32 = 100;

/// Quantas faixas e créditos por faixa a página de créditos lê, no máximo
/// (cem por página, até mil).
const MAX_CREDITS_TRACKS: u32 = 1000;

/// Quantos itens de discografia/vídeos a página do artista traz de cada
/// grupo (o teto do `artists/{id}/albums` do v1): as grades de cards não
/// são janeladas — a primeira página de cada filtro basta.
const ARTIST_ITEMS: u32 = 100;

/// Quantos resultados a busca v2 pede de cada tipo (como a página de
/// resultados do player web).
const SEARCH_LIMIT: u32 = 50;

/// Onde o "Show all" das top tracks do artista completa: o TIDAL
/// lista até 300 — a página corta o total e os itens além dele, na carga
/// e em cada janela, e o scroll fundo para aí.
pub const ARTIST_TOP_TRACKS_CAP: u32 = 300;

/// Corta a janela das top tracks no teto de 300: o total passa a no
/// máximo o teto e os itens fora dele (`offset` em diante) caem.
pub fn cap_artist_top_tracks<T>(mut window: model::Page<T>, offset: u32) -> model::Page<T> {
    window.total = window.total.min(ARTIST_TOP_TRACKS_CAP);
    let keep = ARTIST_TOP_TRACKS_CAP.saturating_sub(offset) as usize;
    window.items.truncate(keep);
    window
}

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
    ArtistSection(ArtistSectionData),
    Mix(MixData),
    Shelf(ShelfData),
    // A maior variante (480 bytes: os resultados v2): no `Box` para o
    // `large_enum_variant` não estourar o enum a cada página guardada.
    Search(Box<SearchData>),
    LikedSongs(LikedSongsData),
    /// A tela de um vídeo aberto por id (card, busca ou deep link).
    Video(VideoData),
}

/// O pedido de uma aba da Home (Seleções ou Uploads): a geração em voo
/// e o aviso da última falha (`None` sem falha — a aba ou tem dado, ou
/// está a caminho, ou falhou).
#[derive(Debug, Clone, Default, PartialEq)]
struct HomeTabState {
    era: u64,
    failed: Option<String>,
}

/// A posição do feed no par [`Pages::home_tabs`] (`None` para o Para
/// você, que não tem pedido próprio).
fn home_tab_index(feed: HomeFeed) -> Option<usize> {
    match feed {
        HomeFeed::Static => None,
        HomeFeed::Editorial => Some(0),
        HomeFeed::Uploads => Some(1),
    }
}

/// A Home: as shelves do feed — offline-first: o snapshot da conta pinta
/// a página na hora e a resposta viva vem por cima. O Para você vive em
/// `shelves`; Seleções e Uploads carregam sob demanda, quando a aba abre.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeData {
    pub shelves: Vec<model::Shelf>,
    /// As shelves da aba Seleções (`home/feed/editorial`) — `None` até a
    /// aba ser aberta.
    pub editorial: Option<Vec<model::Shelf>>,
    /// As shelves da aba Uploads (`home/feed/uploads`) — `None` até a aba
    /// ser aberta.
    pub uploads: Option<Vec<model::Shelf>>,
}

impl HomeData {
    /// As shelves guardadas da aba (`None` até a aba ser aberta).
    fn tab(&self, feed: HomeFeed) -> Option<&Vec<model::Shelf>> {
        match feed {
            HomeFeed::Static => Some(&self.shelves),
            HomeFeed::Editorial => self.editorial.as_ref(),
            HomeFeed::Uploads => self.uploads.as_ref(),
        }
    }

    /// O lugar das shelves da aba no armazenamento (`None` para o Para
    /// você, que pinta com a carga da Home).
    fn tab_mut(&mut self, feed: HomeFeed) -> Option<&mut Option<Vec<model::Shelf>>> {
        match feed {
            HomeFeed::Static => None,
            HomeFeed::Editorial => Some(&mut self.editorial),
            HomeFeed::Uploads => Some(&mut self.uploads),
        }
    }
}

impl From<HomeSnapshot> for HomeData {
    fn from(snapshot: HomeSnapshot) -> Self {
        Self {
            shelves: snapshot.shelves,
            editorial: None,
            uploads: None,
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
/// tracks (as primeiras 5 na tela; o resto é a rota
/// [`Route::ArtistTopTracks`], até 300) e as seções da página — a
/// discografia pelos TRÊS filtros do v1, os módulos de tipo (`pages/artist`:
/// playlists, ao vivo, coletâneas e aparece-em), os similares e os vídeos
/// (sem botão de tocar: vídeo é F8).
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
    /// As playlists com o artista, tiradas dos módulos da página dele
    /// (`artist_page()`); vazias quando os módulos falham — a seção some.
    pub playlists: Vec<model::Playlist>,
    /// Os lançamentos ao vivo, do módulo `ARTIST_LIVE_ALBUMS`; vazios sem
    /// o módulo — a seção some.
    pub live_albums: Vec<model::Album>,
    /// As coletâneas, do módulo `ARTIST_COMPILATIONS`; vazias sem o
    /// módulo — a seção some.
    pub module_compilations: Vec<model::Album>,
    /// Onde o artista aparece: o módulo `ARTIST_APPEARS_ON`, ou o grupo
    /// COMPILATIONS do v1 quando os módulos não trazem (o v1 não tem
    /// `APPEARS_ON`, e o COMPILATIONS dele é esta lista).
    pub appears_on: Vec<model::Album>,
    pub similar: Vec<model::Artist>,
    pub videos: Vec<model::Video>,
}

/// A discografia do artista pelos TRÊS filtros que o v1 tem: o v1 não
/// tem `APPEARS_ON` — o `COMPILATIONS` dele é a lista "Appears On". São
/// os três grupos que já vêm carregados com a página, mostrados como
/// carrosséis de tipo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Discography {
    pub albums: Vec<model::Album>,
    pub ep_singles: Vec<model::Album>,
    pub compilations: Vec<model::Album>,
}

/// A página de busca: os resultados da busca v2 — o primeiro hit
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

/// O "show all" das top tracks do artista: a lista até 300 faixas
/// ([`ARTIST_TOP_TRACKS_CAP`]), carregada por janelas.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistTopTracksData {
    pub artist: model::Artist,
    pub tracks: WindowedList<model::Track>,
}

/// Uma seção do artista em tamanho cheio: o "Ver tudo" de um
/// carrossel da página. As listas de lançamento e de vídeo são janeladas
/// (o scroll fundo pede as próximas por [`Pages::request_window`]); as de
/// playlists e similares vêm de uma vez (módulos e `similarArtists`) —
/// nelas nunca falta janela, então o fim nunca pede nada.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistSectionData {
    pub artist: model::Artist,
    pub section: ArtistSection,
    /// Os lançamentos da seção: janelados (v1) ou de uma vez (módulos).
    pub albums: WindowedList<model::Album>,
    /// Os vídeos da seção, janelados (v1).
    pub videos: WindowedList<model::Video>,
    /// As playlists da seção, de uma vez (módulos).
    pub playlists: Vec<model::Playlist>,
    /// Os similares da seção, de uma vez.
    pub artists: Vec<model::Artist>,
}

impl ArtistSectionData {
    /// Os itens de lançamento conhecidos, na ordem da lista.
    pub fn known_albums(&self) -> Vec<&model::Album> {
        (0..self.albums.total() as usize)
            .filter_map(|index| self.albums.item_at(index))
            .collect()
    }

    /// Os vídeos conhecidos, na ordem da lista.
    pub fn known_videos(&self) -> Vec<&model::Video> {
        (0..self.videos.total() as usize)
            .filter_map(|index| self.videos.item_at(index))
            .collect()
    }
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
    /// O estado do pedido de cada aba da Home (Seleções e Uploads): a
    /// geração do pedido em voo e o aviso da última falha. Cada feed
    /// grava só no seu slot — a resposta de uma aba nunca sobrescreve a
    /// outra, por isso não há era global entre elas.
    home_tabs: [HomeTabState; 2],
    /// O dono dos pedidos de aba em voo: cada invalidação (conta trocou,
    /// releu, saiu) abre uma época nova e a resposta da época velha cai,
    /// mesmo que a geração numérica coincida.
    home_tab_epoch: u64,
    /// As abas da Home com pedido em voo — a aba pedida não pede de novo
    /// até a resposta chegar.
    home_tabs_in_flight: Vec<HomeFeed>,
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
            home_tabs: Default::default(),
            home_tab_epoch: 0,
            home_tabs_in_flight: Vec::new(),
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
        // A Home relida (troca de idioma, releitura geral) derruba os
        // pedidos de aba em voo: a resposta velha não entra na nova.
        if route == &Route::Home {
            self.reset_home_tabs();
        }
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

    /// Garante as shelves de uma aba da Home (Seleções ou Uploads): o
    /// Para você já pinta com a carga da Home; as outras abas pedem UMA
    /// vez, sob demanda. Cada feed grava só no seu slot — trocar de aba
    /// não descarta a resposta da outra — e a falha fica guardada no
    /// aviso da aba (o tentar de novo pede outra vez).
    pub fn ensure_home_tab(&mut self, feed: HomeFeed, cx: &mut Context<Self>) {
        let Some(index) = home_tab_index(feed) else {
            return;
        };
        let loaded = matches!(
            self.pages.get(&Route::Home),
            Some(Loadable::Ready {
                data: PageData::Home(home),
                ..
            }) if home.tab(feed).is_some()
        );
        if loaded || self.home_tabs_in_flight.contains(&feed) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.home_tabs[index].era = self.home_tabs[index].era.wrapping_add(1);
        let era = self.home_tabs[index].era;
        let epoch = self.home_tab_epoch;
        self.home_tabs_in_flight.push(feed);
        let started = std::time::Instant::now();
        let load = crate::runtime::spawn(async move { api.home_tab(feed).await });
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| (messages::SOMETHING_WRONG.text().to_string(), false))
                .and_then(|shelves| {
                    shelves.map_err(|error| {
                        let offline = matches!(error, ApiError::Network(_) | ApiError::Offline);
                        (api_error_text(&error), offline)
                    })
                });
            let name = match feed {
                HomeFeed::Static => "static",
                HomeFeed::Editorial => "editorial",
                HomeFeed::Uploads => "uploads",
            };
            log::info!(target: "tidalgpui::perf", "home-tab {name} {} ms", started.elapsed().as_millis());
            let _ = this.update(cx, |pages, cx| {
                pages.apply_home_tab(feed, epoch, era, result, cx)
            });
        });
        self._tasks.push(task);
    }

    /// A aba da Home está com pedido em voo (a tela não pede de novo).
    pub fn home_tab_in_flight(&self, feed: HomeFeed) -> bool {
        self.home_tabs_in_flight.contains(&feed)
    }

    /// O aviso da última falha da aba da Home (`None` sem falha).
    pub fn home_tab_failed(&self, feed: HomeFeed) -> Option<String> {
        let index = home_tab_index(feed)?;
        self.home_tabs[index].failed.clone()
    }

    /// A resposta da aba da Home chegou: entra no slot do feed que a
    /// pediu, SE a época e a geração ainda forem as dele (conta trocou
    /// ou releu: a resposta velha cai). A falha guarda o aviso e avisa
    /// no log.
    fn apply_home_tab(
        &mut self,
        feed: HomeFeed,
        epoch: u64,
        era: u64,
        result: Result<Vec<model::Shelf>, (String, bool)>,
        cx: &mut Context<Self>,
    ) {
        self.home_tabs_in_flight.retain(|pending| *pending != feed);
        let Some(index) = home_tab_index(feed) else {
            return;
        };
        if self.home_tab_epoch != epoch || self.home_tabs[index].era != era {
            return;
        }
        match result {
            Ok(shelves) => {
                self.home_tabs[index].failed = None;
                if let Some(Loadable::Ready {
                    data: PageData::Home(home),
                    ..
                }) = self.pages.get_mut(&Route::Home)
                    && let Some(slot) = home.tab_mut(feed)
                {
                    *slot = Some(shelves);
                    cx.notify();
                }
            }
            Err((notice, _)) => {
                let name = match feed {
                    HomeFeed::Static => "static",
                    HomeFeed::Editorial => "editorial",
                    HomeFeed::Uploads => "uploads",
                };
                log::warn!("a aba {name} da Home não carregou: {notice}");
                self.home_tabs[index].failed = Some(notice);
                cx.notify();
            }
        }
    }

    /// Derruba o estado dos pedidos de aba da Home (conta trocou, releu
    /// ou saiu): abre uma época nova e a resposta da época velha nunca
    /// entra na nova, mesmo com a geração coincidindo.
    fn reset_home_tabs(&mut self) {
        self.home_tabs = Default::default();
        self.home_tab_epoch = self.home_tab_epoch.wrapping_add(1);
        self.home_tabs_in_flight.clear();
    }

    /// A janela da lista de lançamentos da seção, se ela é janelada
    /// O que já é conhecido não pede nada; a janela que falta é
    /// pedida UMA vez, como nas faixas.
    fn request_section_albums(
        &mut self,
        route: &Route,
        offset: u32,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
        let missing = {
            let Some(Loadable::Ready { data, .. }) = self.pages.get_mut(route) else {
                return;
            };
            let PageData::ArtistSection(page) = data else {
                return;
            };
            matches!(
                page.albums.window_at(offset, limit),
                WindowNeed::Missing(..)
            )
        };
        if !missing {
            return;
        }
        self.request_section_window(route, offset, limit, cx);
    }

    /// A janela da lista de vídeos da seção, se ela é janelada.
    fn request_section_videos(
        &mut self,
        route: &Route,
        offset: u32,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
        let missing = {
            let Some(Loadable::Ready { data, .. }) = self.pages.get_mut(route) else {
                return;
            };
            let PageData::ArtistSection(page) = data else {
                return;
            };
            matches!(
                page.videos.window_at(offset, limit),
                WindowNeed::Missing(..)
            )
        };
        if !missing {
            return;
        }
        self.request_section_window(route, offset, limit, cx);
    }

    /// Pede a janela de uma seção janelada (lançamentos ou vídeos), UMA
    /// vez por visão — o pedido em voo cobre a mesma visão pedida de novo.
    fn request_section_window(
        &mut self,
        route: &Route,
        offset: u32,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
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
        let era = match self.era_of.get(route) {
            Some(era) => *era,
            None => {
                self.remove_window(route, offset, limit);
                return;
            }
        };
        self.fetch_section_window(route.clone(), era, offset, limit, api, cx);
    }

    /// A visão `[offset, offset + limit)` da lista da página, para o
    /// scroll fundo. O que já é conhecido não pede nada; a janela que
    /// falta é pedida UMA vez — o pedido em voo cobre a mesma visão
    /// pedida de novo, e a resposta só entra na geração que a pediu.
    /// Numa seção do artista, a lista é a da seção.
    pub fn request_window(
        &mut self,
        route: &Route,
        offset: u32,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
        // As seções janeladas do artista (lançamentos e vídeos) pedem pela
        // lista da seção; as de uma vez (módulos e similares) nunca têm
        // janela faltando, então nunca pedem.
        if let Route::ArtistSection(_, section) = route {
            match section {
                ArtistSection::Albums
                | ArtistSection::SinglesEps
                | ArtistSection::Compilations
                | ArtistSection::AppearsOn
                | ArtistSection::LiveAlbums => {
                    self.request_section_albums(route, offset, limit, cx);
                    return;
                }
                ArtistSection::Videos => {
                    self.request_section_videos(route, offset, limit, cx);
                    return;
                }
                ArtistSection::Playlists | ArtistSection::Related => return,
            }
        }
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
                // As abas pedidas pela conta velha morrem aqui: a resposta
                // da conta A nunca entra na Home da conta B.
                self.reset_home_tabs();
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
                self.reset_home_tabs();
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
                // A resposta viva da Home pinta o Para você de novo: as
                // abas já carregadas (Seleções e Uploads) seguem nas
                // delas, em vez de voltarem ao vazio.
                if let PageData::Home(fresh) = &mut data
                    && let Some(Loadable::Ready {
                        data: PageData::Home(shown),
                        ..
                    }) = self.pages.get(&route)
                {
                    if fresh.editorial.is_none() {
                        fresh.editorial = shown.editorial.clone();
                    }
                    if fresh.uploads.is_none() {
                        fresh.uploads = shown.uploads.clone();
                    }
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
        let started = std::time::Instant::now();
        let load = crate::runtime::spawn({
            let route = route.clone();
            async move { load_window(&api, &route, offset, limit).await }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| messages::SOMETHING_WRONG.text().to_string())
                .and_then(|window| window.map_err(|error| api_error_text(&error)));
            log::info!(target: "tidalgpui::perf", "{} window {offset}-{limit} {} ms", log_key(&route), started.elapsed().as_millis());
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
        self.apply_section_window(
            route,
            era,
            offset,
            limit,
            result.map(WindowPage::Tracks),
            cx,
        );
    }

    /// Busca a janela de lançamentos ou vídeos da seção no runtime;
    /// a resposta volta pela geração da página que a pediu.
    fn fetch_section_window(
        &mut self,
        route: Route,
        era: u64,
        offset: u32,
        limit: u32,
        api: Arc<TidalApi>,
        cx: &mut Context<Self>,
    ) {
        let started = std::time::Instant::now();
        let load = crate::runtime::spawn({
            let route = route.clone();
            async move { load_section_window(&api, &route, offset, limit).await }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| messages::SOMETHING_WRONG.text().to_string())
                .and_then(|window| window.map_err(|error| api_error_text(&error)));
            log::info!(target: "tidalgpui::perf", "{} section-window {offset}-{limit} {} ms", log_key(&route), started.elapsed().as_millis());
            let _ = this.update(cx, |pages, cx| {
                pages.apply_section_window(route, era, offset, limit, result, cx)
            });
        });
        self._tasks.push(task);
    }

    /// A janela da seção chegou: entra na lista dela SE a página ainda for
    /// a geração que a pediu — a mesma guarda das faixas.
    fn apply_section_window(
        &mut self,
        route: Route,
        era: u64,
        offset: u32,
        limit: u32,
        result: Result<WindowPage, String>,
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
            Ok(WindowPage::Tracks(window)) => {
                let window = match &route {
                    // O "Show all" das top tracks para em 300: cada janela
                    // que chega é cortada no teto antes de entrar.
                    Route::ArtistTopTracks(_) => cap_artist_top_tracks(window, offset),
                    _ => window,
                };
                if let Some(list) = windowed_tracks_mut(data) {
                    list.absorb(offset, window.items, window.total);
                }
            }
            Ok(WindowPage::Albums(window)) => {
                if let PageData::ArtistSection(page) = data {
                    page.albums.absorb(offset, window.items, window.total);
                }
            }
            Ok(WindowPage::Videos(window)) => {
                if let PageData::ArtistSection(page) = data {
                    page.videos.absorb(offset, window.items, window.total);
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

/// Mede a carga da página: o tempo sai em `info` sob `tidalgpui::perf`
/// com a rota e os milissegundos (medir antes de otimizar).
async fn load_page(api: &TidalApi, route: &Route) -> Result<PageData, ApiError> {
    let start = std::time::Instant::now();
    let result = load_page_inner(api, route).await;
    log::info!(target: "tidalgpui::perf", "{} {} ms", log_key(route), start.elapsed().as_millis());
    result
}

/// A página inteira da rota: os dados de cabeçalho e a primeira janela
/// das listas (o scroll fundo pede as outras).
async fn load_page_inner(api: &TidalApi, route: &Route) -> Result<PageData, ApiError> {
    match route {
        Route::Album(id) => {
            let joined_at = std::time::Instant::now();
            let (album, tracks, shelves) = tokio::join!(
                api.album(*id),
                api.album_tracks(*id, 0, WINDOW),
                api.album_page(*id),
            );
            log::info!(target: "tidalgpui::perf", "{} header-join {} ms", log_key(route), joined_at.elapsed().as_millis());
            let mut album = album?;
            // O v1 omite a foto do artista em vários discos: completa com
            // a chamada de artista (o cliente já a tem); sem ela, o herói
            // desenha o círculo do placeholder.
            let photo_at = std::time::Instant::now();
            if album
                .artists
                .first()
                .is_some_and(|artist| artist.picture.is_none())
                && let Some(held) = album.artists.first().map(|artist| artist.id)
                && let Ok(artist) = api.artist(held).await
                && let Some(held) = album.artists.first_mut()
            {
                held.picture = artist.picture;
            }
            log::info!(target: "tidalgpui::perf", "{} artist-photo {} ms", log_key(route), photo_at.elapsed().as_millis());
            Ok(PageData::Album(AlbumData {
                album,
                tracks: windowed(tracks?),
                // O rodapé é esforço melhor: sem shelves, a página segue.
                shelves: shelves.unwrap_or_default(),
            }))
        }
        Route::AlbumCredits(id) => {
            let (album, first) = tokio::join!(api.album(*id), api.album_tracks(*id, 0, WINDOW));
            let mut album = album?;
            // O v1 omite a foto do artista em vários discos: completa com
            // a chamada de artista (a mesma da página do álbum); sem ela,
            // o herói desenha o círculo do placeholder.
            if album
                .artists
                .first()
                .is_some_and(|artist| artist.picture.is_none())
                && let Some(held) = album.artists.first().map(|artist| artist.id)
                && let Ok(artist) = api.artist(held).await
                && let Some(held) = album.artists.first_mut()
            {
                held.picture = artist.picture;
            }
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
            // do mix), e a página segue viva. Os módulos (`pages/artist`)
            // dão as playlists e os tipos de lançamento.
            let (
                artist,
                top,
                followers,
                bio,
                albums,
                singles,
                compilations,
                similar,
                videos,
                modules,
            ) = tokio::join!(
                api.artist(*id),
                api.artist_top_tracks(*id, 0, WINDOW),
                api.artist_followers(*id),
                api.artist_bio(*id),
                api.artist_albums(*id, model::ReleaseFilter::Albums, 0, ARTIST_ITEMS),
                api.artist_albums(*id, model::ReleaseFilter::EpSingles, 0, ARTIST_ITEMS),
                api.artist_albums(*id, model::ReleaseFilter::Compilations, 0, ARTIST_ITEMS),
                api.similar_artists(*id),
                api.artist_videos(*id, 0, ARTIST_ITEMS),
                api.artist_page(*id),
            );
            let v1_compilations: Vec<model::Album> =
                compilations.map(|page| page.items).unwrap_or_default();
            let (playlists, live_albums, module_compilations, mut appears_on) =
                split_artist_modules(&modules.unwrap_or_default());
            if appears_on.is_empty() {
                // Sem o módulo, o aparece-em é o grupo COMPILATIONS do v1
                // (o v1 não tem `APPEARS_ON`).
                appears_on = v1_compilations.clone();
            }
            Ok(PageData::Artist(ArtistData {
                artist: artist?,
                top_tracks: windowed(top?),
                followers: followers.ok().flatten(),
                bio: bio.ok().flatten(),
                discography: Discography {
                    albums: albums.map(|page| page.items).unwrap_or_default(),
                    ep_singles: singles.map(|page| page.items).unwrap_or_default(),
                    compilations: v1_compilations,
                },
                playlists,
                live_albums,
                module_compilations,
                appears_on,
                similar: similar.unwrap_or_default(),
                videos: videos.map(|page| page.items).unwrap_or_default(),
            }))
        }
        Route::ArtistTopTracks(id) => {
            let (artist, top) =
                tokio::join!(api.artist(*id), api.artist_top_tracks(*id, 0, WINDOW));
            Ok(PageData::ArtistTopTracks(ArtistTopTracksData {
                artist: artist?,
                tracks: windowed(cap_artist_top_tracks(top?, 0)),
            }))
        }
        Route::ArtistSection(id, section) => load_artist_section(api, *id, *section).await,
        Route::Mix(id) => {
            // O cabeçalho do mix (`pages/mix`) junto das faixas; se só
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
            editorial: None,
            uploads: None,
        })),
        Route::Shelf { path, .. } => Ok(PageData::Shelf(ShelfData {
            shelves: api.page_shelves(path).await?,
        })),
        Route::Explore => Ok(PageData::Shelf(ShelfData {
            shelves: api.page_shelves(EXPLORE_PATH).await?,
        })),
        Route::Search { query } => Ok(PageData::Search(Box::new(SearchData {
            // A consulta vazia nem sai daqui (a busca v2 devolve
            // resultados vazios sem requisição).
            results: api.search_v2(query, SEARCH_LIMIT).await?,
        }))),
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

/// A janela pedida de uma seção janelada do artista: lançamentos no
/// v1 (o ao vivo de módulos nunca falta) ou vídeos no v1.
async fn load_section_window(
    api: &TidalApi,
    route: &Route,
    offset: u32,
    limit: u32,
) -> Result<WindowPage, ApiError> {
    let Route::ArtistSection(id, section) = route else {
        unreachable!("rota sem seção: o request_section_window não dispara");
    };
    match section {
        ArtistSection::Videos => Ok(WindowPage::Videos(
            api.artist_videos(*id, offset, limit).await?,
        )),
        ArtistSection::Albums
        | ArtistSection::SinglesEps
        | ArtistSection::Compilations
        | ArtistSection::AppearsOn
        | ArtistSection::LiveAlbums => Ok(WindowPage::Albums(
            api.artist_albums(*id, section_filter(*section), offset, limit)
                .await?,
        )),
        ArtistSection::Playlists | ArtistSection::Related => {
            unreachable!("seção de uma vez: o request_window não dispara")
        }
    }
}

/// A janela que chega numa seção: lançamentos ou vídeos (as faixas seguem
/// no caminho delas).
enum WindowPage {
    Tracks(model::Page<model::Track>),
    Albums(model::Page<model::Album>),
    Videos(model::Page<model::Video>),
}

/// As rotas que o armazenamento sabe carregar. A Coleção é a exceção: os
/// grids são da própria tela e as faixas vêm da página das curtidas
/// (`Route::LikedSongs`), que a tela garante carregada. A rádio tem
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

/// Os créditos por faixa do álbum, em janelas de cem, até mil:
/// o vídeo que anda junto nas listas sai na conversão.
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
    windowed_list(page)
}

/// A primeira janela de qualquer lista como `WindowedList` (os lançamentos
/// e os vídeos das seções do artista janelam como as faixas).
fn windowed_list<T>(page: model::Page<T>) -> WindowedList<T> {
    let mut list = WindowedList::new();
    list.absorb(0, page.items, page.total);
    list
}

/// Uma seção do artista em tamanho cheio: o herói com a seção, e a
/// lista dela — janelada no v1 (lançamentos e vídeos) ou de uma vez
/// (módulos e similares). O `ARTIST_*` que separa os tipos mora no `more`
/// do módulo ([`artist_module_key`]).
async fn load_artist_section(
    api: &TidalApi,
    id: model::ArtistId,
    section: ArtistSection,
) -> Result<PageData, ApiError> {
    let artist = api.artist(id).await?;
    let mut data = ArtistSectionData {
        artist,
        section,
        albums: WindowedList::new(),
        videos: WindowedList::new(),
        playlists: Vec::new(),
        artists: Vec::new(),
    };
    match section {
        ArtistSection::Albums
        | ArtistSection::SinglesEps
        | ArtistSection::Compilations
        | ArtistSection::AppearsOn => {
            let page = api
                .artist_albums(id, section_filter(section), 0, WINDOW)
                .await?;
            data.albums = windowed_list(page);
        }
        ArtistSection::LiveAlbums => {
            // O ao vivo só existe nos módulos (o v1 não tem filtro para
            // ele): a lista vem de uma vez, sem paginação.
            let modules = api.artist_page(id).await.unwrap_or_default();
            let (_, live, _, _) = split_artist_modules(&modules);
            let total = live.len() as u32;
            data.albums.absorb(0, live, total);
        }
        ArtistSection::Videos => {
            let page = api.artist_videos(id, 0, WINDOW).await?;
            data.videos = windowed_list(page);
        }
        ArtistSection::Playlists => {
            let modules = api.artist_page(id).await.unwrap_or_default();
            let (playlists, _, _, _) = split_artist_modules(&modules);
            data.playlists = playlists;
        }
        ArtistSection::Related => {
            data.artists = api.similar_artists(id).await.unwrap_or_default();
        }
    }
    Ok(PageData::ArtistSection(data))
}

/// O filtro do v1 que alimenta a seção de lançamentos: o ao vivo
/// não tem filtro (vem dos módulos) e o aparece-em lê o COMPILATIONS
/// (o v1 não tem `APPEARS_ON`).
fn section_filter(section: ArtistSection) -> model::ReleaseFilter {
    match section {
        ArtistSection::Albums | ArtistSection::LiveAlbums => model::ReleaseFilter::Albums,
        ArtistSection::SinglesEps => model::ReleaseFilter::EpSingles,
        ArtistSection::Compilations | ArtistSection::AppearsOn => {
            model::ReleaseFilter::Compilations
        }
        ArtistSection::Playlists | ArtistSection::Videos | ArtistSection::Related => {
            unreachable!("a seção não é de lançamentos")
        }
    }
}

/// A chave do módulo da página do artista (`v2/artist/CHAVE/view-all?...`),
/// tirada do `more` da shelf — é ela que separa os tipos de lançamento:
/// ao vivo, coletâneas e aparece-em moram em módulos próprios. Sem
/// `more` conhecido, o módulo não classifica nada.
fn artist_module_key(shelf: &model::Shelf) -> Option<&str> {
    let more = shelf.more.as_deref()?;
    let rest = more.strip_prefix("v2/artist/")?;
    Some(rest.split(['/', '?']).next().unwrap_or(rest))
}

/// As seções de tipo dos módulos da página do artista: as playlists
/// (os itens de playlist de qualquer módulo, sem repetir), o ao vivo, as
/// coletâneas e o aparece-em (cada um no seu módulo `ARTIST_*`). Módulo sem
/// chave conhecida não entra em nada.
fn split_artist_modules(
    shelves: &[model::Shelf],
) -> (
    Vec<model::Playlist>,
    Vec<model::Album>,
    Vec<model::Album>,
    Vec<model::Album>,
) {
    let mut playlists: Vec<model::Playlist> = Vec::new();
    let mut live: Vec<model::Album> = Vec::new();
    let mut compilations: Vec<model::Album> = Vec::new();
    let mut appears_on: Vec<model::Album> = Vec::new();
    for shelf in shelves {
        for card in &shelf.items {
            if let model::ShelfItem::Playlist(playlist) = &card.item
                && !playlists.iter().any(|known| known.id == playlist.id)
            {
                playlists.push(playlist.clone());
            }
        }
        let target = match artist_module_key(shelf) {
            Some("ARTIST_LIVE_ALBUMS") => &mut live,
            Some("ARTIST_COMPILATIONS") => &mut compilations,
            Some("ARTIST_APPEARS_ON") => &mut appears_on,
            _ => continue,
        };
        for card in &shelf.items {
            if let model::ShelfItem::Album(album) = &card.item {
                target.push(album.clone());
            }
        }
    }
    (playlists, live, compilations, appears_on)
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

/// A lista de faixas da página, se o tipo tem uma (para o scroll fundo;
/// as seções do artista janelam lançamentos e vídeos pelo caminho delas).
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
        | PageData::AlbumCredits(_)
        | PageData::ArtistSection(_) => None,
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
        Route::Artist(_) | Route::ArtistTopTracks(_) | Route::ArtistSection(_, _) => {
            Some(Bucket::Artist)
        }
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
