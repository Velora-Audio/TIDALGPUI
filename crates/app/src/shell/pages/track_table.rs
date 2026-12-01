//! A tabela de faixas compartilhada: a mesma tabela serve a página
//! de álbum, a de playlist, as recomendações no fim da playlist e as
//! seções finais da Home (forma compacta).
//!
//! Colunas: # (ou capa, nos itens de playlist/seções da Home), título com
//! a tag explícita, artista (cada nome abre a rota do artista), álbum (fora
//! da página de álbum), duração
//! m:ss e o menu `…` (o menu de contexto da faixa, também no clique
//! direito: [`crate::shell::track_menu`]). O ícone
//! de tocando marca a faixa em curso (`Player`).
//!
//! **Tocar da página**: duplo clique (ou Play no menu) chama
//! [`TrackTable::play_from`], que entrega ao `Player::play_context_from` o
//! CONTEXTO real da rota (`tidal:album/playlist/artist/mix`) e os ids
//! carregados: a linha clicada começa na hora e o resto do contexto chega
//! por `Place` (queue.md §21-44). O botão Play da página chama
//! [`TrackTable::play_all`] (o começo do contexto). Uma faixa morta pula
//! com aviso no player; a página não trava. O que vem depois das linhas
//! carregadas o player lê do catálogo e junta à fila, mesmo sem rolar.
//!
//! **Filtro, ordem e volumes** (opt-in: [`TrackTable::enable_filter`],
//! [`TrackTable::enable_sorting`]): o filtro casa título, artista e álbum;
//! o cabeçalho cicla ascendente → descendente → ordem da lista. Uma vista
//! ativa pede ao `Pages` TODAS as janelas (`LoadMore`) e vale sobre as
//! linhas carregadas enquanto elas chegam — por isso a
//! vista pode crescer durante o carregamento. Tocar de uma vista toca na
//! ordem exibida, sem as faixas indisponíveis/bloqueadas, e a linha
//! clicada começa na ocorrência clicada (queue.md "Views"); uma vista sem
//! faixa tocável desliga Play/Shuffle. Um álbum completo de vários
//! volumes mostra "Volume N" (linha de altura fixa) e numera por volume.
//!
//! **Scroll fundo**: no layout [`TableLayout::Virtual`] a tabela é uma
//! [`page_list`](super::page_list) sobre a lista janelada ([`WindowedList`])
//! da rota no [`Pages`], rolando junto com a página; a cada quadro o trecho à
//! vista (mais um bloco à frente) chama
//! [`TrackTable::request_windows_for_range`], que repassa a
//! [`Pages::request_window`] — o store garante que cada janela sai UMA
//! vez e a resposta só entra na geração que a pediu. Linhas de janelas
//! ainda desconhecidas renderizam como placeholder da mesma altura.

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{InteractiveElementExt, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyBinding, KeyContext, Modifiers, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, actions, div, px,
};
use tidalgpui_model as model;
use tidalgpui_model::WindowedList;

use super::cards::cover_image;
use super::page_list::page_list;
use super::selection::Selection;
use crate::favorites;
use crate::messages::{self, Message};
use crate::pages::store::{Loadable, PageData, Pages, all_windows_arrived};
use crate::player::{PlayContext, Player, PlayerState, StartAt};
use crate::playlists;
use crate::router::{Route, Router};
use crate::shell::track_menu::{self, PickedMenu, PlaylistRow, TrackMenu};
use crate::shell::{icon, like, playlist_picker, toast, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use crate::theme::tracked_caps;

/// O contexto de teclado da lista: só vale com o foco nela (um campo de
/// texto fora dela não a atravessa).
const LIST_CONTEXT: &str = "TrackList";
/// Acrescentado ao contexto enquanto há linhas escolhidas: Delete e Esc só
/// agem então (sem escolha, o Esc segue para a shell).
const PICKED_CONTEXT: &str = "Picked";

actions!(
    track_list,
    [
        SelectAll,
        RemovePicked,
        ClearPicked,
        PickUp,
        PickDown,
        ExtendUp,
        ExtendDown
    ]
);

/// As teclas da lista (a1 §22): setas, Shift+setas, Ctrl+A, Delete e Esc.
pub(crate) fn init(cx: &mut App) {
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    let picked = format!("{LIST_CONTEXT} && {PICKED_CONTEXT}");
    cx.bind_keys([
        KeyBinding::new("up", PickUp, Some(LIST_CONTEXT)),
        KeyBinding::new("down", PickDown, Some(LIST_CONTEXT)),
        KeyBinding::new("shift-up", ExtendUp, Some(LIST_CONTEXT)),
        KeyBinding::new("shift-down", ExtendDown, Some(LIST_CONTEXT)),
        KeyBinding::new(select_all, SelectAll, Some(LIST_CONTEXT)),
        KeyBinding::new("delete", RemovePicked, Some(picked.as_str())),
        KeyBinding::new("escape", ClearPicked, Some(picked.as_str())),
    ]);
}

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
/// O cabeçalho de colunas: 12 semibold em maiúsculas (o TIDAL usa caps 12
/// branco 60%: aqui `text_20`, com a coluna ordenada em `text_10`).
const HEAD_CELL: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 16.0,
    weight: 600,
    uppercase: true,
    letter_spacing: 0.8,
};
/// Abaixo desta largura a tabela fica só com a coluna do título, e os
/// artistas passam para baixo dele.
const TIGHT_WIDTH: f32 = 600.0;
/// A largura das colunas de adição (data e quem adicionou).
const ADDED_ON_COL: f32 = 110.0;
const ADDED_BY_COL: f32 = 150.0;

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
    /// Mostra o número junto da capa (a página cheia das top tracks, T22);
    /// nas outras telas com capa, só a capa.
    pub number_with_cover: bool,
    /// Quantas linhas a tabela mostra no máximo (as 10 primeiras das top
    /// tracks do artista); `None` = a lista inteira.
    pub row_cap: Option<u32>,
}

/// A coluna pela qual a tabela ordena (`Index` é o `#`: a ordem da lista).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Index,
    Title,
    Artist,
    Album,
    Duration,
}

/// A direção da ordem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

/// A ordem ativa da tabela (`None` = a ordem da lista).
pub type Sort = (SortColumn, SortDir);

/// O clique no cabeçalho de `column`: ascendente → descendente → a ordem
/// da lista (collection.rs:2574-2603); outra coluna começa ascendente. O
/// `#` ascendente já é a ordem da lista: o primeiro clique nele inverte, e
/// vindo de outra ordem ele volta à lista.
pub fn next_sort(current: Option<Sort>, column: SortColumn) -> Option<Sort> {
    match current {
        Some((active, SortDir::Asc)) if active == column => Some((column, SortDir::Desc)),
        Some((active, SortDir::Desc)) if active == column => None,
        Some(_) if column == SortColumn::Index => None,
        _ if column == SortColumn::Index => Some((column, SortDir::Desc)),
        _ => Some((column, SortDir::Asc)),
    }
}

/// A data de adição exibida (`YYYY-MM-DD`, o dia que o TIDAL escreve):
/// o `1970-01-01` que ele carimba sem ter registrado, o vazio e a
/// ausência somem (a célula nem é desenhada).
pub fn display_added(date: Option<&str>) -> Option<String> {
    let date = date.filter(|date| !date.is_empty() && !date.starts_with("1970-01-01"))?;
    Some(date.get(..10).unwrap_or(date).to_string())
}

/// Quais colunas de adição a lista pede: a de data quando alguma faixa a
/// mostra, a de quem adicionou quando algum nome existe (a colaborativa).
pub fn show_added_columns(tracks: &[model::Track]) -> (bool, bool) {
    show_added_columns_iter(tracks.iter())
}

/// O mesmo, sobre qualquer coleção de faixas já carregadas.
fn show_added_columns_iter<'a>(tracks: impl Iterator<Item = &'a model::Track>) -> (bool, bool) {
    let mut added = false;
    let mut by = false;
    for track in tracks {
        if display_added(track.date_added.as_deref()).is_some() {
            added = true;
        }
        if track.added_by.as_deref().is_some_and(|by| !by.is_empty()) {
            by = true;
        }
        if added && by {
            break;
        }
    }
    (added, by)
}

/// O filtro casa título, artista ou álbum, sem distinguir caixa
/// (`needle` já em minúsculas; vazio casa tudo).
pub fn matches_filter(track: &model::Track, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    track.title.to_lowercase().contains(needle)
        || track
            .artists
            .iter()
            .any(|artist| artist.name.to_lowercase().contains(needle))
        || track
            .album
            .as_ref()
            .is_some_and(|album| album.title.to_lowercase().contains(needle))
}

/// A ordem de duas linhas (posição da lista, faixa) pela coluna. No álbum a
/// ordem descendente inverte os álbuns, não as faixas dentro de cada um.
fn compare(
    column: SortColumn,
    dir: SortDir,
    a: &(usize, model::Track),
    b: &(usize, model::Track),
) -> Ordering {
    let ((at_a, a), (at_b, b)) = (a, b);
    let first_artist = |track: &model::Track| {
        track
            .artists
            .first()
            .map(|artist| artist.name.to_lowercase())
            .unwrap_or_default()
    };
    let album = |track: &model::Track| {
        track
            .album
            .as_ref()
            .map(|album| (album.title.to_lowercase(), album.id.0))
            .unwrap_or_default()
    };
    let directed = |order: Ordering| match dir {
        SortDir::Asc => order,
        SortDir::Desc => order.reverse(),
    };
    match column {
        SortColumn::Index => directed(at_a.cmp(at_b)),
        SortColumn::Title => directed(a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        SortColumn::Artist => directed(first_artist(a).cmp(&first_artist(b))),
        SortColumn::Album => directed(album(a).cmp(&album(b))).then_with(|| {
            (a.volume_number, a.track_number).cmp(&(b.volume_number, b.track_number))
        }),
        SortColumn::Duration => directed(a.duration_secs.cmp(&b.duration_secs)),
    }
}

/// Uma linha da tabela exibida: o título de um volume ("Volume 2") ou uma
/// faixa (índice na lista da fonte + o número mostrado na 1ª coluna).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Heading(u32),
    Track { source: usize, number: usize },
}

/// A vista exibida das faixas carregadas `rows` (índice da fonte, faixa):
/// filtra, ordena (estável) e, sem filtro nem ordem, divide um álbum
/// completo de vários volumes com títulos. `None` = a vista é a própria
/// lista (sem títulos de volume a mostrar).
pub fn build_items(
    mut rows: Vec<(usize, model::Track)>,
    filter: &str,
    sort: Option<Sort>,
    volumes: bool,
) -> Option<Vec<Item>> {
    let needle = filter.trim().to_lowercase();
    if !needle.is_empty() || sort.is_some() {
        rows.retain(|(_, track)| matches_filter(track, &needle));
        if let Some((column, dir)) = sort {
            rows.sort_by(|a, b| compare(column, dir, a, b));
        }
        return Some(
            rows.into_iter()
                .enumerate()
                .map(|(position, (source, _))| Item::Track {
                    source,
                    number: position + 1,
                })
                .collect(),
        );
    }
    let volume_of = |track: &model::Track| track.volume_number.max(1);
    let multi = volumes
        && rows
            .first()
            .is_some_and(|(_, first)| rows.iter().any(|(_, t)| volume_of(t) != volume_of(first)));
    if !multi {
        return None;
    }
    let mut items = Vec::with_capacity(rows.len() + 4);
    let mut current = 0;
    let mut number = 0;
    for (source, track) in &rows {
        let volume = volume_of(track);
        if volume != current {
            current = volume;
            number = 0;
            items.push(Item::Heading(volume));
        }
        number += 1;
        items.push(Item::Track {
            source: *source,
            number,
        });
    }
    Some(items)
}

/// O filtro e a ordem da tabela, e o que ela desenha deles.
#[derive(Default)]
struct ViewState {
    /// Desenha o cabeçalho de colunas clicável.
    header: bool,
    /// Só as baixadas na vista (o chip "Offline" da Coleção).
    offline_only: bool,
    /// A tabela não tem a coluna "Album" (a página do próprio álbum).
    no_album: bool,
    /// O texto do placeholder do campo de filtro, quando a tabela tem um.
    filter_placeholder: Option<Message>,
    filter: String,
    sort: Option<Sort>,
}

/// O arraste de uma linha (para uma playlist da sidebar).
#[derive(Clone)]
pub(crate) struct TrackDrag {
    table: WeakEntity<TrackTable>,
    index: usize,
    title: String,
}

impl TrackDrag {
    pub(crate) fn tracks(&self, cx: &App) -> Vec<model::Track> {
        self.table.upgrade().map_or_else(Vec::new, |table| {
            table.read(cx).dragged_tracks(self.index, cx)
        })
    }
}

impl Render for TrackDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        with_text_style(div().child(self.title.clone()), typography::BODY)
            .max_w(px(220.0))
            .px(px(space::SCALE[3]))
            .py(px(space::SCALE[2]))
            .rounded(px(radius::REGULAR))
            .bg(tidal.floating_surface)
            .text_color(tidal.text_10)
            .truncate()
    }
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
    /// O contexto fixo (ver [`Self::set_context`]).
    context: Option<(PlayContext, &'static str)>,
    /// O foco do coração de cada linha já desenhada: com ele (ou o
    /// ponteiro, ou o menu aberto) o coração aparece.
    heart_focus: HashMap<usize, FocusHandle>,
    /// O foco do `…` de cada linha (mesma regra do coração).
    more_focus: HashMap<usize, FocusHandle>,
    /// O foco do `+` de cada linha (mesma regra do coração).
    add_focus: HashMap<usize, FocusHandle>,
    /// A linha com o menu `…` aberto.
    menu_open: Option<usize>,
    /// Filtro, ordem e cabeçalho de colunas (ver [`Self::enable_sorting`]).
    view: ViewState,
    /// A vista exibida quando difere da lista (filtro, ordem ou títulos de
    /// volume); `None` = a própria lista. Refeita a cada mudança dos dados
    /// ou do filtro/ordem ([`Self::refresh_view`]).
    shown: Option<Rc<Vec<Item>>>,
    /// O campo de filtro (criado no 1º quadro: precisa de janela).
    filter_input: Option<Entity<InputState>>,
    /// O texto de ajuda que o campo guarda.
    filter_hint: &'static str,
    /// A rota para a qual `view` vale: outra rota zera filtro e ordem.
    view_route: Option<Route>,
    /// A conta dona da seleção, do filtro e da ordem.
    account: Option<String>,
    /// O texto do campo precisa voltar a vazio no próximo quadro.
    clear_input: bool,
    /// As linhas escolhidas (posições da lista da fonte).
    selection: Selection,
    /// O foco da lista: com ele as teclas da lista valem.
    list_focus: FocusHandle,
    handle: WeakEntity<Self>,
    /// A largura medida no último quadro.
    width: Rc<Cell<Option<f32>>>,
    _pages: Subscription,
    _player: Subscription,
    _router: Subscription,
    _downloads: Option<Subscription>,
    _favorites: Option<Subscription>,
    _filter: Option<Subscription>,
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
            table.follow_account(cx);
            table.refresh_view(cx);
            cx.notify();
        });
        let _player = cx.observe(&player, |_, _, cx| cx.notify());
        // O que se baixa ou se solta muda quais linhas tocam sem rede (e,
        // com o chip "Offline", quais linhas a vista mostra).
        let _downloads = crate::downloads::shared(cx).map(|downloads| {
            let mut seen = downloads.read(cx).revision();
            cx.observe(&downloads, move |table, downloads, cx| {
                let revision = downloads.read(cx).revision();
                if revision != seen {
                    seen = revision;
                    if table.view.offline_only {
                        table.refresh_view(cx);
                    }
                    cx.notify();
                }
            })
        });
        let _router = cx.observe(&router, |table, _, cx| {
            // O menu que a navegação desmontou não avisa que fechou.
            table.menu_open = None;
            table.refresh_view(cx);
            cx.notify();
        });
        Self {
            view: ViewState::default(),
            shown: None,
            filter_input: None,
            filter_hint: "",
            view_route: None,
            account: pages.read(cx).account_id().map(str::to_owned),
            clear_input: false,
            selection: Selection::default(),
            list_focus: cx.focus_handle(),
            _filter: None,
            pages,
            player,
            router,
            source,
            config,
            owned: None,
            context: None,
            heart_focus: HashMap::new(),
            more_focus: HashMap::new(),
            add_focus: HashMap::new(),
            menu_open: None,
            handle: cx.weak_entity(),
            width: Rc::default(),
            _pages,
            _player,
            _router,
            _downloads,
            _favorites: favorites::observe(cx),
        }
    }

    /// Entrega a lista própria (seções da Home, recomendações): a tabela
    /// re-renderiza com as faixas dadas.
    pub fn set_owned(&mut self, tracks: Vec<model::Track>, cx: &mut Context<Self>) {
        self.owned = Some(tracks);
        self.selection.clear();
        self.refresh_view(cx);
        cx.notify();
    }

    /// Tira a coluna "Album" (a página do próprio álbum).
    pub fn hide_album_column(&mut self) {
        self.view.no_album = true;
    }

    /// A tabela toca como este contexto, com o nome dado, e não como o da
    /// rota (a página de Downloads: tudo que está guardado).
    pub fn set_context(&mut self, context: PlayContext, name: &'static str) {
        self.context = Some((context, name));
    }

    /// Liga o cabeçalho de colunas clicável (ordem por título, artista,
    /// álbum e duração; `#` inverte a lista ou volta a ela).
    pub fn enable_sorting(&mut self) {
        self.view.header = true;
    }

    /// Liga o campo de filtro (título, artista ou álbum) acima da tabela.
    pub fn enable_filter(&mut self, placeholder: Message) {
        self.view.filter_placeholder = Some(placeholder);
    }

    #[cfg(test)]
    /// As linhas exibidas escolhidas.
    pub fn picked_rows(&self, cx: &App) -> Vec<usize> {
        self.picked_displayed(cx)
    }

    #[cfg(test)]
    /// As posições da lista escolhidas.
    pub fn picked_sources(&self) -> Vec<usize> {
        self.selection.sources()
    }

    #[cfg(test)]
    /// A ordem ativa.
    pub fn sort(&self) -> Option<Sort> {
        self.view.sort
    }

    /// Filtro, ordem ou "só baixadas" ativos: a tabela mostra uma vista,
    /// não a lista.
    pub fn view_active(&self) -> bool {
        !self.view.filter.trim().is_empty() || self.view.sort.is_some() || self.view.offline_only
    }

    /// Só as baixadas na vista (o chip "Offline" da Coleção).
    pub fn set_offline_only(&mut self, only: bool, cx: &mut Context<Self>) {
        if self.view.offline_only != only {
            self.view.offline_only = only;
            self.view_changed(cx);
        }
    }

    /// As baixadas entre as carregadas que casam o filtro (o "N offline"
    /// do chip da Coleção).
    pub fn downloaded_count(&self, cx: &App) -> usize {
        let needle = self.view.filter.trim().to_lowercase();
        self.downloaded_matching(cx, |track| matches_filter(track, &needle))
    }

    /// As baixadas entre as carregadas, sem o filtro de texto: o vazio
    /// offline da Coleção decide por ela — digitar no filtro não esvazia
    /// a seção nem some com o campo.
    pub fn downloaded_count_unfiltered(&self, cx: &App) -> usize {
        self.downloaded_matching(cx, |_| true)
    }

    /// As baixadas entre as carregadas que passam no `matches`.
    fn downloaded_matching(&self, cx: &App, matches: impl Fn(&model::Track) -> bool) -> usize {
        let offline = crate::downloads::shared(cx);
        self.loaded_rows(cx)
            .iter()
            .filter(|(_, track)| {
                matches(track)
                    && offline
                        .as_ref()
                        .is_some_and(|downloads| downloads.read(cx).has_copy(track.id.0))
            })
            .count()
    }

    /// Clique no cabeçalho de `column`.
    pub fn sort_by(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        self.view.sort = next_sort(self.view.sort, column);
        self.view_changed(cx);
    }

    /// O texto novo do filtro.
    pub fn set_filter(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.view.filter = text.into();
        self.view_changed(cx);
    }

    /// A vista mudou por ação do usuário. Uma vista precisa da lista toda
    /// para ser fiel: as janelas que faltam são pedidas agora (`LoadMore`
    /// ao ordenar) e a vista vale sobre as linhas carregadas enquanto elas
    /// chegam.
    fn view_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_view(cx);
        if self.view_active() {
            self.request_all_windows(cx);
        }
        cx.notify();
    }

    /// As faixas carregadas da fonte com o índice delas.
    fn loaded_rows(&self, cx: &App) -> Vec<(usize, model::Track)> {
        match self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| {
                    (0..self.row_limit(list.total() as usize))
                        .filter_map(|index| list.item_at(index).map(|t| (index, t.clone())))
                        .collect()
                })
                .unwrap_or_default(),
            TableSource::Owned => self
                .owned
                .iter()
                .flatten()
                .cloned()
                .enumerate()
                .take(self.row_limit(usize::MAX))
                .collect(),
        }
    }

    fn row_limit(&self, total: usize) -> usize {
        self.config
            .row_cap
            .map_or(total, |cap| total.min(cap as usize))
    }

    /// Outra conta (ou a saída): o que esta escolheu, filtrou e ordenou não
    /// passa para a seguinte, nem na mesma rota.
    fn follow_account(&mut self, cx: &App) {
        let account = self.pages.read(cx).account_id();
        if self.account.as_deref() == account {
            return;
        }
        self.account = account.map(str::to_owned);
        self.selection.clear();
        self.menu_open = None;
        self.view.filter.clear();
        self.view.sort = None;
        self.clear_input = self.filter_input.is_some();
    }

    /// Refaz [`Self::shown`] dos dados, do filtro e da ordem; outra rota
    /// primeiro zera filtro e ordem.
    fn refresh_view(&mut self, cx: &App) {
        if matches!(self.source, TableSource::CurrentRoute) {
            let route = self.route(cx);
            if self.view_route != route {
                // Outra lista: as posições escolhidas seriam outras faixas.
                self.selection.clear();
                if self.view_route.is_some() {
                    self.view.filter.clear();
                    self.view.sort = None;
                    self.clear_input = self.filter_input.is_some();
                }
                self.view_route = route;
            }
        }
        // Títulos de volume só no álbum, e só com ele inteiro carregado
        // (collection.rs:3837-3841).
        let is_album = matches!(self.route(cx), Some(Route::Album(_)));
        if !self.view_active() && !is_album {
            self.shown = None;
            return;
        }
        let mut rows = self.loaded_rows(cx);
        if self.view.offline_only {
            let offline = crate::downloads::shared(cx);
            rows.retain(|(_, track)| {
                offline
                    .as_ref()
                    .is_some_and(|downloads| downloads.read(cx).has_copy(track.id.0))
            });
        }
        // Só o chip ligado, sem texto nem ordem: a vista é a lista filtrada
        // acima (o `None` do `build_items` valeria a lista toda).
        let plain = self.view.offline_only
            && self.view.filter.trim().is_empty()
            && self.view.sort.is_none();
        let sources: Vec<usize> = if plain {
            rows.iter().map(|(source, _)| *source).collect()
        } else {
            Vec::new()
        };
        let complete = rows.len() == self.source_total(cx);
        self.shown = build_items(
            rows,
            &self.view.filter,
            self.view.sort,
            is_album && complete,
        )
        .map(Rc::new);
        if plain && self.shown.is_none() {
            self.shown = Some(Rc::new(
                sources
                    .into_iter()
                    .enumerate()
                    .map(|(position, source)| Item::Track {
                        source,
                        number: position + 1,
                    })
                    .collect(),
            ));
        }
    }

    /// O item exibido no índice.
    fn item_at(&self, index: usize) -> Option<&Item> {
        self.shown.as_ref()?.get(index)
    }

    /// O índice da fonte da linha exibida (`None` num título de volume).
    fn source_index(&self, index: usize) -> Option<usize> {
        match &self.shown {
            None => Some(index),
            Some(items) => match items.get(index)? {
                Item::Track { source, .. } => Some(*source),
                Item::Heading(_) => None,
            },
        }
    }

    #[cfg(test)]
    /// As faixas na ordem exibida (as linhas ainda não carregadas ficam
    /// de fora).
    pub fn displayed_tracks(&self, cx: &App) -> Vec<model::Track> {
        (0..self.total(cx))
            .filter_map(|index| self.track_at(index, cx))
            .collect()
    }

    /// Sem rede só o guardado toca: a página leva só essas linhas, como uma
    /// vista.
    fn offline(&self, cx: &App) -> bool {
        self.player
            .read(cx)
            .session_for_view()
            .read(cx)
            .is_offline()
    }

    /// Os ids tocáveis da vista, na ordem exibida, cada um com o índice da
    /// linha exibida (queue.md "Views": faixa indisponível, bloqueada ou
    /// barrada pelos filtros fica fora do pedido de play).
    fn playable_view(&self, cx: &App) -> Vec<(usize, model::TrackId)> {
        let player = self.player.read(cx);
        (0..self.total(cx))
            .filter_map(|index| {
                let track = self.track_at(index, cx)?;
                (track.streamable && !player.row_greyed(&track, cx) && !player.is_blocked(&track))
                    .then_some((index, track.id))
            })
            .collect()
    }

    /// O Play da página liga? Uma vista (filtrada ou ordenada) sem faixa
    /// tocável o desliga em vez de tocar a lista sem filtro (queue.md).
    pub fn can_play(&self, cx: &App) -> bool {
        if self.view_active() || self.offline(cx) {
            !self.playable_view(cx).is_empty()
        } else {
            self.total(cx) > 0
        }
    }

    #[cfg(test)]
    /// A linha exibida da faixa que está tocando (ou carregando), se ela
    /// está na vista.
    pub fn playing_row(&self, cx: &App) -> Option<usize> {
        let playing = match self.player.read(cx).state() {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => *id,
            _ => return None,
        };
        (0..self.total(cx)).find(|&index| {
            self.track_at(index, cx)
                .is_some_and(|track| track.id == playing)
        })
    }

    /// Shuffle: liga o modo aleatório do player e toca o contexto da
    /// página (a vista exibida, se houver).
    pub fn shuffle_all(&mut self, cx: &mut Context<Self>) {
        if !self.can_play(cx) {
            return;
        }
        self.player
            .update(cx, |player, cx| player.set_shuffle(true, cx));
        self.play_all(cx);
    }

    /// O player da tabela (os menus de item das páginas tocam por ele).
    pub(crate) fn player(&self) -> &Entity<Player> {
        &self.player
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
            PageData::Home(_)
            | PageData::Shelf(_)
            | PageData::Search(_)
            | PageData::Video(_)
            | PageData::AlbumCredits(_)
            | PageData::ArtistSection(_) => {
                return None;
            }
        };
        Some(f(list))
    }

    /// O total de linhas da tabela (0 enquanto não há lista).
    pub fn len(&self, cx: &App) -> usize {
        self.total(cx)
    }

    /// Quais colunas de adição a tabela mostra, pelo que já carregou: a
    /// de data quando alguma faixa a exibe, a de quem adicionou quando
    /// algum nome existe. O 1970 escondido não acende nada.
    fn added_columns(&self, cx: &App) -> (bool, bool) {
        match &self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| {
                    show_added_columns_iter(list.windows().values().flatten())
                })
                .unwrap_or((false, false)),
            TableSource::Owned => self
                .owned
                .as_deref()
                .map(show_added_columns)
                .unwrap_or((false, false)),
        }
    }

    /// O total de linhas da lista da fonte (o teto de linhas, quando há).
    fn source_total(&self, cx: &App) -> usize {
        let total = match self.source {
            TableSource::CurrentRoute | TableSource::Route(_) => self
                .with_list(cx, |list| list.total() as usize)
                .unwrap_or(0),
            TableSource::Owned => self.owned.as_ref().map_or(0, Vec::len),
        };
        self.row_limit(total)
    }

    /// O total de linhas exibidas (a vista, quando há).
    fn total(&self, cx: &App) -> usize {
        match &self.shown {
            Some(items) => items.len(),
            None => self.source_total(cx),
        }
    }

    /// A faixa da linha exibida, ou `None` (janela ainda desconhecida ou
    /// título de volume).
    fn track_at(&self, index: usize, cx: &App) -> Option<model::Track> {
        self.source_track(self.source_index(index)?, cx)
    }

    /// A faixa no índice da fonte, ou `None` (janela ainda desconhecida).
    fn source_track(&self, index: usize, cx: &App) -> Option<model::Track> {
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
    /// `Player::play_context_from` recebe a família real da rota e os ids
    /// carregados. A primeira faixa começa na hora; o resto do contexto
    /// chega por `Place` (§21-44). A janela em voo não entra — as que
    /// chegarem depois juntam por `extend_context` (`feed`).
    pub fn play_all(&mut self, cx: &mut Context<Self>) {
        if self.view_active() || self.offline(cx) {
            self.play_view(0, cx);
        } else {
            self.play_from_at(StartAt::Beginning, cx);
        }
    }

    /// Toca a partir da linha `index`: a ocorrência clicada começa na
    /// hora com o contexto real da página (os ids carregados do começo ao
    /// fim do que está carregado). Uma faixa morta pula com aviso no
    /// player; a página segue viva.
    ///
    /// A linha cinza (explícita/IA barrada pelos filtros) não toca no
    /// duplo clique nem no Play do menu: o pedido não sai.
    pub fn play_from(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.track_at(index, cx) else {
            return;
        };
        if self.player.read(cx).row_greyed(&track, cx) {
            return;
        }
        if self.view_active() || self.offline(cx) {
            self.play_view(index, cx);
        } else if let Some(source) = self.source_index(index) {
            self.play_from_at(StartAt::Index(source), cx);
        }
    }

    /// Toca a vista filtrada/ordenada na ordem exibida, começando na
    /// ocorrência clicada (`start` = linha exibida; `None` = a 1ª tocável).
    /// O contexto é o da página (uma vista não é um contexto novo), mas só
    /// os ids da vista entram: o resto da lista não toca.
    fn play_view(&mut self, start: usize, cx: &mut Context<Self>) {
        let playable = self.playable_view(cx);
        let Some(position) = playable.iter().position(|(row, _)| *row >= start) else {
            return;
        };
        let ids: Vec<model::TrackId> = playable.iter().map(|(_, id)| *id).collect();
        let (context, name) = self.play_context_for(cx);
        // Uma vista das curtidas são só os ids dela: a sessão salva não
        // pode relê-las todas.
        let context = match context {
            PlayContext::Liked => PlayContext::List,
            context => context,
        };
        // Uma vista só sabe ordenar o que chegou: se falta janela, avisa.
        if self
            .with_list(cx, |list| !all_windows_arrived(list))
            .unwrap_or(false)
        {
            toast::info(messages::ONLY_LOADED_PLAYING.text(), cx);
        }
        self.play_context_with(context, name, &ids, StartAt::Index(position), None, cx);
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
                let rest = self.rest_offset(index + tail.len(), cx);
                return self.play_context_with(context, name, &tail, StartAt::Beginning, rest, cx);
            }
            StartAt::Beginning => StartAt::Beginning,
        };
        let (context, name) = self.play_context_for(cx);
        let rest = self.rest_offset(ids.len(), cx);
        self.play_context_with(context, name, &ids, start, rest, cx);
    }

    /// Onde o catálogo continua depois das linhas que o play levou (até
    /// `end`): o começo da janela seguinte. `None` quando não falta nada ou
    /// a lista não é a de uma rota.
    fn rest_offset(&self, end: usize, cx: &App) -> Option<u32> {
        let total = self.with_list(cx, |list| list.total())?;
        let next = u32::try_from(end)
            .ok()?
            .div_ceil(WINDOW)
            .checked_mul(WINDOW)?;
        (next < total).then_some(next)
    }

    fn play_context_with(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        ids: &[model::TrackId],
        start: StartAt,
        rest: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        self.player.update(cx, |player, cx| {
            player.play_context_from(context, name, ids, start, rest, cx)
        });
    }

    /// O contexto real da rota corrente (álbum, playlist, artista, mix,
    /// curtidas); listas sem página (Home, busca, rádio) ficam `List`.
    /// O nome humano vem dos dados já carregados da página.
    fn play_context_for(&self, cx: &App) -> (PlayContext, Option<String>) {
        if let Some((context, name)) = &self.context {
            return (context.clone(), Some((*name).to_string()));
        }
        let Some(route) = self.route(cx) else {
            return (PlayContext::List, None);
        };
        let context = match &route {
            Route::Album(id) => PlayContext::Album(*id),
            Route::Playlist(id) => PlayContext::Playlist(id.clone()),
            Route::Artist(id) | Route::ArtistTopTracks(id) => PlayContext::Artist(*id),
            Route::Mix(id) => PlayContext::Mix(id.clone()),
            Route::LikedSongs => PlayContext::Liked,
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
            Route::LikedSongs => Some(messages::LIKED_SONGS.text().into()),
            _ => None,
        });
        (context, name)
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
        let total = self.source_total(cx) as u32;
        if total == 0 {
            return;
        }
        // Uma vista (filtro, ordem, volumes) mistura as janelas: o trecho
        // exibido não diz quais pedir, então pede-se a lista toda.
        let range = if self.shown.is_some() {
            0..total as usize
        } else {
            range
        };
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

    /// As posições da lista das linhas exibidas, na ordem da vista (sem os
    /// títulos de volume): por onde o Shift, o Ctrl+A e as setas andam.
    fn order(&self, cx: &App) -> Vec<usize> {
        (0..self.total(cx))
            .filter_map(|index| self.source_index(index))
            .collect()
    }

    /// As linhas EXIBIDAS que estão escolhidas (uma escolha filtrada fora
    /// da vista não conta: nada age sobre o que não se vê).
    fn picked_displayed(&self, cx: &App) -> Vec<usize> {
        (0..self.total(cx))
            .filter(|index| {
                self.source_index(*index)
                    .is_some_and(|source| self.selection.contains(source))
            })
            .collect()
    }

    /// O clique no corpo da linha `index`: escolhe só ela, Shift estende
    /// do âncora, Ctrl (Cmd no macOS) alterna. A lista toma o foco, para as
    /// teclas dela valerem.
    pub fn click_row(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.source_index(index) else {
            return;
        };
        window.focus(&self.list_focus, cx);
        if modifiers.shift {
            let order = self.order(cx);
            self.selection.range(&order, source);
        } else if modifiers.secondary(cx) {
            self.selection.toggle(source);
        } else {
            self.selection.only(source);
        }
        cx.notify();
    }

    /// O botão direito numa linha fora da seleção a escolhe sozinha (o
    /// menu é o dela); dentro da seleção, a mantém.
    fn right_click_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source_index(index) else {
            return;
        };
        window.focus(&self.list_focus, cx);
        if !self.selection.contains(source) {
            self.selection.only(source);
            cx.notify();
        }
        // O menu de várias linhas só tira com a playlist inteira: começa a
        // buscá-la já.
        if self.selection.len() > 1 && self.waits_for_playlist(cx) {
            self.request_all_windows(cx);
        }
    }

    /// A playlist da conta na página ainda não chegou inteira: tirar várias
    /// linhas dela agora leria o servidor faixa a faixa.
    fn waits_for_playlist(&self, cx: &App) -> bool {
        self.editable_playlist(cx)
            .is_some_and(|id| !self.pages.read(cx).playlist_loaded(&id))
    }

    /// Pede ao [`Pages`] a lista toda.
    fn request_all_windows(&mut self, cx: &mut Context<Self>) {
        let total = self.source_total(cx);
        self.request_windows_for_range(0..total, cx);
    }

    /// Ctrl+A.
    fn select_all(&mut self, cx: &mut Context<Self>) {
        let order = self.order(cx);
        self.selection.all(&order);
        cx.notify();
    }

    /// ↑/↓ (com `extend`, Shift+↑/↓).
    fn step_selection(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        let order = self.order(cx);
        self.selection.step(&order, delta, extend);
        cx.notify();
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.selection.clear();
            cx.notify();
        }
    }

    /// A playlist da página, quando é da conta (a única de onde Delete
    /// tira linhas).
    fn editable_playlist(&self, cx: &App) -> Option<model::PlaylistId> {
        if self.source != TableSource::CurrentRoute {
            return None;
        }
        let Route::Playlist(id) = self.router.read(cx).current() else {
            return None;
        };
        playlists::shared(cx)
            .is_some_and(|playlists| playlists.read(cx).owns(id))
            .then(|| id.clone())
    }

    /// Delete: tira da playlist da conta as linhas escolhidas que se veem;
    /// em qualquer outra tabela, nada acontece.
    fn remove_picked(&mut self, cx: &mut Context<Self>) {
        let Some(playlist) = self.editable_playlist(cx) else {
            return;
        };
        let rows: Vec<usize> = self
            .picked_displayed(cx)
            .into_iter()
            .filter_map(|index| self.source_index(index))
            .collect();
        if rows.is_empty() {
            return;
        }
        // Uma linha só sai direto; várias esperam a lista inteira.
        if rows.len() > 1 && self.waits_for_playlist(cx) {
            self.request_all_windows(cx);
            toast::info(messages::STILL_LOADING_REMOVE.text(), cx);
            return;
        }
        let Some(playlists) = playlists::shared(cx) else {
            return;
        };
        playlists.update(cx, |playlists, cx| {
            playlists.remove_many(playlist, rows, cx)
        });
        self.selection.clear();
        cx.notify();
    }

    /// O menu da seleção para o clique direito na linha `index`: só quando
    /// a linha é uma de várias escolhidas.
    fn picked_menu(&self, index: usize, cx: &App) -> Option<PickedMenu> {
        let source = self.source_index(index)?;
        if self.selection.len() < 2 || !self.selection.contains(source) {
            return None;
        }
        let rows = self.picked_displayed(cx);
        let sources: Vec<usize> = rows
            .iter()
            .filter_map(|row| self.source_index(*row))
            .collect();
        let tracks: Vec<model::Track> = rows
            .iter()
            .filter_map(|row| self.track_at(*row, cx))
            .collect();
        if tracks.len() < 2 {
            return None;
        }
        let playlist = self.editable_playlist(cx).map(|id| (id, sources));
        Some(PickedMenu {
            tracks,
            player: self.player.clone(),
            playlist,
            loading: self.waits_for_playlist(cx),
        })
    }

    /// As faixas que o arraste da linha `index` leva: a seleção, quando a
    /// linha é uma de várias escolhidas; senão só ela.
    fn dragged_tracks(&self, index: usize, cx: &App) -> Vec<model::Track> {
        let picked = self
            .source_index(index)
            .is_some_and(|source| self.selection.len() > 1 && self.selection.contains(source));
        let rows = if picked {
            self.picked_displayed(cx)
        } else {
            vec![index]
        };
        rows.iter()
            .filter_map(|row| self.track_at(*row, cx))
            .collect()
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
        if let Some(Item::Heading(volume)) = self.item_at(index) {
            // "Volume N": uma linha de altura fixa, o texto na base.
            return div()
                .id(format!("{prefix}-volume-{volume}"))
                .test_support()
                .w_full()
                .h(px(ROW_HEIGHT))
                .px(px(space::SCALE[2]))
                .flex()
                .items_end()
                .pb(px(space::SCALE[1]))
                .child(
                    with_text_style(
                        div().child(messages::DISC_VOLUME.fill(&[("number", &volume)])),
                        typography::HEADING_20,
                    )
                    .text_color(tidal.text_10),
                )
                .into_any_element();
        }
        let number = match self.item_at(index) {
            Some(Item::Track { number, .. }) => *number,
            _ => index + 1,
        };
        let source = self.source_index(index).unwrap_or(index);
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
        // Faixa barrada pelos filtros de conteúdo: a linha fica cinza
        // (como o `tableRowIsDisabled` do TIDAL) e não toca.
        let greyed = self.player.read(cx).row_greyed(&track, cx);
        let missing = self.player.read(cx).unplayable_offline(track.id, cx);
        let table = self
            .handle
            .upgrade()
            .expect("a tabela vive enquanto a página");
        let picked = self.selection.contains(source);
        let click_table = table.clone();
        let right_table = table.clone();
        let menu_table = self.handle.clone();
        let drag = TrackDrag {
            table: self.handle.clone(),
            index,
            title: track.title.clone(),
        };
        // O grupo do hover: o coração aparece com o ponteiro na linha.
        let group = SharedString::from(id.clone());
        let mut row = h_flex()
            .id(id.clone())
            .group(group.clone())
            // Duplo clique toca DA LINHA: play_ids com os ids carregados
            // dela ao fim do carregado (ver play_from). Antes do
            // `test_support()` (o `Observed` não é stateful).
            .on_double_click(move |_, _, cx| table.update(cx, |this, cx| this.play_from(index, cx)))
            // O clique simples escolhe (o duplo já escolheu no 1º clique).
            .on_click(move |event, window, cx| {
                if event.click_count() < 2 {
                    click_table.update(cx, |this, cx| {
                        this.click_row(index, event.modifiers(), window, cx)
                    });
                }
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                right_table.update(cx, |this, cx| this.right_click_row(index, window, cx));
            })
            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .test_support()
            .w_full()
            .h(px(ROW_HEIGHT))
            .items_center()
            .px(px(space::SCALE[2]))
            .gap(px(space::SCALE[4]))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30));
        // Escolhida: o mesmo preenchimento do hover, fixo (a1 §14).
        if picked {
            row = row.bg(tidal.fill_30);
        }
        if greyed {
            row = row.opacity(0.5);
        }
        if missing {
            row = row.child(
                div()
                    .id(format!("{id}-unavailable"))
                    .aria_label(messages::NOT_DOWNLOADED.text())
                    .absolute()
                    .size(px(1.0))
                    .test_support(),
            );
        }
        // 1ª coluna: capa (playlist/Home), o número — que vira o play no
        // hover — ou o ícone de tocando. Com número E capa (a top cheia,
        // T22), o número vai à esquerda da capa, os dois com id de teste.
        let numbered = self.config.covers && self.config.number_with_cover;
        let cover = track
            .album
            .as_ref()
            .and_then(|album| album.cover.as_ref())
            .map(|image| image.url(80, 80));
        if self.config.covers && !numbered {
            row = row.child(cover_image(&cover, ROW_COVER, false, tidal));
        } else if playing {
            row = row.child(
                div().w(px(32.0)).flex_shrink_0().child(
                    div()
                        .id(format!("{id}-playing"))
                        .test_support()
                        .child(icon("audio-lines", 16.0).text_color(tidal.accent))
                        .into_any_element(),
                ),
            );
        } else {
            // O `id` troca o tipo para `Stateful`, então o ramo com número
            // move a célula para dentro do filho com id de teste.
            let cell = div()
                .w(px(32.0))
                .flex_shrink_0()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    with_text_style(div().child(format!("{number}")), typography::PARAGRAPH_10)
                        .text_color(tidal.text_30)
                        .group_hover(group.clone(), |style| style.opacity(0.0)),
                )
                .child(
                    div()
                        .id(format!("{id}-row-play"))
                        .test_support()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("play-filled", 14.0).text_color(tidal.text_10))
                        .opacity(0.0)
                        .group_hover(group.clone(), |style| style.opacity(1.0)),
                );
            if numbered {
                row = row.child(
                    cell.id(format!("{id}-number"))
                        .aria_label(format!("{number}"))
                        .test_support(),
                );
            } else {
                row = row.child(cell);
            }
        }
        if numbered {
            row = row.child(
                div()
                    .id(format!("{id}-cover"))
                    .test_support()
                    .flex_shrink_0()
                    .child(cover_image(&cover, ROW_COVER, false, tidal)),
            );
        }
        // Título (com a versão) + a tag explícita.
        let mut title = track.title.clone();
        if let Some(version) = &track.version {
            title.push_str(&format!(" {version}"));
        }
        let tight = self.tight();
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
        // Artista(s): cada nome abre a rota do artista.
        let artists = track.artists.clone();
        let mut artist_cell = h_flex()
            .map(|cell| {
                if tight {
                    cell.w_full().min_w_0()
                } else {
                    cell.w(px(ARTIST_COL)).flex_shrink_0()
                }
            })
            .items_center()
            .gap(px(space::SCALE[1]))
            .overflow_hidden();
        for (position, artist) in artists.iter().enumerate() {
            if position > 0 {
                artist_cell = artist_cell.child(
                    with_text_style(div().child(", "), typography::PARAGRAPH_10)
                        .text_color(tidal.text_10),
                );
            }
            let router = self.router.clone();
            let route = Route::Artist(artist.id);
            // Sem id (cópia guardada) o nome não leva a lugar nenhum.
            let known = artist.id.0 != 0;
            artist_cell = artist_cell.child(
                with_text_style(
                    div()
                        .id(format!("{prefix}-row-{index}-artist-{position}"))
                        .child(artist.name.clone()),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_10)
                .cursor_pointer()
                .hover(|style| style.text_color(tidal.text_10))
                .overflow_hidden()
                .text_ellipsis()
                .on_click(move |_, _, cx| {
                    if known {
                        router.update(cx, |router, cx| router.open(route.clone(), cx))
                    }
                }),
            );
        }
        if tight {
            row = row.child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(title_cell)
                    .child(artist_cell),
            );
        } else {
            row = row.child(title_cell).child(artist_cell);
        }
        let (show_added, show_added_by) = self.added_columns(cx);
        if !self.view.no_album && !tight {
            let mut album_cell = h_flex()
                .id(format!("{id}-album"))
                .test_support()
                .flex_1()
                .min_w_0()
                .overflow_hidden();
            if let Some(album) = &track.album {
                let router = self.router.clone();
                let route = Route::Album(album.id);
                album_cell = album_cell.child(
                    with_text_style(
                        div()
                            .id(format!("{id}-album-link"))
                            .child(album.title.clone()),
                        typography::PARAGRAPH_10,
                    )
                    .text_color(tidal.text_10)
                    .cursor_pointer()
                    .hover(|style| style.text_color(tidal.text_10))
                    .overflow_hidden()
                    .text_ellipsis()
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(route.clone(), cx))
                    }),
                );
            }
            row = row.child(album_cell);
        }
        // A adição: a data (o 1970 some com a célula) e quem adicionou (a
        // colaborativa); fora do estreito, como o álbum.
        if show_added
            && !tight
            && let Some(added) = display_added(track.date_added.as_deref())
        {
            row = row.child(
                h_flex()
                    .id(format!("{id}-added"))
                    .aria_label(added.clone())
                    .test_support()
                    .w(px(ADDED_ON_COL))
                    .flex_shrink_0()
                    .justify_end()
                    .overflow_hidden()
                    .child(
                        with_text_style(div().child(added), typography::PARAGRAPH_10)
                            .text_color(tidal.text_20)
                            .overflow_hidden()
                            .text_ellipsis(),
                    ),
            );
        }
        if show_added_by
            && !tight
            && let Some(by) = track.added_by.as_deref().filter(|by| !by.is_empty())
        {
            row = row.child(
                h_flex()
                    .id(format!("{id}-added-by"))
                    .aria_label(by)
                    .test_support()
                    .w(px(ADDED_BY_COL))
                    .flex_shrink_0()
                    .justify_end()
                    .overflow_hidden()
                    .child(
                        with_text_style(div().child(by.to_string()), typography::PARAGRAPH_10)
                            .text_color(tidal.text_20)
                            .overflow_hidden()
                            .text_ellipsis(),
                    ),
            );
        }
        row = row.child(self.row_add(&id, index, &track, group.clone(), tidal, window, cx));
        row = row.child(self.row_heart(&id, index, &track, group.clone(), tidal, window, cx));
        // Duração, à direita.
        row = row.child(
            h_flex().w(px(56.0)).flex_shrink_0().justify_end().child(
                with_text_style(
                    div().child(format_duration(track.duration_secs)),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_10),
            ),
        );
        // O menu de contexto da faixa: o `…` e o clique direito abrem o mesmo.
        let menu = TrackMenu {
            track: track.clone(),
            queue_row: None,
            player: self.player.clone(),
            router: self.router.clone(),
            offer_block: false,
            playlist_row: self.playlist_row(source, cx),
        };
        row = row.child(self.row_more(&id, index, group, menu.clone(), tidal, window, cx));
        track_menu::on_right_click_picked(row, menu, move |cx| {
            menu_table
                .upgrade()
                .and_then(|table| table.read(cx).picked_menu(index, cx))
        })
        .into_any_element()
    }

    /// A linha na playlist que a página mostra (para o "Remove from
    /// playlist").
    fn playlist_row(&self, index: usize, cx: &App) -> Option<PlaylistRow> {
        if self.source != TableSource::CurrentRoute {
            return None;
        }
        match self.router.read(cx).current() {
            Route::Playlist(id) => Some(PlaylistRow {
                playlist: id.clone(),
                index,
            }),
            _ => None,
        }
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

    /// O `+` da linha: abre o seletor de playlist ancorado nele. Aparece
    /// com o ponteiro na linha, com o seletor aberto ou com o foco.
    #[allow(clippy::too_many_arguments)]
    fn row_add(
        &mut self,
        row_id: &str,
        index: usize,
        track: &model::Track,
        group: SharedString,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self
            .add_focus
            .entry(index)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let shown = self.menu_open == Some(index) || focus.contains_focused(window, cx);
        let owner = self.handle.clone();
        let tracks = vec![track.clone()];
        div()
            .track_focus(&focus)
            .flex_shrink_0()
            .opacity(if shown { 1.0 } else { 0.0 })
            .group_hover(group, |style| style.opacity(1.0))
            .child(
                Button::new(SharedString::from(format!("{row_id}-add")))
                    .ghost()
                    .tooltip(messages::ADD_TO_PLAYLIST.text())
                    .icon(icon("row-add", 16.0).text_color(tidal.text_30))
                    .h(px(28.0))
                    .w(px(28.0))
                    .p_0()
                    .rounded_full()
                    .dropdown_menu(move |popup, _, cx| playlist_picker::submenu(popup, &tracks, cx))
                    .on_open_change(move |open, _, cx| {
                        owner
                            .update(cx, |this, cx| {
                                this.menu_open = open.then_some(index);
                                cx.notify();
                            })
                            .ok();
                    })
                    .into_any_element(),
            )
            .into_any_element()
    }

    /// O `…` da linha ("More"): abre o menu de contexto da faixa
    /// ancorado nele. Aparece com o ponteiro na linha, com o menu aberto
    /// ou com o foco.
    #[allow(clippy::too_many_arguments)]
    fn row_more(
        &mut self,
        row_id: &str,
        index: usize,
        group: SharedString,
        menu: TrackMenu,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self
            .more_focus
            .entry(index)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let shown = self.menu_open == Some(index) || focus.contains_focused(window, cx);
        let owner = self.handle.clone();
        div()
            .track_focus(&focus)
            .flex_shrink_0()
            .opacity(if shown { 1.0 } else { 0.0 })
            .group_hover(group, |style| style.opacity(1.0))
            .child(track_menu::more_button(
                track_menu::row_trigger(format!("{row_id}-menu-button"), tidal, 16.0),
                menu,
                move |open, cx| {
                    owner
                        .update(cx, |this, cx| {
                            this.menu_open = open.then_some(index);
                            cx.notify();
                        })
                        .ok();
                },
            ))
            .into_any_element()
    }
}

impl TrackTable {
    /// O campo de filtro nasce no 1º quadro (precisa de janela); depois de
    /// a rota mudar o texto volta a vazio.
    fn sync_filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(placeholder) = self.view.filter_placeholder else {
            return;
        };
        if self.filter_input.is_none() {
            self.filter_hint = placeholder.text();
            let hint = self.filter_hint;
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            self._filter = Some(cx.subscribe(&input, |table, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    if text != table.view.filter {
                        table.set_filter(text, cx);
                    }
                }
            }));
            self.filter_input = Some(input);
        }
        // O idioma trocou: o campo guarda o texto de ajuda.
        let hint = placeholder.text();
        if self.filter_hint != hint
            && let Some(input) = &self.filter_input
        {
            self.filter_hint = hint;
            input.update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        if self.clear_input
            && let Some(input) = &self.filter_input
        {
            self.clear_input = false;
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    /// O campo de filtro: largo, 40 de altura (o campo do TIDAL, T30).
    fn filter_field(&self, tidal: &Palette) -> Option<AnyElement> {
        let input = self.filter_input.as_ref()?;
        Some(
            div()
                .id(format!("{}-filter", self.config.prefix))
                .test_support()
                .w_full()
                .h(px(40.0))
                .child(
                    Input::new(input)
                        .id(format!("{}-filter-input", self.config.prefix))
                        .h(px(40.0))
                        .prefix(
                            Icon::new(IconName::Search)
                                .with_size(px(16.0))
                                .text_color(tidal.text_30),
                        )
                        .cleanable(true),
                )
                .into_any_element(),
        )
    }

    /// O cabeçalho de colunas: `#`, Title, Artist, Album (fora da página de
    /// álbum), a adição (data e quem adicionou, quando a lista as pede) e
    /// Duration, com a seta da ordem ativa. A adição não ordena.
    fn column_header(&self, tidal: &Palette, added: (bool, bool)) -> AnyElement {
        let prefix = self.config.prefix;
        let sort = self.view.sort;
        // A coluna que não ordena: o rótulo em maiúsculas, à direita como
        // a célula dela.
        let plain = |slug: &'static str, label: &'static str| {
            h_flex()
                .id(format!("{prefix}-{slug}"))
                .test_support()
                .w_full()
                .items_center()
                .justify_end()
                .child(
                    with_text_style(div().child(tracked_caps(label)), HEAD_CELL)
                        .text_color(tidal.text_20),
                )
        };
        let cell = |slug: &'static str,
                    label: &'static str,
                    column: SortColumn,
                    handle: WeakEntity<Self>| {
            let arrow = match sort {
                Some((active, dir)) if active == column => Some(dir),
                _ => None,
            };
            // Sem ordem, a da lista é a do `#`.
            let lit = arrow.is_some() || (column == SortColumn::Index && sort.is_none());
            let mut cell = h_flex()
                .id(format!("{prefix}-sort-{slug}"))
                .test_support()
                .items_center()
                .gap(px(space::SCALE[1]))
                .cursor_pointer()
                .child(
                    with_text_style(div().child(tracked_caps(label)), HEAD_CELL)
                        .text_color(if lit { tidal.text_10 } else { tidal.text_20 }),
                );
            if let Some(dir) = arrow {
                cell = cell.child(
                    icon(
                        if dir == SortDir::Asc {
                            "arrow-up"
                        } else {
                            "arrow-down"
                        },
                        12.0,
                    )
                    .text_color(tidal.text_10),
                );
            }
            cell.on_click(move |_, _, cx| {
                handle
                    .update(cx, |table, cx| table.sort_by(column, cx))
                    .ok();
            })
        };
        let handle = self.handle.clone();
        let tight = self.tight();
        h_flex()
            .id(format!("{prefix}-header"))
            .test_support()
            .w_full()
            .h(px(36.0))
            .items_center()
            .px(px(space::SCALE[2]))
            .gap(px(space::SCALE[4]))
            .child(div().w(px(32.0)).flex_shrink_0().child(cell(
                "index",
                "#",
                SortColumn::Index,
                handle.clone(),
            )))
            .child(div().flex_1().min_w_0().child(cell(
                "title",
                messages::TITLE_LABEL.text(),
                SortColumn::Title,
                handle.clone(),
            )))
            .when(!tight, |header| {
                header.child(div().w(px(ARTIST_COL)).flex_shrink_0().child(cell(
                    "artist",
                    messages::ARTIST.text(),
                    SortColumn::Artist,
                    handle.clone(),
                )))
            })
            .when(!self.view.no_album && !tight, |header| {
                header.child(div().flex_1().min_w_0().child(cell(
                    "album",
                    messages::ALBUM.text(),
                    SortColumn::Album,
                    handle.clone(),
                )))
            })
            .when(added.0 && !tight, |header| {
                header.child(
                    div()
                        .w(px(ADDED_ON_COL))
                        .flex_shrink_0()
                        .child(plain("col-added", messages::ADDED_ON.text())),
                )
            })
            .when(added.1 && !tight, |header| {
                header.child(
                    div()
                        .w(px(ADDED_BY_COL))
                        .flex_shrink_0()
                        .child(plain("col-added-by", messages::ADDED_BY.text())),
                )
            })
            // Sem título: o `+` e o coração da linha.
            .child(div().w(px(28.0)).flex_shrink_0())
            .child(div().w(px(28.0)).flex_shrink_0())
            .child(
                h_flex()
                    .w(px(56.0))
                    .flex_shrink_0()
                    .justify_end()
                    .child(cell(
                        "duration",
                        messages::COLUMN_TIME.text(),
                        SortColumn::Duration,
                        handle,
                    )),
            )
            .child(div().w(px(28.0)).flex_shrink_0())
            .into_any_element()
    }
}

impl Render for TrackTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_filter_input(window, cx);
        let tidal = cx.tidal().clone();
        let list = self.list(&tidal, window, cx);
        let list = self.keyed(list, cx);
        let field = self.filter_field(&tidal);
        if field.is_none() && !self.view.header {
            return self.measured(list);
        }
        let empty = self.view_active() && self.total(cx) == 0;
        let added = self.added_columns(cx);
        let table = v_flex()
            .w_full()
            .gap(px(space::SCALE[2]))
            .children(field)
            .when(self.view.header, |column| {
                column.child(self.column_header(&tidal, added))
            })
            .child(if empty {
                with_text_style(
                    div()
                        .id(format!("{}-no-match", self.config.prefix))
                        .test_support()
                        .py(px(space::SCALE[6]))
                        .child(messages::NO_FILTER_MATCH.text()),
                    typography::PARAGRAPH_20,
                )
                .text_color(tidal.text_30)
                .into_any_element()
            } else {
                list
            })
            .into_any_element();
        self.measured(table)
    }
}

impl TrackTable {
    /// A tabela está estreita demais para as colunas de artista e álbum?
    fn tight(&self) -> bool {
        self.width.get().is_some_and(|width| width < TIGHT_WIDTH)
    }

    /// A tabela num invólucro que mede a largura dela; cruzar o limite pede
    /// outro quadro.
    fn measured(&self, content: AnyElement) -> AnyElement {
        let width = self.width.clone();
        v_flex()
            .w_full()
            .on_children_prepainted(move |children, window, _| {
                let Some(bounds) = children.first() else {
                    return;
                };
                let next = f32::from(bounds.size.width);
                let was = width.replace(Some(next));
                if was.is_some_and(|was| was < TIGHT_WIDTH) != (next < TIGHT_WIDTH) {
                    window.request_animation_frame();
                }
            })
            .child(content)
            .into_any_element()
    }

    /// A lista com o foco e as teclas dela: setas, Shift+setas, Ctrl+A,
    /// Delete e Esc, só com o foco na lista (o campo de filtro, que fica
    /// fora, guarda as teclas dele).
    fn keyed(&self, list: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let mut context = KeyContext::default();
        context.add(LIST_CONTEXT);
        if !self.selection.is_empty() {
            context.add(PICKED_CONTEXT);
        }
        div()
            .id(format!("{}-keys", self.config.prefix))
            .w_full()
            .key_context(context)
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &PickUp, _, cx| this.step_selection(-1, false, cx)))
            .on_action(cx.listener(|this, _: &PickDown, _, cx| this.step_selection(1, false, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| this.step_selection(-1, true, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| this.step_selection(1, true, cx)))
            .on_action(cx.listener(|this, _: &RemovePicked, _, cx| this.remove_picked(cx)))
            .on_action(cx.listener(|this, _: &ClearPicked, _, cx| this.clear_selection(cx)))
            .child(list)
            .into_any_element()
    }

    /// As linhas da tabela, virtualizadas ou no fluxo.
    fn list(&mut self, tidal: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tidal = tidal.clone();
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
    //! buraco (a fusão é do `WindowedList`, o disparo é da tabela). A rede
    //! é só contra o servidor HTTP local do `tidal`.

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
                    number_with_cover: false,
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
                    number_with_cover: false,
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
