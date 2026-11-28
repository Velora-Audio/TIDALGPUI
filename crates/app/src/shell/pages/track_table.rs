//! A tabela de faixas compartilhada (T11): a mesma tabela serve a página
//! de álbum, a de playlist, as recomendações no fim da playlist e as
//! seções finais da Home (forma compacta).
//!
//! Colunas: # (ou capa, nos itens de playlist/seções da Home), título com
//! a tag explícita, artista (cada nome abre a rota do artista), duração
//! m:ss e o menu `…` (Play, Go to album, Go to artist, Copy link). O ícone
//! de tocando marca a faixa em curso (`Player`).
//!
//! **Tocar da página**: duplo clique (ou Play no menu) chama
//! [`TrackTable::play_from`], que entrega ao `Player::play_context` o
//! CONTEXTO real da rota (`tidal:album/playlist/artist/mix`) e os ids
//! carregados: a linha clicada começa na hora e o resto do contexto chega
//! por `Place` (queue.md §21-44). O botão Play da página chama
//! [`TrackTable::play_all`] (o começo do contexto). Uma faixa morta pula
//! com aviso no player; a página não trava. As janelas que chegam depois
//! juntam à fila por `Player::extend_context`.
//!
//! **Scroll fundo**: no layout [`TableLayout::Virtual`] a tabela é uma
//! [`page_list`](super::page_list) sobre a lista janelada ([`WindowedList`])
//! da rota no [`Pages`], rolando junto com a página; a cada quadro o trecho à
//! vista (mais um bloco à frente) chama
//! [`TrackTable::request_windows_for_range`], que repassa a
//! [`Pages::request_window`] — o store garante que cada janela sai UMA
//! vez e a resposta só entra na geração que a pediu. Linhas de janelas
//! ainda desconhecidas renderizam como placeholder da mesma altura.

use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::base::{InteractiveElementExt, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    WeakEntity, Window, div, px,
};
use tidalgpui_model as model;
use tidalgpui_model::WindowedList;

use super::cards::cover_image;
use super::page_list::page_list;
use crate::favorites;
use crate::pages::store::{Loadable, PageData, Pages};
use crate::player::{PlayContext, Player, PlayerState, StartAt};
use crate::router::{Route, Router};
use crate::shell::{icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

/// A altura da linha da tabela.
const ROW_HEIGHT: f32 = 48.0;
/// A janela pedida ao `Pages` por faixa de rolagem (o `WINDOW` do store:
/// é o que a API pagina por vez).
const WINDOW: u32 = 100;
/// Quantas linhas além do fim da visão visível o scroll já pede (um bloco
/// à frente — a janela seguinte começa a carregar antes de aparecer).
const PREFETCH_ROWS: u32 = 100;
/// A capa da 1ª coluna nos itens de playlist e nas seções da Home.
const ROW_COVER: f32 = 32.0;
/// A largura da coluna do artista.
const ARTIST_COL: f32 = 240.0;

/// Como a tabela se apresenta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableLayout {
    /// Virtualizada, rolando com a página (álbum, playlist, listas
    /// longas): só o trecho à vista é montado e o scroll fundo pede as
    /// janelas.
    Virtual,
    /// Linhas simples no fluxo da página (seções compactas da Home,
    /// recomendações): a lista é curta e a página rola como um todo.
    Compact,
}

/// De onde vêm as faixas da tabela.
#[derive(Debug, Clone, PartialEq)]
pub enum TableSource {
    /// A lista da rota corrente no roteador (álbum/playlist/mix): janelada
    /// no [`Pages`], com scroll fundo.
    CurrentRoute,
    /// A lista de uma rota fixa (as curtidas da conta: a tabela de
    /// "Liked Songs" e a seção de faixas da Coleção): janelada no
    /// [`Pages`] como a corrente, sem seguir a navegação.
    Route(Route),
    /// Uma lista própria, entregue por [`TrackTable::set_owned`] (seções da
    /// Home, recomendações da playlist, resultados da busca): sem janelas.
    Owned,
}

/// A configuração de uma tabela.
#[derive(Debug, Clone, Copy)]
pub struct TableConfig {
    /// O prefixo dos ids de teste dos elementos (ex.: `"album"` →
    /// `album-row-0`).
    pub prefix: &'static str,
    pub layout: TableLayout,
    /// A 1ª coluna mostra a capa (itens de playlist, seções da Home) em
    /// vez do número.
    pub covers: bool,
    /// O menu `…` traz "Go to album" (contexto de playlist/Home — na
    /// página de álbum as linhas já são o álbum).
    pub album_links: bool,
    /// Quantas linhas a tabela mostra no máximo (as 10 primeiras das top
    /// tracks do artista); `None` = a lista inteira.
    pub row_cap: Option<u32>,
}

/// (queue.md §21-44) A página que está tocando e quantas faixas do início
/// já foram entregues ao player: as janelas que chegarem depois entram na
/// fila por `Player::extend_context`.
#[derive(Clone, Debug)]
struct ContextFeed {
    route: Route,
    fed: usize,
}

/// A tabela de faixas compartilhada.
pub struct TrackTable {
    pages: Entity<Pages>,
    player: Entity<Player>,
    router: Entity<Router>,
    source: TableSource,
    config: TableConfig,
    /// A lista própria (fonte [`TableSource::Owned`]).
    owned: Option<Vec<model::Track>>,
    /// O contexto desta tabela que está tocando (o feed das páginas).
    feed: Option<ContextFeed>,
    /// O foco do coração de cada linha já desenhada: com ele (ou o
    /// ponteiro, ou o menu aberto) o coração aparece.
    heart_focus: HashMap<usize, FocusHandle>,
    /// A linha com o menu `…` aberto.
    menu_open: Option<usize>,
    handle: WeakEntity<Self>,
    _pages: Subscription,
    _player: Subscription,
    _router: Subscription,
    _favorites: Option<Subscription>,
}

impl TrackTable {
    pub fn new(
        pages: Entity<Pages>,
        player: Entity<Player>,
        router: Entity<Router>,
        source: TableSource,
        config: TableConfig,
        cx: &mut Context<Self>,
    ) -> Self {
        let _pages = cx.observe(&pages, |table, _, cx| {
            table.feed_late_windows(cx);
            cx.notify();
        });
        let _player = cx.observe(&player, |_, _, cx| cx.notify());
        let _router = cx.observe(&router, |table, _, cx| {
            // O menu que a navegação desmontou não avisa que fechou.
            table.menu_open = None;
            cx.notify();
        });
        Self {
            pages,
            player,
            router,
            source,
            config,
            owned: None,
            feed: None,
            heart_focus: HashMap::new(),
            menu_open: None,
            handle: cx.weak_entity(),
            _pages,
            _player,
            _router,
            _favorites: favorites::observe(cx),
        }
    }

    /// Entrega a lista própria (seções da Home, recomendações): a tabela
    /// re-renderiza com as faixas dadas.
    pub fn set_owned(&mut self, tracks: Vec<model::Track>, cx: &mut Context<Self>) {
        self.owned = Some(tracks);
        cx.notify();
    }

    /// As faixas próprias da tabela (os testes das seções conferem por
    /// aqui o que cada conta carregou).
    #[cfg(test)]
    pub(crate) fn owned(&self) -> &[model::Track] {
        self.owned.as_deref().unwrap_or(&[])
    }

    /// A rota cuja lista a tabela mostra (fontes de rota).
    fn route(&self, cx: &App) -> Option<Route> {
        match &self.source {
            TableSource::CurrentRoute => Some(self.router.read(cx).current().clone()),
            TableSource::Route(route) => Some(route.clone()),
            TableSource::Owned => None,
        }
    }

    /// Aplica `f` à lista janelada da rota, se a página já está pronta.
    fn with_list<R>(
        &self,
        cx: &App,
        f: impl FnOnce(&WindowedList<model::Track>) -> R,
    ) -> Option<R> {
        let route = self.route(cx)?;
        let pages = self.pages.read(cx);
        let Some(Loadable::Ready { data, .. }) = pages.page(&route) else {
            return None;
        };
        let list = match data {
            PageData::Album(page) => &page.tracks,
            PageData::Playlist(page) => &page.tracks,
            PageData::Artist(page) => &page.top_tracks,
            PageData::ArtistTopTracks(page) => &page.tracks,
            PageData::Mix(page) => &page.tracks,
            PageData::LikedSongs(page) => &page.tracks,
            PageData::Home(_) | PageData::Shelf(_) | PageData::Search(_) => return None,
        };
        Some(f(list))
    }

    /// O total de linhas da tabela (0 enquanto não há lista).
    pub fn len(&self, cx: &App) -> usize {
        self.total(cx)
    }

    /// O total de linhas da tabela (o teto de linhas, quando há).
    fn total(&self, cx: &App) -> usize {
        let total = match self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| list.total() as usize)
                .unwrap_or(0),
            TableSource::Owned => self.owned.as_ref().map_or(0, Vec::len),
        };
        self.config
            .row_cap
            .map_or(total, |cap| total.min(cap as usize))
    }

    /// A faixa no índice, ou `None` (janela ainda desconhecida).
    fn track_at(&self, index: usize, cx: &App) -> Option<model::Track> {
        match self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| list.item_at(index).cloned())
                .flatten(),
            TableSource::Owned => self.owned.as_ref()?.get(index).cloned(),
        }
    }

    /// Os ids carregados a partir de `index` até o fim do que está
    /// carregado (a primeira janela desconhecida para a fila).
    fn loaded_ids_from(&self, index: usize, cx: &App) -> Vec<model::TrackId> {
        match self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| {
                    let mut ids = Vec::new();
                    let mut current = index;
                    while let Some(track) = list.item_at(current) {
                        ids.push(track.id);
                        current += 1;
                    }
                    ids
                })
                .unwrap_or_default(),
            TableSource::Owned => self
                .owned
                .as_ref()
                .map(|tracks| tracks.iter().skip(index).map(|track| track.id).collect())
                .unwrap_or_default(),
        }
    }

    /// Toca o contexto da página desde o começo (o botão Play): o
    /// `Player::play_context` recebe a família real da rota e os ids
    /// carregados. A primeira faixa começa na hora; o resto do contexto
    /// chega por `Place` (§21-44). A janela em voo não entra — as que
    /// chegarem depois juntam por `extend_context` (`feed`).
    pub fn play_all(&mut self, cx: &mut Context<Self>) {
        self.play_from_at(StartAt::Beginning, cx);
    }

    /// Toca a partir da linha `index`: a ocorrência clicada começa na
    /// hora com o contexto real da página (os ids carregados do começo ao
    /// fim do que está carregado). Uma faixa morta pula com aviso no
    /// player (Review Focus 1); a página segue viva.
    ///
    /// (regra 14) A linha cinza (explícita/IA barrada pelos filtros) não
    /// toca no duplo clique nem no Play do menu: o pedido não sai.
    pub fn play_from(&mut self, index: usize, cx: &mut Context<Self>) {
        if self
            .track_at(index, cx)
            .is_some_and(|track| self.player.read(cx).row_greyed(&track))
        {
            return;
        }
        self.play_from_at(StartAt::Index(index), cx);
    }

    /// O play de verdade: o contexto da rota + os ids carregados.
    fn play_from_at(&mut self, start: StartAt, cx: &mut Context<Self>) {
        let ids = self.loaded_ids_from(0, cx);
        if ids.is_empty() {
            return;
        }
        // Uma lista janelada tem buracos possíveis no meio; a linha
        // clicada além do primeiro buraco não se traduz num `Index` da
        // lista carregada. O caso normal (prefixo 0..N carregado) vale;
        // no buraco, começa na primeira faixa carregada da linha.
        let start = match start {
            StartAt::Index(index) if index < ids.len() => StartAt::Index(index),
            StartAt::Index(index) => {
                let tail = self.loaded_ids_from(index, cx);
                if tail.is_empty() {
                    return;
                }
                // `ids` parcial não serve de contexto; o prefixo conhecido
                // fica de fora e o contexto começa na linha carregada.
                let (context, name) = self.play_context_for(cx);
                return self.play_context_with(context, name, &tail, StartAt::Beginning, cx);
            }
            StartAt::Beginning => StartAt::Beginning,
        };
        let (context, name) = self.play_context_for(cx);
        self.play_context_with(context, name, &ids, start, cx);
    }

    fn play_context_with(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        ids: &[model::TrackId],
        start: StartAt,
        cx: &mut Context<Self>,
    ) {
        let fed = ids.len();
        self.player.update(cx, |player, cx| {
            player.play_context(context, name, ids, start, cx)
        });
        self.feed = self.route(cx).map(|route| ContextFeed { route, fed });
    }

    /// O contexto real da rota corrente (álbum, playlist, artista, mix);
    /// listas sem página (Home, busca, rádio, Liked Songs) ficam `List`.
    /// O nome humano vem dos dados já carregados da página.
    fn play_context_for(&self, cx: &App) -> (PlayContext, Option<String>) {
        let Some(route) = self.route(cx) else {
            return (PlayContext::List, None);
        };
        let context = match &route {
            Route::Album(id) => PlayContext::Album(*id),
            Route::Playlist(id) => PlayContext::Playlist(id.clone()),
            Route::Artist(id) | Route::ArtistTopTracks(id) => PlayContext::Artist(*id),
            Route::Mix(id) => PlayContext::Mix(id.clone()),
            _ => PlayContext::List,
        };
        let name = {
            let pages = self.pages.read(cx);
            match pages.page(&route) {
                Some(Loadable::Ready { data, .. }) => match data {
                    PageData::Album(page) => Some(page.album.title.clone()),
                    PageData::Playlist(page) => Some(page.playlist.title.clone()),
                    PageData::Artist(page) => Some(page.artist.name.clone()),
                    PageData::ArtistTopTracks(page) => Some(page.artist.name.clone()),
                    PageData::Mix(page) => page.mix.as_ref().map(|mix| mix.title.clone()),
                    _ => None,
                },
                _ => None,
            }
        }
        .or_else(|| match route {
            Route::LikedSongs => Some("Liked Songs".into()),
            _ => None,
        });
        (context, name)
    }

    /// As janelas que chegaram depois do play: os ids novos (prefixo
    /// carregado além do que o player já recebeu) vão para
    /// `Player::extend_context`. A rota trocou durante o play? O feed morre
    /// (o contexto é outro).
    fn feed_late_windows(&mut self, cx: &mut Context<Self>) {
        let Some(feed) = self.feed.clone() else {
            return;
        };
        if self.route(cx).as_ref() != Some(&feed.route) {
            self.feed = None;
            return;
        }
        let ids = self.loaded_ids_from(0, cx);
        if ids.len() < feed.fed {
            // a página recarregou/mudou: o feed antigo não vale mais
            self.feed = None;
            return;
        }
        if ids.len() == feed.fed {
            return;
        }
        let fresh = ids[feed.fed..].to_vec();
        self.feed = Some(ContextFeed {
            route: feed.route,
            fed: ids.len(),
        });
        self.player
            .update(cx, |player, cx| player.extend_context(&fresh, cx));
    }

    /// Pede ao [`Pages`] as janelas que cobrem `[range.start, range.end +
    /// PREFETCH_ROWS)`: é o que o scroll fundo da tabela chama a cada
    /// quadro (no teste, o scroll é simulado chamando isto direto). O
    /// store garante que cada janela sai UMA vez — o pedido em voo cobre
    /// as visões repetidas — e sem pular itens.
    pub fn request_windows_for_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(route) = self.route(cx) else {
            return;
        };
        let total = self.total(cx) as u32;
        if total == 0 {
            return;
        }
        let start = u32::try_from(range.start).unwrap_or(u32::MAX);
        let end = u32::try_from(range.end)
            .unwrap_or(u32::MAX)
            .saturating_add(PREFETCH_ROWS)
            .min(total);
        let mut offset = start / WINDOW * WINDOW;
        while offset < end {
            let limit = WINDOW.min(total - offset);
            self.pages.update(cx, |pages, cx| {
                pages.request_window(&route, offset, limit, cx)
            });
            offset += WINDOW;
        }
    }

    /// Uma linha da tabela.
    fn row(
        &mut self,
        index: usize,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = self.config.prefix;
        let id = format!("{prefix}-row-{index}");
        let Some(track) = self.track_at(index, cx) else {
            // A janela ainda não é conhecida: placeholder da mesma altura.
            return div()
                .id(id)
                .test_support()
                .w_full()
                .h(px(ROW_HEIGHT))
                .into_any_element();
        };
        let playing = matches!(
            self.player.read(cx).state(),
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } if *id == track.id
        );
        // (regra 14) Faixa barrada pelos filtros de conteúdo: a linha fica
        // cinza (como o `tableRowIsDisabled` do TIDAL) e não toca.
        let greyed = self.player.read(cx).row_greyed(&track);
        let table = self
            .handle
            .upgrade()
            .expect("a tabela vive enquanto a página");
        // O grupo do hover: o coração aparece com o ponteiro na linha.
        let group = SharedString::from(id.clone());
        let mut row = h_flex()
            .id(id.clone())
            .group(group.clone())
            // Duplo clique toca DA LINHA: play_ids com os ids carregados
            // dela ao fim do carregado (ver play_from). Antes do
            // `test_support()` (o `Observed` não é stateful).
            .on_double_click(move |_, _, cx| table.update(cx, |this, cx| this.play_from(index, cx)))
            .test_support()
            .w_full()
            .h(px(ROW_HEIGHT))
            .items_center()
            .px(px(space::SCALE[2]))
            .gap(px(space::SCALE[4]))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30));
        if greyed {
            row = row.opacity(0.5);
        }
        // 1ª coluna: capa (playlist/Home) ou o número — e o ícone de tocando.
        if self.config.covers {
            let cover = track
                .album
                .as_ref()
                .and_then(|album| album.cover.as_ref())
                .map(|image| image.url(80, 80));
            row = row.child(cover_image(&cover, ROW_COVER, false, tidal));
        } else {
            row = row.child(div().w(px(32.0)).flex_shrink_0().child(if playing {
                icon("audio-lines", 16.0)
                    .text_color(tidal.accent)
                    .into_any_element()
            } else {
                with_text_style(
                    div().child(format!("{}", index + 1)),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_30)
                .into_any_element()
            }));
        }
        // Título (com a versão) + a tag explícita.
        let mut title = track.title.clone();
        if let Some(version) = &track.version {
            title.push_str(&format!(" {version}"));
        }
        let mut title_cell = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(space::SCALE[2]))
            .child(
                with_text_style(div().child(title), typography::BODY)
                    .text_color(if playing { tidal.accent } else { tidal.text_10 })
                    .overflow_hidden()
                    .text_ellipsis(),
            );
        if track.explicit {
            title_cell = title_cell.child(icon("square-e", 12.0).text_color(tidal.text_30));
        }
        row = row.child(title_cell);
        // Artista(s): cada nome abre a rota do artista.
        let artists = track.artists.clone();
        let mut artist_cell = h_flex()
            .w(px(ARTIST_COL))
            .flex_shrink_0()
            .items_center()
            .gap(px(space::SCALE[1]))
            .overflow_hidden();
        for (position, artist) in artists.iter().enumerate() {
            if position > 0 {
                artist_cell = artist_cell.child(
                    with_text_style(div().child(", "), typography::PARAGRAPH_10)
                        .text_color(tidal.text_30),
                );
            }
            let router = self.router.clone();
            let route = Route::Artist(artist.id);
            artist_cell = artist_cell.child(
                with_text_style(
                    div()
                        .id(format!("{prefix}-row-{index}-artist-{position}"))
                        .child(artist.name.clone()),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_20)
                .cursor_pointer()
                .hover(|style| style.text_color(tidal.text_10))
                .overflow_hidden()
                .text_ellipsis()
                .on_click(move |_, _, cx| {
                    router.update(cx, |router, cx| router.open(route.clone(), cx))
                }),
            );
        }
        row = row.child(artist_cell);
        row = row.child(self.row_heart(&id, index, &track, group, tidal, window, cx));
        // Duração, à direita.
        row = row.child(
            h_flex().w(px(56.0)).flex_shrink_0().justify_end().child(
                with_text_style(
                    div().child(format_duration(track.duration_secs)),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_30),
            ),
        );
        // O menu `…` da linha.
        row = row.child(self.row_menu(&id, index, &track, tidal));
        row.into_any_element()
    }

    /// O coração da linha: curte e descurte a faixa; aparece com o
    /// ponteiro na linha, com o menu dela aberto ou com o foco.
    #[allow(clippy::too_many_arguments)]
    fn row_heart(
        &mut self,
        row_id: &str,
        index: usize,
        track: &model::Track,
        group: SharedString,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = model::FavoriteItem::Track(track.id);
        let liked = like::is_liked(&item, cx);
        let focus = self
            .heart_focus
            .entry(index)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let shown = self.menu_open == Some(index) || focus.contains_focused(window, cx);
        let id = format!("{row_id}-like");
        let button = Button::new(SharedString::from(id.clone()))
            .ghost()
            .tooltip(like::heart_hint(liked))
            .icon(like::heart_icon(liked, 16.0).text_color(if liked {
                tidal.text_10
            } else {
                tidal.text_30
            }))
            .h(px(28.0))
            .w(px(28.0))
            .p_0()
            .rounded_full()
            .on_click(move |_, _, cx| {
                // O duplo clique da linha toca; o do coração, não.
                cx.stop_propagation();
                like::toggle(item.clone(), cx);
            });
        like::labelled(id, like::heart_hint(liked), button)
            .track_focus(&focus)
            .flex_shrink_0()
            .opacity(if shown { 1.0 } else { 0.0 })
            .group_hover(group, |style| style.opacity(1.0))
            .into_any_element()
    }

    /// O menu `…` da linha: Play (da linha), Go to album (no contexto de
    /// playlist/Home), Go to artist e Copy link
    /// (`tidal.com/browse/track/<id>`, via clipboard do gpui).
    fn row_menu(
        &mut self,
        row_id: &str,
        index: usize,
        track: &model::Track,
        tidal: &Palette,
    ) -> AnyElement {
        let menu_id = format!("{row_id}-menu");
        let table = self
            .handle
            .upgrade()
            .expect("a tabela vive enquanto a página");
        let router = self.router.clone();
        let album_route = if self.config.album_links {
            track.album.as_ref().map(|album| Route::Album(album.id))
        } else {
            None
        };
        let artist_route = track.artists.first().map(|artist| Route::Artist(artist.id));
        let track_id = track.id;
        let owner = table.clone();
        Popover::new(menu_id.clone())
            .on_open_change(move |open, _, cx| {
                let open = *open;
                owner.update(cx, |this, cx| {
                    this.menu_open = open.then_some(index);
                    cx.notify();
                });
            })
            .trigger(
                Button::new(format!("{menu_id}-button"))
                    .ghost()
                    .icon(
                        Icon::new(IconName::Ellipsis)
                            .with_size(px(16.0))
                            .text_color(tidal.text_30),
                    )
                    .h(px(28.0))
                    .w(px(28.0))
                    .p_0()
                    .rounded_full(),
            )
            .content(move |_, _, _cx| {
                let mut column = v_flex().w(px(200.0));
                // Play: toca da linha (os ids carregados dela ao fim).
                column = column.child(
                    Button::new(format!("{menu_id}-play"))
                        .ghost()
                        .label("Play")
                        .w_full()
                        .on_click({
                            let table = table.clone();
                            move |_, _, cx| table.update(cx, |this, cx| this.play_from(index, cx))
                        }),
                );
                if let Some(route) = album_route.clone() {
                    column = column.child(
                        Button::new(format!("{menu_id}-album"))
                            .ghost()
                            .label("Go to album")
                            .w_full()
                            .on_click({
                                let router = router.clone();
                                move |_, _, cx| {
                                    router.update(cx, |router, cx| router.open(route.clone(), cx))
                                }
                            }),
                    );
                }
                if let Some(route) = artist_route.clone() {
                    column = column.child(
                        Button::new(format!("{menu_id}-artist"))
                            .ghost()
                            .label("Go to artist")
                            .w_full()
                            .on_click({
                                let router = router.clone();
                                move |_, _, cx| {
                                    router.update(cx, |router, cx| router.open(route.clone(), cx))
                                }
                            }),
                    );
                }
                column = column.child(
                    Button::new(format!("{menu_id}-copy"))
                        .ghost()
                        .label("Copy link")
                        .w_full()
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                "https://tidal.com/browse/track/{}",
                                track_id.0
                            )));
                        }),
                );
                column
            })
            .into_any_element()
    }
}

impl Render for TrackTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let total = self.total(cx);
        match self.config.layout {
            TableLayout::Virtual => {
                let view = self
                    .handle
                    .upgrade()
                    .expect("a tabela vive enquanto a página");
                page_list(
                    format!("{}-table", self.config.prefix),
                    total,
                    px(ROW_HEIGHT),
                    move |range, window, cx| {
                        view.update(cx, |this, cx| {
                            // O scroll fundo: o trecho à vista (mais o
                            // prefetch) vira pedidos de janela no `Pages`.
                            this.request_windows_for_range(range.clone(), cx);
                            range
                                .map(|index| this.row(index, &tidal, window, cx))
                                .collect()
                        })
                    },
                )
                .into_any_element()
            }
            TableLayout::Compact => v_flex()
                .id(format!("{}-table", self.config.prefix))
                .test_support()
                .w_full()
                .children((0..total).map(|index| self.row(index, &tidal, window, cx)))
                .into_any_element(),
        }
    }
}

/// A duração como o desktop do TIDAL: m:ss (h:mm:ss acima de uma hora).
pub fn format_duration(secs: u32) -> String {
    let hours = secs / 3600;
    let mins = secs % 3600 / 60;
    let secs = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    //! `deep_scroll_loads_windows_without_gaps`: o scroll fundo da TABELA
    //! (simulado chamando `request_windows_for_range`) manda os pedidos de
    //! janela ao `Pages` — cada janela sai UMA vez, sem overlap e sem
    //! buraco (Review Focus 2: a fusão é do `WindowedList`, o disparo é da
    //! tabela). A rede é só contra o servidor HTTP local do `tidal`.

    use std::sync::Arc;
    use std::time::Duration;

    use desktop_platform::paths::AppDirs;
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::{AppContext, Entity, TestAppContext};
    use tidalgpui_engine::{Fetch, FetchError};
    use tidalgpui_model::AudioQuality;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory};

    use super::*;
    use crate::pages::store::Pages;
    use crate::router::Router;
    use crate::session::tests::{USER_JSON, endpoints, local_server, until};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};

    /// O álbum do catálogo (`v1/albums/{id}`).
    fn album_json(id: u64, title: &str) -> String {
        format!(
            r#"{{"id":{id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":300,"duration":3600}}"#
        )
    }

    /// Uma faixa do catálogo para o play da página.
    fn track_json(id: u64) -> String {
        format!(
            r#"{{"id":{id},"title":"Track {id}","duration":200,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
        )
    }

    /// O `playbackinfo` BTS da faixa (o manifesto aponta o fixture).
    fn bts_playbackinfo(id: u64) -> String {
        let manifest = format!(
            r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["https://cdn-teste/{id}.mp4?token=t1~x"]}}"#
        );
        let escaped = manifest.replace('"', "\\\"");
        format!(
            r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
        )
    }

    /// O fetch de teste que serve o fixture do engine para qualquer URL.
    struct FixtureFetch {
        bytes: Vec<u8>,
    }

    impl Fetch for FixtureFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Ok(self.bytes.clone())
        }
    }

    /// A página de faixas com `total` no envelope: a mesma resposta serve
    /// qualquer janela (o teste conta as requisições; a fusão é do
    /// `WindowedList`).
    fn tracks_json(offset: u32, total: u32) -> String {
        let end = (offset + 100).min(total);
        let items: Vec<String> = (offset..end)
            .map(|index| {
                format!(
                    r#"{{"id":{},"title":"Track {index}","duration":200}}"#,
                    100_000 + index
                )
            })
            .collect();
        format!(
            r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
            items.join(",")
        )
    }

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

    /// Um fetch que não serve nada (nada é tocado neste teste).
    struct NoFetch;

    impl Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent("sem stream nos testes".into()))
        }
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

    /// GETs de um caminho com a query dada (ex.: `offset=100`).
    fn gets_with(server: &TestServer, path: &str, query: &str) -> Vec<String> {
        gets_to(server, path)
            .into_iter()
            .filter(|full| full.contains(query))
            .collect()
    }

    /// Espera a página da rota ficar pronta.
    async fn wait_ready(cx: &mut TestAppContext, pages: &Entity<Pages>, route: &Route) {
        cx.condition(pages, |pages, _| {
            matches!(pages.page(route), Some(Loadable::Ready { .. }))
        })
        .await;
    }

    #[gpui_kit::test]
    async fn deep_scroll_loads_windows_without_gaps(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        // Álbum de 300 faixas: só a primeira janela vem com a página.
        server.on(
            "GET",
            "/v1/albums/1",
            ScriptedResponse::json(200, &album_json(1, "Deep Cuts")),
        );
        // Uma resposta por janela (na ordem: a página pede offset=0, o
        // scroll fundo pede 100 e 200 — a última resposta se repetiria).
        server.on(
            "GET",
            "/v1/albums/1/tracks",
            ScriptedResponse::json(200, &tracks_json(0, 300)),
        );
        server.on(
            "GET",
            "/v1/albums/1/tracks",
            ScriptedResponse::json(200, &tracks_json(100, 300)),
        );
        server.on(
            "GET",
            "/v1/albums/1/tracks",
            ScriptedResponse::json(200, &tracks_json(200, 300)),
        );
        let session = signed_in_session(cx, &server).await;
        let pages = cx.new(|cx| Pages::new(session.clone(), test_dirs().1, cx));
        let route = Route::Album(model::AlbumId(1));
        let router = cx.new(|cx| Router::new(route.clone(), cx));
        let player = cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(NoFetch),
                session,
                AudioQuality::Lossless,
                cx,
            )
        });
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player,
                router,
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "album",
                    layout: TableLayout::Virtual,
                    covers: false,
                    album_links: false,
                    row_cap: None,
                },
                cx,
            )
        });
        pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
        wait_ready(cx, &pages, &route).await;

        // Scroll no topo (visão 0..20): a janela 0 já é conhecida (só a
        // carga da página a pediu); o prefetch pede a 100.
        table.update(cx, |table, cx| table.request_windows_for_range(0..20, cx));
        // Scroll fundo (visão 150..170): blocos 100 e 200.
        table.update(cx, |table, cx| {
            table.request_windows_for_range(150..170, cx)
        });
        // A mesma região de novo (visão 160..175): o pedido em voo cobre.
        table.update(cx, |table, cx| {
            table.request_windows_for_range(160..175, cx)
        });

        // As janelas chegam e são absorvidas.
        until(cx, Duration::from_secs(3), || {
            pages.read_with(cx, |pages, _| {
                matches!(
                    pages.page(&route),
                    Some(Loadable::Ready {
                        data: PageData::Album(album),
                        ..
                    }) if album.tracks.item_at(250).is_some()
                )
            })
        })
        .await;
        // Cada janela saiu UMA vez só: sem duplicar o pedido em voo.
        assert_eq!(
            gets_with(&server, "/v1/albums/1/tracks", "offset=100").len(),
            1,
            "a janela 100 foi pedida uma vez"
        );
        assert_eq!(
            gets_with(&server, "/v1/albums/1/tracks", "offset=200").len(),
            1,
            "a janela 200 foi pedida uma vez"
        );
        assert_eq!(
            gets_with(&server, "/v1/albums/1/tracks", "offset=0").len(),
            1,
            "a janela inicial só a carga da página a pediu"
        );

        // Sem buraco: as três janelas fundiram numa só, e todas as 300
        // posições são conhecidas.
        pages.read_with(cx, |pages, _| match pages.page(&route) {
            Some(Loadable::Ready {
                data: PageData::Album(album),
                ..
            }) => {
                assert_eq!(album.tracks.windows().len(), 1, "as janelas fundiram");
                for index in 0..300 {
                    assert!(
                        album.tracks.item_at(index).is_some(),
                        "buraco no índice {index}"
                    );
                }
            }
            other => panic!("a página não está pronta: {other:?}"),
        });

        // Scroll mais fundo (visão 250..270): a janela 200 já é conhecida
        // e a 300 não existe (total 300) — nenhum pedido novo.
        table.update(cx, |table, cx| {
            table.request_windows_for_range(250..270, cx)
        });
        table.update(cx, |table, cx| {
            table.request_windows_for_range(280..300, cx)
        });
        assert_eq!(
            gets_with(&server, "/v1/albums/1/tracks", "offset=100").len(),
            1,
            "janela conhecida não pede de novo"
        );
        assert_eq!(
            gets_with(&server, "/v1/albums/1/tracks", "offset=200").len(),
            1,
            "janela conhecida não pede de novo"
        );
        assert_eq!(
            gets_to(&server, "/v1/albums/1/tracks").len(),
            3,
            "só as três janelas (0 da página, 100 e 200 do scroll)"
        );
    }

    /// A PÁGINA entrega o contexto real ao player: o Play do álbum nomeia
    /// `tidal:album:<id>` com o título carregado, e o duplo clique na
    /// linha começa nela (a ordem carregada vira o contexto).
    #[gpui_kit::test]
    async fn page_play_names_the_album_context(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/albums/1",
            ScriptedResponse::json(200, &album_json(1, "Deep Cuts")),
        );
        server.on(
            "GET",
            "/v1/albums/1/tracks",
            ScriptedResponse::json(200, &tracks_json(0, 3)),
        );
        for index in 0..3 {
            let id = 100_000 + index;
            server.on(
                "GET",
                &format!("/v1/tracks/{id}"),
                ScriptedResponse::json(200, &track_json(id)),
            );
            server.on(
                "GET",
                &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
                ScriptedResponse::json(200, &bts_playbackinfo(id)),
            );
        }
        let session = signed_in_session(cx, &server).await;
        let pages = cx.new(|cx| Pages::new(session.clone(), test_dirs().1, cx));
        let route = Route::Album(model::AlbumId(1));
        let router = cx.new(|cx| Router::new(route.clone(), cx));
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../engine/tests/fixtures/long.mp4"),
        )
        .expect("fixture long.mp4");
        let player = cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(FixtureFetch { bytes }),
                session,
                AudioQuality::Lossless,
                cx,
            )
        });
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router,
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "album",
                    layout: TableLayout::Virtual,
                    covers: false,
                    album_links: false,
                    row_cap: None,
                },
                cx,
            )
        });
        pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
        wait_ready(cx, &pages, &route).await;

        // Duplo clique na linha 1: o contexto é o álbum inteiro e a
        // ocorrência clicada começa nela.
        table.update(cx, |table, cx| table.play_from(1, cx));
        cx.condition(&player, |player, _| {
            matches!(player.state(), crate::player::PlayerState::Playing { id, .. } if id.0 == 100_001)
        })
        .await;
        player.read_with(cx, |player, _| {
            assert_eq!(player.queue_view().context_uri, "tidal:album:1");
            assert_eq!(player.playing_from_name(), Some("Deep Cuts"));
        });
        until(cx, Duration::from_secs(5), || {
            player.read_with(cx, |player, _| {
                player
                    .queue_view()
                    .next_up
                    .iter()
                    .any(|track| track.id == 100_002)
            })
        })
        .await;

        // O botão Play da página começa no começo do contexto.
        table.update(cx, |table, cx| table.play_all(cx));
        cx.condition(&player, |player, _| {
            matches!(player.state(), crate::player::PlayerState::Playing { id, .. } if id.0 == 100_000)
        })
        .await;
        player.read_with(cx, |player, _| {
            assert_eq!(player.queue_view().context_uri, "tidal:album:1");
        });
    }

    #[test]
    fn duration_is_m_ss_or_h_mm_ss() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3599), "59:59");
        assert_eq!(format_duration(3600), "1:00:00");
        assert_eq!(format_duration(4473), "1:14:33");
    }
}
