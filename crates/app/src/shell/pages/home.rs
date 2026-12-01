//! A Home: o feed da conta como no desktop do TIDAL — coluna de até
//! 1500px centrada, as 3 abas sempre visíveis (Para você, Seleções,
//! Uploads — esta some com "Ocultar Uploads"), os 5 atalhos do
//! `SHORTCUT_LIST` (senão do snapshot da biblioteca) mais o tile "Minhas
//! músicas", e cada shelf como uma fileira de cards com "View all".
//! Ao fim do feed, as seções finais: **Recently played** e **Top tracks**
//! na tabela compartilhada em forma compacta (sem seção de artistas).
//!
//! Offline-first: o snapshot da conta pinta a página na hora e a resposta
//! viva entra por cima, atrás da geração. Estados: `Loading` → 3 fileiras
//! esqueleto; `Failed` → aviso + "Try again" (falha de rede → o estado
//! vazio offline, sem spinner); `Ready` → o feed. Um card de faixa toca
//! com `Player::play_ids` (sem fila nesta tela); o `…` abre Play (faixa)
//! / Go to (álbum/artista/playlist/mix pelo roteador).
//!
//! Capas só nos tamanhos válidos do TIDAL (recon §6): álbum/faixa/vídeo
//! 320, artista 320, playlist quadrada 320, promo 550x400 (único), mix é
//! URL pronta.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};
use tidalgpui_model as model;
use tidalgpui_tidal::pages::HomeFeed;

use crate::account_cache::AccountCache;
use crate::messages;
use crate::pages::store::{HomeData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shell::item_menu::Subject;
use crate::shell::offline;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

use super::cards::{self, CardView};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};

/// Teto da coluna do feed (recon §2: 1500px, centrado na página).
const FEED_CAP: f32 = 1500.0;
/// Quantas entradas do "Recently played" a seção final mostra.
const RECENTS_LIMIT: u32 = 20;
/// Altura do tile de atalho.
const TILE_HEIGHT: f32 = 60.0;
/// Capa do tile de atalho.
const TILE_ART: f32 = 44.0;
/// Colunas da grade de atalhos.
const TILE_COLUMNS: usize = 3;
/// Os atalhos da fonte (feed ou biblioteca): os 5 primeiros — o sexto
/// tile é sempre "Minhas músicas", que abre as curtidas.
const SHORTCUT_LIMIT: usize = 5;
/// Fileiras esqueleto enquanto a Home carrega (recon §2: 3).
const SKELETON_SHELVES: usize = 3;

/// Rótulo de aba: 14/22 w500.
const TAB_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Título do card: 14/22 w500.
const CARD_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Subtítulo do card: 12/18 w400.
const CARD_SUBTITLE: typography::TextStyle = typography::PARAGRAPH_10;

/// A aba da Home ativa: Para você (`home/feed/static`), Seleções
/// (`home/feed/editorial`) e Uploads (`home/feed/uploads`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HomeTab {
    ForYou,
    StaffPicks,
    Uploads,
}

impl HomeTab {
    /// O feed da aba — `None` para o Para você, que já pinta com a carga
    /// da Home.
    fn feed(self) -> Option<HomeFeed> {
        match self {
            Self::ForYou => None,
            Self::StaffPicks => Some(HomeFeed::Editorial),
            Self::Uploads => Some(HomeFeed::Uploads),
        }
    }
}

/// A Home: observa o armazenamento de páginas e despacha a rota
/// `Home` — cache-first, resposta viva por cima, offline blank sem cache.
pub struct HomeView {
    session: Entity<Session>,
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    settings: Entity<Settings>,
    /// Os diretórios do app (o snapshot da biblioteca alimenta os
    /// atalhos de fallback); `None` quando o sistema não deu.
    dirs: Option<AppDirs>,
    tab: HomeTab,
    /// As seções finais: "Recently played" e "Top tracks", na tabela
    /// compartilhada em forma compacta. `None` enquanto carregam.
    recent_table: Entity<TrackTable>,
    top_table: Entity<TrackTable>,
    recent_count: usize,
    top_count: usize,
    /// A geração das seções finais em voo.
    sections_era: u64,
    /// A conta dona das seções finais carregadas: trocou de conta (ou
    /// saiu), as seções caem e a próxima conta recomeça do zero — o
    /// dado de uma conta nunca sobra na tela da outra.
    account_id: Option<String>,
    /// O snapshot da biblioteca em memória (os atalhos de fallback): lido
    /// do disco UMA vez por conta, nunca a cada render — a resposta viva
    /// da Home (geração nova) o renova.
    library: Option<Vec<model::Playlist>>,
    /// A conta dona do snapshot em memória.
    library_for: Option<String>,
    /// A geração da resposta viva da Home que renovou o snapshot por
    /// último.
    library_generation: Option<u64>,
    _tasks: Vec<Task<()>>,
    /// Re-renderiza quando os dados da página mudam (cache → vivo → …).
    _pages: Subscription,
    /// Re-renderiza quando a rota muda.
    _router: Subscription,
    /// Re-renderiza quando a sessão muda (login chega depois da janela).
    _session: Subscription,
    /// Re-renderiza quando os ajustes mudam ("Ocultar Uploads" tira a
    /// aba).
    _settings: Subscription,
    /// Re-renderiza quando as tabelas das seções finais mudam.
    _recent_table: Subscription,
    _top_table: Subscription,
}

impl HomeView {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let pages_sub = cx.observe(&pages, |this, _, cx| this.pages_changed(cx));
        let router_sub = cx.observe(&router, |_, _, cx| cx.notify());
        let settings_sub = cx.observe(&settings, |_, _, cx| cx.notify());
        let recent_table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "home-recently",
                    layout: TableLayout::Compact,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let top_table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "home-top",
                    layout: TableLayout::Compact,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let recent_sub = cx.observe(&recent_table, |_, _, cx| cx.notify());
        let top_sub = cx.observe(&top_table, |_, _, cx| cx.notify());
        let session_sub = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            router,
            pages,
            player,
            settings,
            dirs,
            tab: HomeTab::ForYou,
            recent_table,
            top_table,
            recent_count: 0,
            top_count: 0,
            sections_era: 0,
            account_id: None,
            library: None,
            library_for: None,
            library_generation: None,
            _tasks: Vec::new(),
            _pages: pages_sub,
            _router: router_sub,
            _session: session_sub,
            _settings: settings_sub,
            _recent_table: recent_sub,
            _top_table: top_sub,
        };
        this.session_changed(cx);
        this
    }

    /// A sessão mudou: as seções finais são da conta corrente — trocou
    /// de conta (entrou outra, ou saiu), elas caem e a conta nova recomeça
    /// do zero; a MESMA conta seguida não re-pede (a observação dispara
    /// para mais que trocas de estado).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        };
        if self.account_id.as_deref() == account.as_deref() {
            return;
        }
        self.account_id = account.clone();
        // O que é de uma conta não sobra para a outra: as seções caem, a
        // geração mata as respostas em voo e a próxima conta re-pede.
        self.sections_era = self.sections_era.wrapping_add(1);
        self.recent_count = 0;
        self.top_count = 0;
        self.library = None;
        self.library_for = None;
        self.recent_table
            .update(cx, |table, cx| table.set_owned(Vec::new(), cx));
        self.top_table
            .update(cx, |table, cx| table.set_owned(Vec::new(), cx));
        if account.is_some() {
            self.fetch_sections(cx);
        }
        cx.notify();
    }

    /// O armazenamento mudou: quando a resposta VIVA da Home chega
    /// (geração nova), o snapshot da biblioteca pode ter sido gravado
    /// junto (a sidebar salva o dela ao vivo) — os atalhos de fallback
    /// releem UMA vez na próxima render, não a cada render.
    fn pages_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(Loadable::Ready {
            generation: page_generation,
            ..
        }) = self.pages.read(cx).page(&Route::Home)
            && self.library_generation != Some(*page_generation)
        {
            self.library_generation = Some(*page_generation);
            self.library = None;
            self.library_for = None;
        }
        cx.notify();
    }

    /// Pede as seções finais no runtime e aplica pela geração.
    fn fetch_sections(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.sections_era = self.sections_era.wrapping_add(1);
        let era = self.sections_era;
        let load = crate::runtime::spawn(async move {
            let mut played = Vec::new();
            let recents = api
                .recently_played(RECENTS_LIMIT)
                .await
                .map(|items| {
                    items
                        .into_iter()
                        .filter_map(|item| match item {
                            model::RecentItem::Track(track, _) => Some(track),
                            model::RecentItem::Playlist(playlist, _) => {
                                played.push(playlist.id);
                                None
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let top = api.user_top_tracks().await.unwrap_or_default();
            // Sem seção de artistas: nada de `favorites/artists`.
            (recents, played, top)
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok((recents, played, top)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.sections_era != era {
                    return;
                }
                // A sidebar ordena as playlists também pelo que o TIDAL diz.
                if let Some(playlists) = crate::playlists::shared(cx) {
                    playlists.update(cx, |playlists, cx| playlists.note_history(played, cx));
                }
                let recent_count = recents.len();
                let top_count = top.len();
                this.recent_table
                    .update(cx, |table, cx| table.set_owned(recents, cx));
                this.top_table
                    .update(cx, |table, cx| table.set_owned(top, cx));
                this.recent_count = recent_count;
                this.top_count = top_count;
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// O "tentar de novo" do aviso de falha: re-emite a Home (geração
    /// nova, pedido novo).
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::Home, cx));
    }

    /// As seções finais como os testes leem (recentes e top tracks de
    /// UMA conta — nunca sobra o de outra).
    #[cfg(test)]
    pub(crate) fn sections_snapshot(
        &self,
        cx: &gpui_kit::App,
    ) -> (Vec<model::Track>, Vec<model::Track>) {
        (
            self.recent_table.read(cx).owned().to_vec(),
            self.top_table.read(cx).owned().to_vec(),
        )
    }

    /// Aba clicada: troca a aba e garante as shelves dela (Seleções e
    /// Uploads carregam o seu feed sob demanda, uma vez).
    fn select_tab(&mut self, tab: HomeTab, cx: &mut Context<Self>) {
        self.tab = tab;
        if let Some(feed) = tab.feed() {
            self.pages
                .update(cx, |pages, cx| pages.ensure_home_tab(feed, cx));
        }
        cx.notify();
    }

    /// O "tentar de novo" do aviso de falha de uma aba: pede o feed dela
    /// outra vez.
    fn retry_tab(&mut self, feed: HomeFeed, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_home_tab(feed, cx));
    }

    /// O feed: a barra de abas (sempre visível), os atalhos e as shelves
    /// da aba ativa — cada aba mostra o seu feed. Os atalhos e as seções
    /// finais (Recently played, Top tracks) são do Para você; Seleções e
    /// Uploads mostram só as shelves delas.
    fn feed(&mut self, home: &HomeData, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let hide_uploads = self.settings.read(cx).hide_uploads_tab;
        // Com Uploads oculto, a aba some e a tela volta ao Para você.
        let tab = if hide_uploads && self.tab == HomeTab::Uploads {
            HomeTab::ForYou
        } else {
            self.tab
        };
        let shelves: &[model::Shelf] = match tab {
            HomeTab::ForYou => &home.shelves,
            HomeTab::StaffPicks => home.editorial.as_deref().unwrap_or(&[]),
            HomeTab::Uploads => home.uploads.as_deref().unwrap_or(&[]),
        };
        let mut column = v_flex()
            .id("home-feed")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[8]));
        column = column.child(self.tab_bar(tab, hide_uploads, tidal, cx));
        // Seleções e Uploads carregam sob demanda: sem dado, o render pede
        // (a falha mostra o aviso com o tentar de novo, nunca o esqueleto
        // eterno).
        if let Some(feed) = tab.feed() {
            let missing = match feed {
                HomeFeed::Static => false,
                HomeFeed::Editorial => home.editorial.is_none(),
                HomeFeed::Uploads => home.uploads.is_none(),
            };
            if missing {
                if let Some(notice) = self.pages.read(cx).home_tab_failed(feed) {
                    return column
                        .child(self.tab_failed(feed, notice, tidal, cx))
                        .into_any_element();
                }
                if !self.pages.read(cx).home_tab_in_flight(feed) {
                    self.pages
                        .update(cx, |pages, cx| pages.ensure_home_tab(feed, cx));
                }
                return column.child(skeleton_shelves(tidal)).into_any_element();
            }
        }
        let for_you = tab == HomeTab::ForYou;
        if for_you {
            column = column.child(self.shortcuts(shelves, tidal, cx));
        }
        for (index, shelf) in shelves.iter().enumerate() {
            // O módulo de atalhos é a grade do topo, não uma shelf.
            if shelf.layout == model::ShelfLayout::Shortcuts {
                continue;
            }
            if let Some(row) = self.shelf_row(index, shelf, tidal, cx) {
                column = column.child(row);
            }
        }
        // As seções finais são do Para você: Recently played e Top tracks
        // na tabela compartilhada, forma compacta (sem Top artists — T4).
        if for_you {
            let recent_table = self.recent_table.clone();
            let top_table = self.top_table.clone();
            let recent_count = self.recent_count;
            let top_count = self.top_count;
            if recent_count > 0 {
                column = column.child(self.track_section(
                    "home-recently-section",
                    messages::RECENTLY_PLAYED.text(),
                    &recent_table,
                    tidal,
                ));
            }
            if top_count > 0 {
                column = column.child(self.track_section(
                    "home-top-section",
                    messages::TOP_TRACKS.text(),
                    &top_table,
                    tidal,
                ));
            }
        }
        if shelves
            .iter()
            .all(|shelf| shelf.layout == model::ShelfLayout::Shortcuts || shelf.items.is_empty())
        {
            column = column.child(
                with_text_style(
                    div().child(messages::NOTHING_HERE.text()),
                    typography::PARAGRAPH_20,
                )
                .id("home-empty")
                .test_support()
                .text_color(tidal.text_30),
            );
        }
        column.into_any_element()
    }

    /// O aviso de falha de uma aba da Home: o aviso legível e o botão de
    /// tentar de novo (o padrão da falha da Home principal).
    fn tab_failed(
        &mut self,
        feed: HomeFeed,
        notice: String,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .id("home-tab-failed")
            .test_support()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[3]))
            .py(px(space::SCALE[10]))
            .child(
                with_text_style(div().child(notice), typography::PARAGRAPH_20)
                    .text_color(tidal.text_20),
            )
            .child(
                Button::new("home-tab-retry")
                    .rounded(px(radius::PILL))
                    .ghost()
                    .label(messages::TRY_AGAIN.text())
                    .on_click(cx.listener(move |this, _, _, cx| this.retry_tab(feed, cx))),
            )
            .into_any_element()
    }

    /// Uma seção final da Home: título + a tabela de faixas compacta.
    fn track_section(
        &mut self,
        id: &'static str,
        title: &'static str,
        table: &Entity<TrackTable>,
        tidal: &Palette,
    ) -> AnyElement {
        v_flex()
            .id(id)
            .test_support()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(
                with_text_style(div().child(title), typography::HEADING_20)
                    .text_color(tidal.text_10),
            )
            .child(table.clone())
            .into_any_element()
    }

    /// A barra de abas Para você / Seleções / Uploads — sempre visível;
    /// Uploads some com "Ocultar Uploads".
    fn tab_bar(
        &mut self,
        active: HomeTab,
        hide_uploads: bool,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut bar = h_flex()
            .id("home-tabs")
            .test_support()
            .gap(px(space::SCALE[4]))
            .child(tab_button(
                "home-tab-for-you",
                messages::FOR_YOU.text(),
                active == HomeTab::ForYou,
                HomeTab::ForYou,
                tidal,
                cx,
            ))
            .child(tab_button(
                "home-tab-staff-picks",
                messages::STAFF_PICKS.text(),
                active == HomeTab::StaffPicks,
                HomeTab::StaffPicks,
                tidal,
                cx,
            ));
        if !hide_uploads {
            bar = bar.child(tab_button(
                "home-tab-uploads",
                messages::UPLOADS_TAB.text(),
                active == HomeTab::Uploads,
                HomeTab::Uploads,
                tidal,
                cx,
            ));
        }
        bar.into_any_element()
    }

    /// Os atalhos: os 5 primeiros do módulo `SHORTCUT_LIST` do feed (sem
    /// ele, do snapshot da biblioteca, o cache da sidebar) e o tile
    /// "Minhas músicas", que abre as curtidas. Enquanto carrega, nada —
    /// os tiles nunca trocam no meio.
    fn shortcuts(
        &mut self,
        shelves: &[model::Shelf],
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut tiles: Vec<CardView> = match shelves
            .iter()
            .find(|shelf| shelf.layout == model::ShelfLayout::Shortcuts && !shelf.items.is_empty())
        {
            Some(shelf) => shelf
                .items
                .iter()
                .filter_map(|card| cards::describe(&card.item))
                .take(SHORTCUT_LIMIT)
                .collect(),
            None => self.library_tiles(cx),
        };
        tiles.truncate(SHORTCUT_LIMIT);
        tiles.push(liked_tile());
        let mut grid = v_flex()
            .id("home-shortcuts")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]));
        for (row_no, row) in tiles.chunks(TILE_COLUMNS).enumerate() {
            let mut line = h_flex().w_full().gap(px(space::SCALE[2]));
            for (col, tile) in row.iter().enumerate() {
                line = line.child(self.tile(row_no * TILE_COLUMNS + col, tile, tidal));
            }
            grid = grid.child(line);
        }
        grid.into_any_element()
    }

    /// Um tile de atalho: capa 44, título e subtítulo; o clique abre a
    /// rota do seu caminho. O das curtidas leva o degradê com o coração
    /// no lugar da capa.
    fn tile(&mut self, index: usize, tile: &CardView, tidal: &Palette) -> AnyElement {
        // As curtidas: o degradê com o coração; o resto, a capa do item.
        let art = if tile.route == Some(Route::LikedSongs) {
            cards::liked_cover(TILE_ART)
        } else {
            cards::cover_image(&tile.cover, TILE_ART, tile.round, tidal)
        };
        let mut el = h_flex()
            .id(format!("shortcut-tile-{index}"))
            .test_support()
            .flex_1()
            .min_w_0()
            .h(px(TILE_HEIGHT))
            .items_center()
            .gap(px(space::SCALE[3]))
            .px(px(space::SCALE[2]))
            .rounded(px(radius::SMALL))
            .bg(tidal.surface_10)
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30))
            .child(art)
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(tile.title.clone()), CARD_TITLE)
                            .text_color(tidal.text_10)
                            .overflow_hidden()
                            .text_ellipsis(),
                    )
                    .child(
                        with_text_style(div().child(tile.subtitle.clone()), CARD_SUBTITLE)
                            .text_color(tidal.text_30)
                            .overflow_hidden()
                            .text_ellipsis(),
                    ),
            );
        if let Some(route) = &tile.route {
            let router = self.router.clone();
            let route = route.clone();
            el = el.on_click(move |_, _, cx| router.update(cx, |r, cx| r.open(route.clone(), cx)));
        }
        el.into_any_element()
    }

    /// Os atalhos de fallback: as 5 primeiras playlists do snapshot da
    /// biblioteca da conta (o sexto tile é "Minhas músicas"). O snapshot
    /// vive NA MEMÓRIA — lido do disco UMA vez por conta (e renovado
    /// quando a resposta viva da Home chega), nunca a cada render.
    fn library_tiles(&mut self, cx: &mut Context<Self>) -> Vec<CardView> {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        };
        let Some(dirs) = &self.dirs else {
            return Vec::new();
        };
        let Some(account) = account else {
            return Vec::new();
        };
        // Uma leitura por conta — o carimbo `library_for` segura as
        // renders seguintes.
        if self.library_for.as_deref() != Some(account.as_str()) {
            self.library = AccountCache::new(dirs, &account).load_library();
            self.library_for = Some(account);
        }
        self.library
            .clone()
            .unwrap_or_default()
            .into_iter()
            .take(SHORTCUT_LIMIT)
            .map(|playlist| CardView {
                cover: playlist
                    .square_image
                    .as_ref()
                    .or(playlist.image.as_ref())
                    .map(cards::cover_url),
                round: false,
                wide: false,
                subject: Some(Subject::playlist(&playlist)),
                title: playlist.title,
                subtitle: playlist
                    .creator_name
                    .unwrap_or_else(|| messages::PLAYLIST.text().into()),
                route: Some(Route::Playlist(playlist.id)),
                play: None,
                video: None,
            })
            .collect()
    }

    /// Uma shelf como fileira de cards — ou como grade compacta 3x3 quando
    /// o módulo é `COMPACT_GRID_CARD`: o módulo compartilhado
    /// ([`super::cards`]) desenha — cabeçalho (título + "View all"), a
    /// linha rolável ou a grade, e o esqueleto das preguiçosas; o prefixo
    /// `home` mantém os ids dos testes da Home.
    fn shelf_row(
        &mut self,
        index: usize,
        shelf: &model::Shelf,
        tidal: &Palette,
        cx: &gpui_kit::App,
    ) -> Option<AnyElement> {
        if shelf.layout == model::ShelfLayout::Compact {
            return cards::compact_section(
                "home",
                index,
                shelf,
                &self.router,
                &self.player,
                tidal,
                cx,
            );
        }
        cards::shelf_section("home", index, shelf, &self.router, &self.player, tidal)
    }
}

impl Render for HomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let state = self.pages.read(cx).page(&Route::Home).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton_shelves(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank(&tidal)
                } else {
                    v_flex()
                        .id("home-failed")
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
                            Button::new("home-retry")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match data {
                PageData::Home(home) => self.feed(home, &tidal, cx),
                // A rota Home só traz `PageData::Home`.
                _ => skeleton_shelves(&tidal),
            },
        };
        v_flex()
            .id("home")
            .test_support()
            .w_full()
            .max_w(px(FEED_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// O tile "Minhas músicas": sem capa (o degradê com o coração sai no
/// lugar, em [`HomeView::tile`]) e com a rota das curtidas.
fn liked_tile() -> CardView {
    CardView {
        cover: None,
        round: false,
        subject: None,
        title: messages::MY_MUSIC.text().into(),
        subtitle: String::new(),
        route: Some(Route::LikedSongs),
        play: None,
        video: None,
        wide: false,
    }
}

/// Um botão de aba da Home.
fn tab_button(
    id: &'static str,
    label: &'static str,
    active: bool,
    tab: HomeTab,
    tidal: &Palette,
    cx: &mut Context<HomeView>,
) -> AnyElement {
    h_flex()
        .id(id)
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
        .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
        .child(with_text_style(div().child(label), TAB_LABEL))
        .into_any_element()
}

/// As 3 fileiras esqueleto enquanto a Home carrega (recon §2).
fn skeleton_shelves(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("home-skeletons")
        .w_full()
        .gap(px(space::SCALE[8]))
        .children(
            (0..SKELETON_SHELVES)
                .map(|index| cards::skeleton_row("home", &index.to_string(), tidal)),
        )
        .into_any_element()
}

/// O estado vazio offline (sem cache): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("home-offline")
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
                div().child(messages::HOME_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("home-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `home_cache_then_live_wins` (janela real, rede só no servidor local
    //! do `tidal`): o snapshot da conta pinta as shelves na hora, a
    //! resposta viva com outras shelves entra por cima, e uma resposta
    //! viva atrasada de geração VELHA é descartada.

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
    use tidalgpui_model as model;
    use tidalgpui_model::AudioQuality;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory};

    use crate::account_cache::{AccountCache, Cache, HomeSnapshot};
    use crate::player::Player;
    use crate::router::Route;
    use crate::session::tests::{USER_JSON, endpoints, local_server, until};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// O grant no cofre, válido por uma hora: o restore não refresca.
    fn grant_json() -> String {
        let expires = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
            + 3600;
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#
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

    /// Diretórios de teste isolados por teste (o cache de conta mora neles).
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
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

    /// A fábrica de saída falsa do teste (o player não toca nada aqui).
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

    /// Liga o kit uma vez por app de teste (duas janelas no mesmo teste não
    /// religam), abre a janela real com o `Shell` e devolve o handle.
    fn open_shell(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
    ) -> (AnyWindowHandle, Entity<Shell>) {
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1200.), px(800.)),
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

    /// Espera o elemento com o id dado aparecer na janela (renderiza de novo
    /// a cada passo de 10 ms).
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

    /// Um feed v2 com uma shelf de título dado e um card de playlist.
    fn feed_json(shelf_title: &str) -> String {
        format!(
            r#"{{"page":{{"cursor":null}},"items":[{{"type":"HORIZONTAL_LIST","title":"{shelf_title}","items":[{{"type":"PLAYLIST","data":{{"uuid":"bbbbbbbb-0000-4000-8000-000000000004","title":"Sample Pick","squareImage":"cccc1111-2222-3333-4444-555566667780","numberOfTracks":30,"duration":1800}}}}]}}]}}"#
        )
    }

    /// Uma shelf com título e um card de playlist (renderiza na tela).
    fn shelf_with_playlist(title: &str) -> model::Shelf {
        model::Shelf {
            title: Some(title.into()),
            layout: model::ShelfLayout::Cards,
            items: vec![model::ShelfCard {
                item: model::ShelfItem::Playlist(model::Playlist {
                    id: model::PlaylistId("bbbbbbbb-0000-4000-8000-000000000004".into()),
                    title: "Sample Pick".into(),
                    description: None,
                    creator_name: None,
                    image: None,
                    square_image: Some(model::Image("cccc1111-2222-3333-4444-555566667780".into())),
                    number_of_tracks: 30,
                    duration_secs: 1800,
                    last_updated: None,
                    public: None,
                    followers: None,
                }),
                marks: Vec::new(),
            }],
            more: None,
            header_title: None,
            header_cover: None,
        }
    }

    /// Grava o snapshot da Home da conta direto no disco (como a sessão
    /// anterior deixou).
    fn write_home_snapshot(dirs: &AppDirs, account: &str, snapshot: HomeSnapshot) {
        let path = AccountCache::home_dir(dirs, account);
        std::fs::create_dir_all(path.parent().expect("diretório do snapshot"))
            .expect("cria o diretório do cache");
        std::fs::write(
            &path,
            serde_json::to_vec(&Cache::new(account, snapshot)).expect("serializa"),
        )
        .expect("grava o snapshot de Home");
    }

    #[gpui_kit::test]
    async fn home_cache_then_live_wins(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        // 1) Cache → vivo: o snapshot pinta, a resposta viva (atrasada,
        // com outra shelf) entra por cima.
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Live shelf"))
                .with_delay(Duration::from_millis(1200)),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        let (_dir, dirs) = test_dirs();
        write_home_snapshot(
            &dirs,
            "12345678",
            HomeSnapshot {
                shelves: vec![shelf_with_playlist("Cache shelf")],
            },
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (window, _shell) = open_shell(cx, session, player, dirs);

        // O cache pinta na hora — a shelf do snapshot aparece na janela.
        until_visible(cx, window, "home-shelf-0-cache-shelf").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-shelf-0-live-shelf").is_none(),
                "a shelf viva ainda não chegou (resposta atrasada)"
            );
        })
        .unwrap();

        // A resposta viva chega e entra por cima (mesma geração).
        until_visible(cx, window, "home-shelf-0-live-shelf").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-shelf-0-cache-shelf").is_none(),
                "o cache saiu da tela"
            );
        })
        .unwrap();
        assert_eq!(
            gets_to(&server, "/v2/home/feed/static").len(),
            1,
            "uma única resposta viva"
        );

        // 2) Geração velha descartada: sem cache, dois pedidos (a
        // re-emissão enquanto carrega), a resposta lenta perde.
        let server2 = local_server();
        server2.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server2.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Stale shelf"))
                .with_delay(Duration::from_millis(700)),
        );
        server2.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Fresh shelf")),
        );
        server2.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        let (_dir2, dirs2) = test_dirs();
        let session2 = signed_in_session(cx, &server2).await;
        let player2 = test_player(cx, &session2);
        let (window2, shell2) = open_shell(cx, session2, player2, dirs2);
        let pages2 = shell2.read_with(cx, |shell, _| shell.pages().clone());

        // A primeira carga (geração 1) sai e fica lenta no servidor...
        until(cx, Duration::from_secs(3), || {
            !gets_to(&server2, "/v2/home/feed/static").is_empty()
        })
        .await;
        // ...e a re-emissão (geração 2, como o voltar/avançar faz) vence
        // com a resposta rápida.
        pages2.update(cx, |pages, cx| pages.ensure_loaded(&Route::Home, cx));
        until_visible(cx, window2, "home-shelf-0-fresh-shelf").await;

        // A resposta lenta da geração 1 chega agora — e é descartada.
        cx.executor().timer(Duration::from_millis(1000)).await;
        cx.update_window(window2, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-shelf-0-fresh-shelf").is_some(),
                "a geração viva segue na tela"
            );
            assert!(
                window.try_find("home-shelf-0-stale-shelf").is_none(),
                "a resposta atrasada da geração velha não sobrescreveu"
            );
        })
        .unwrap();
        assert_eq!(
            gets_to(&server2, "/v2/home/feed/static").len(),
            2,
            "a carga original e a re-emissão, nada mais"
        );
    }

    /// Clica no elemento com o id dado e deixa a fila do executor rodar.
    fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// `home_tabs_switch_feeds` (D1): a barra de abas está sempre visível
    /// com Para você, Seleções e Uploads; trocar de aba troca as shelves
    /// (cada aba carrega o seu feed sob demanda); Uploads some com
    /// "Ocultar Uploads"; a resposta atrasada da aba anterior não
    /// sobrescreve a atual.
    #[gpui_kit::test]
    async fn home_tabs_switch_feeds(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("For shelf")),
        );
        // Seleções chega atrasada; Uploads é rápida.
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf"))
                .with_delay(Duration::from_millis(700)),
        );
        // A segunda resposta de Seleções (o pedido refeito depois do
        // descarte da atrasada) é rápida.
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf")),
        );
        server.on(
            "GET",
            "/v2/home/feed/uploads",
            ScriptedResponse::json(200, &feed_json("Upload shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, &recent_json(31, "Recent Song")),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, &top_json(32, "Top Song")),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let settings = shell.read_with(cx, |shell, _| shell.settings().clone());
        // "Ocultar Uploads" vem ligado por padrão: mostra a aba primeiro.
        settings.update(cx, |settings, _| {
            settings
                .set_hide_uploads_tab(false, None)
                .expect("mostra Uploads");
        });
        cx.run_until_parked();

        // A barra está sempre visível, com as 3 abas; o Para você pinta.
        until_visible(cx, window, "home-tabs").await;
        until_visible(cx, window, "home-tab-for-you").await;
        until_visible(cx, window, "home-tab-staff-picks").await;
        until_visible(cx, window, "home-tab-uploads").await;
        until_visible(cx, window, "home-shelf-0-for-shelf").await;

        // Troca para Seleções (lenta) e logo para Uploads (rápida).
        click(cx, window, "home-tab-staff-picks");
        click(cx, window, "home-tab-uploads");
        until_visible(cx, window, "home-shelf-0-upload-shelf").await;

        // A resposta atrasada da aba anterior não sobrescreve a atual.
        cx.executor().timer(Duration::from_millis(1000)).await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-shelf-0-upload-shelf").is_some(),
                "Uploads segue na tela"
            );
            assert!(
                window.try_find("home-shelf-0-editorial-shelf").is_none(),
                "a resposta atrasada da aba anterior não entrou"
            );
        })
        .unwrap();
        assert_eq!(gets_to(&server, "/v2/home/feed/editorial").len(), 1);
        assert_eq!(gets_to(&server, "/v2/home/feed/uploads").len(), 1);

        // "Ocultar Uploads" tira a aba; mostrar traz de volta.
        settings.update(cx, |settings, _| {
            settings
                .set_hide_uploads_tab(true, None)
                .expect("esconde Uploads");
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-tab-uploads").is_none(),
                "Uploads some com Ocultar Uploads"
            );
            assert!(window.try_find("home-tab-for-you").is_some());
            assert!(window.try_find("home-tab-staff-picks").is_some());
        })
        .unwrap();
        settings.update(cx, |settings, _| {
            settings
                .set_hide_uploads_tab(false, None)
                .expect("mostra Uploads");
        });
        until_visible(cx, window, "home-tab-uploads").await;

        // A aba já carregada não pede de novo.
        click(cx, window, "home-tab-uploads");
        until_visible(cx, window, "home-shelf-0-upload-shelf").await;
        assert_eq!(
            gets_to(&server, "/v2/home/feed/uploads").len(),
            1,
            "aba carregada não re-pede"
        );

        // Cada feed grava só no seu slot: a resposta de Seleções entrou
        // mesmo com Uploads na tela — voltar a Seleções pinta na hora,
        // sem pedir de novo.
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;
        assert_eq!(
            gets_to(&server, "/v2/home/feed/editorial").len(),
            1,
            "cada feed grava só no seu slot"
        );
    }

    /// `home_final_sections_render`: "Recently played" e "Top tracks"
    /// aparecem ao fim do feed, na tabela compacta — com as linhas
    /// tocáveis da tabela.
    #[gpui_kit::test]
    async fn home_final_sections_render(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Live shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        // As seções finais: um item de faixa no recently-played e
        // uma faixa no top tracks.
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(
                200,
                r#"{"items":[{"type":"track","item":{"id":31,"title":"Recent Song","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}],"album":{"id":1,"title":"Album Um"}},"playedAt":"2026-11-27T10:00:00Z"}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"id":32,"title":"Top Song","duration":210,"artists":[{"id":8847,"name":"Daft Punk"}],"album":{"id":1,"title":"Album Um"}}]}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player, dirs);

        // O feed renderiza e as seções finais aparecem com as linhas.
        until_visible(cx, window, "home-shelf-0-live-shelf").await;
        until_visible(cx, window, "home-recently-section").await;
        until_visible(cx, window, "home-recently-row-0").await;
        until_visible(cx, window, "home-top-section").await;
        until_visible(cx, window, "home-top-row-0").await;
    }

    /// `home_top_artists_section_gone`: mesmo com o feed trazendo
    /// "Your listen history" e a conta seguindo artistas, a Home não
    /// renderiza a seção de artistas nem pede os favoritos.
    #[gpui_kit::test]
    async fn home_top_artists_section_gone(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Your listen history")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, &recent_json(31, "Recent Song")),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, &top_json(32, "Top Song")),
        );
        // A conta segue um artista — a Home não pode pedir nem mostrar.
        server.on(
            "GET",
            "/v1/users/12345678/favorites/artists",
            ScriptedResponse::json(200, &artists_json(11, "Artist A")),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player, dirs);

        // O feed e as seções de faixas carregam...
        until_visible(cx, window, "home-shelf-0-your-listen-history").await;
        until_visible(cx, window, "home-recently-section").await;
        until_visible(cx, window, "home-top-section").await;
        // ...mas a seção de artistas nunca aparece nem é pedida.
        cx.executor().timer(Duration::from_millis(300)).await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-top-artists-section").is_none(),
                "a Home não mostra Artistas mais ouvidos"
            );
        })
        .unwrap();
        assert!(
            gets_to(&server, "/v1/users/12345678/favorites/artists").is_empty(),
            "a Home não pede os artistas favoritos"
        );
    }

    /// `home_offline_blank_without_cache`: sem cache e sem rede, a Home
    /// mostra o estado vazio offline (texto curto, sem spinner) — e não o
    /// aviso de falha com retry.
    #[gpui_kit::test]
    async fn home_offline_blank_without_cache(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = signed_in_session(cx, &server).await;
        // A rede cai: a porta do servidor fecha (conexão recusada).
        drop(server);
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player, dirs);

        until_visible(cx, window, "home-offline").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-failed").is_none(),
                "offline sem cache não mostra o aviso de falha"
            );
            assert!(
                window.try_find("home-skeleton-0").is_none(),
                "sem spinner/esqueleto rodando para sempre"
            );
        })
        .unwrap();
    }

    /// A página de `me/player/recently-played` com uma faixa (o mesmo
    /// caminho serve as duas contas: a fila do script responde A, B).
    fn recent_json(track_id: u64, title: &str) -> String {
        format!(
            r#"{{"items":[{{"type":"track","item":{{"id":{track_id},"title":"{title}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}],"album":{{"id":1,"title":"Album Um"}}}},"playedAt":"2026-11-27T10:00:00Z"}}]}}"#
        )
    }

    /// A página de `me/toptracks` com uma faixa.
    fn top_json(track_id: u64, title: &str) -> String {
        format!(
            r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"id":{track_id},"title":"{title}","duration":210,"artists":[{{"id":8847,"name":"Daft Punk"}}],"album":{{"id":1,"title":"Album Um"}}}}]}}"#
        )
    }

    /// A página de artistas favoritos com um artista (o caminho é por
    /// conta: cada uma tem a sua resposta; os favoritos vêm embrulhados
    /// em `{item}`, como os curtidos).
    fn artists_json(artist_id: u64, name: &str) -> String {
        format!(
            r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"item":{{"id":{artist_id},"name":"{name}"}}}}]}}"#
        )
    }

    /// O grant no cofre para a conta dada (id do usuário), válido por uma
    /// hora: o restore não refresca.
    fn grant_json_user(user_id: u64) -> String {
        let expires = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
            + 3600;
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires},"user_id":{user_id},"country_code":"BR","scope":"r_usr"}}}}"#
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

    /// `home_sections_reset_between_accounts`: o que a conta A carregou
    /// nas seções finais NÃO sobra na Home da conta B (logout → login B):
    /// as seções são re-pedidas e mostram o dado de B, nunca o de A
    /// (uma conta não vê o que é da outra).
    #[gpui_kit::test]
    async fn home_sections_reset_between_accounts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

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
        // A Home pronta (vazia): o feed renderiza e as seções aparecem.
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, r#"{"items":[]}"#),
        );
        server.on(
            "GET",
            "/v1/pages/home",
            ScriptedResponse::json(200, r#"{"rows":[]}"#),
        );
        // As seções de A… (o caminho `me/...` é o mesmo para as duas
        // contas: a fila do script responde A primeiro, B depois)
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, &recent_json(31, "Recent A")),
        );
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, &recent_json(41, "Recent B")),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, &top_json(32, "Top A")),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, &top_json(42, "Top B")),
        );

        // Entra a conta A.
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
        let (_window, shell) = open_shell(cx, session.clone(), player, dirs);

        // As seções finais de A chegam.
        until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                let (recent, top) = shell.home_view().read(cx).sections_snapshot(cx);
                !recent.is_empty() && !top.is_empty()
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let (recent, top) = shell.home_view().read(cx).sections_snapshot(cx);
            assert_eq!(recent[0].id, model::TrackId(31), "recentes de A");
            assert_eq!(top[0].id, model::TrackId(32), "top tracks de A");
        });

        // Sai da conta A — o cofre esvazia antes do próximo login.
        session.update(cx, |session, cx| session.sign_out(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedOut { .. })
        })
        .await;
        until(cx, Duration::from_secs(2), || {
            store.load(VAULT_KEY).unwrap().is_none()
        })
        .await;

        // Entra a conta B — o usuário é outro.
        store
            .save(VAULT_KEY, &grant_json_user(87654321))
            .expect("grant B no cofre");
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { user, .. } if user.id.0 == 87654321)
        })
        .await;

        // As seções são RE-PEDIDAS e mostram B — nada de A sobra na tela.
        until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                let (recent, top) = shell.home_view().read(cx).sections_snapshot(cx);
                recent.first().map(|track| track.id.0) == Some(41)
                    && top.first().map(|track| track.id.0) == Some(42)
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let (recent, top) = shell.home_view().read(cx).sections_snapshot(cx);
            assert_eq!(
                recent[0].id,
                model::TrackId(41),
                "recentes de B (o de A não sobrou)"
            );
            assert_eq!(recent[0].title, "Recent B");
            assert_eq!(top[0].id, model::TrackId(42), "top tracks de B");
        });
        assert_eq!(
            gets_to(&server, "/v1/me/player/recently-played").len(),
            2,
            "as seções foram re-pedidas para a conta B"
        );
    }

    /// `home_tab_survives_live_home_reload` (D1): o snapshot pinta, Seleções
    /// carrega a aba, e a resposta viva da Home NÃO apaga a aba — ela segue
    /// com as shelves dela.
    #[gpui_kit::test]
    async fn home_tab_survives_live_home_reload(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("Live shelf"))
                .with_delay(Duration::from_millis(1200)),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf")),
        );
        let (_dir, dirs) = test_dirs();
        write_home_snapshot(
            &dirs,
            "12345678",
            HomeSnapshot {
                shelves: vec![shelf_with_playlist("Cache shelf")],
            },
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (window, _shell) = open_shell(cx, session, player, dirs);

        // O cache pinta; Seleções carrega a aba dela.
        until_visible(cx, window, "home-shelf-0-cache-shelf").await;
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;

        // A resposta viva da Home chega (o Para você troca) e a aba segue.
        click(cx, window, "home-tab-for-you");
        until_visible(cx, window, "home-shelf-0-live-shelf").await;
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;
        assert_eq!(
            gets_to(&server, "/v2/home/feed/editorial").len(),
            1,
            "a resposta viva não apagou a aba nem forçou outro pedido"
        );
    }

    /// `home_tab_fast_switch_loads` (D1): Seleções → Uploads → Seleções com
    /// as duas respostas atrasadas — a troca rápida não prende a aba no
    /// esqueleto: Seleções termina com as shelves dela.
    #[gpui_kit::test]
    async fn home_tab_fast_switch_loads(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("For shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf"))
                .with_delay(Duration::from_millis(700)),
        );
        server.on(
            "GET",
            "/v2/home/feed/uploads",
            ScriptedResponse::json(200, &feed_json("Upload shelf"))
                .with_delay(Duration::from_millis(700)),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let settings = shell.read_with(cx, |shell, _| shell.settings().clone());
        settings.update(cx, |settings, _| {
            settings
                .set_hide_uploads_tab(false, None)
                .expect("mostra Uploads");
        });
        cx.run_until_parked();
        until_visible(cx, window, "home-shelf-0-for-shelf").await;

        // Três cliques rápidos: a volta a Seleções cai no pedido em voo.
        click(cx, window, "home-tab-staff-picks");
        click(cx, window, "home-tab-uploads");
        click(cx, window, "home-tab-staff-picks");

        // As duas respostas entram, cada uma no seu slot — Seleções pinta.
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;
        assert_eq!(gets_to(&server, "/v2/home/feed/editorial").len(), 1);
        assert_eq!(gets_to(&server, "/v2/home/feed/uploads").len(), 1);
    }

    /// `home_tab_failure_shows_retry` (D1): o 500 na aba mostra o aviso com
    /// o tentar de novo (nada de esqueleto eterno); clicar pede outra vez
    /// e carrega.
    #[gpui_kit::test]
    async fn home_tab_failure_shows_retry(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("For shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        // O 500 retenta no cliente (3 tentativas com recuo): quatro 500
        // seguidos derrubam o pedido e o 200 seguinte salva o retry.
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(500, "{}"),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf")),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player, dirs);
        until_visible(cx, window, "home-shelf-0-for-shelf").await;

        // A aba falha: o aviso com o tentar de novo, sem esqueleto.
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-tab-failed").await;
        until_visible(cx, window, "home-tab-retry").await;

        // O tentar de novo pede outra vez e carrega.
        click(cx, window, "home-tab-retry");
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;
        assert_eq!(
            gets_to(&server, "/v2/home/feed/editorial").len(),
            5,
            "a falha liberou a aba e o retry pediu de novo (3 + 2)"
        );
    }

    /// `home_tab_dropped_on_account_change` (D1): a resposta da conta A que
    /// chega depois da troca para a conta B não entra na Home de B.
    #[gpui_kit::test]
    async fn home_tab_dropped_on_account_change(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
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
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("For shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        // A resposta de A (lenta) e a de B (rápida): a fila do script
        // responde nesta ordem.
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial A"))
                .with_delay(Duration::from_millis(1500)),
        );
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial B")),
        );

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
        let pages = shell.read_with(cx, |shell, _| shell.pages().clone());
        until_visible(cx, window, "home-shelf-0-for-shelf").await;

        // A pede Seleções (lenta) e troca para B antes da resposta.
        click(cx, window, "home-tab-staff-picks");
        session.update(cx, |session, cx| session.sign_out(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedOut { .. })
        })
        .await;
        until(cx, Duration::from_secs(2), || {
            store.load(VAULT_KEY).unwrap().is_none()
        })
        .await;
        store
            .save(VAULT_KEY, &grant_json_user(87654321))
            .expect("grant B no cofre");
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { user, .. } if user.id.0 == 87654321)
        })
        .await;
        // A saída derrubou as páginas: a Home de B é pedida de novo (a aba
        // segue em Seleções, então o render pede o feed dela em seguida).
        pages.update(cx, |pages, cx| {
            pages.ensure_loaded(&Route::Home, cx);
        });

        // B abre Seleções: a resposta de A morreu na troca, a de B pinta.
        until_visible(cx, window, "home-tabs").await;
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-shelf-0-editorial-b").await;
        cx.executor().timer(Duration::from_millis(1800)).await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("home-shelf-0-editorial-a").is_none(),
                "a resposta da conta A não entrou na Home de B"
            );
        })
        .unwrap();
    }

    /// `video_shelf_card_click_plays` (D1): a shelf do feed com um card de
    /// vídeo — clicar no card toca o vídeo e abre a rota dele.
    #[gpui_kit::test]
    async fn video_shelf_card_click_plays(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(
                200,
                r#"{"page":{"cursor":null},"items":[{"type":"HORIZONTAL_LIST","title":"Video shelf","items":[{"type":"VIDEO","data":{"id":113264,"title":"Around the World","duration":244,"artists":[{"id":8847,"name":"Daft Punk"}]}}]}]}"#,
            ),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        until_visible(cx, window, "home-shelf-0-video-shelf").await;
        click(cx, window, "card-video-shelf-0");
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

    /// Um fetch que serve os mesmos bytes para qualquer URL (o manifesto
    /// BTS aponta para ele — o motor toca de verdade).
    struct FixtureFetch {
        bytes: Vec<u8>,
    }

    impl Fetch for FixtureFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Ok(self.bytes.clone())
        }
    }

    /// O manifesto BTS do teste, com a URL de stream dada.
    fn bts_manifest(stream_url: &str) -> String {
        let manifest = format!(
            r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
        );
        let escaped = manifest.replace('"', "\\\"");
        format!(
            r#"{{"trackId":0,"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
        )
    }

    /// `compact_grid_click_queues_shelf` (D1): a shelf compacta de 4
    /// faixas — clicar na 2.ª toca a 2.ª e a fila tem as seguintes da
    /// shelf (o contexto da shelf, não uma faixa só).
    #[gpui_kit::test]
    async fn compact_grid_click_queues_shelf(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let tracks: String = (0..4)
            .map(|index| {
                let id = 501 + index;
                format!(
                    r#"{{"type":"TRACK","data":{{"id":{id},"title":"Faixa {id}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}}}"#
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(
                200,
                &format!(
                    r#"{{"page":{{"cursor":null}},"items":[{{"type":"COMPACT_GRID_CARD","title":"Songs on repeat","items":[{tracks}]}}]}}"#
                ),
            ),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        for id in 501..=504 {
            server.on(
                "GET",
                &format!("/v1/tracks/{id}"),
                ScriptedResponse::json(
                    200,
                    &format!(
                        r#"{{"id":{id},"title":"Faixa {id}","duration":369,"allowStreaming":true,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
                    ),
                ),
            );
            server.on(
                "GET",
                &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
                ScriptedResponse::json(200, &bts_manifest(&format!("https://cdn-teste/{id}.mp4"))),
            );
        }
        let session = signed_in_session(cx, &server).await;
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../engine/tests/fixtures/long.mp4"),
        )
        .expect("fixture long.mp4");
        let player = cx.update(|cx| {
            cx.new(|cx| {
                Player::with_parts(
                    Box::new(FakeFactory),
                    Arc::new(FixtureFetch { bytes }),
                    session.clone(),
                    AudioQuality::Lossless,
                    cx,
                )
            })
        });
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player.clone(), dirs);

        // Clica na 2.ª faixa da grade compacta.
        until_visible(cx, window, "home-compact-song-0-1").await;
        click(cx, window, "home-compact-song-0-1");

        // Toca a 2.ª, com a shelf inteira de contexto e as seguintes na
        // fila — não uma faixa só.
        cx.condition(&player, |player, _| {
            matches!(
                player.state(),
                crate::player::PlayerState::Playing { id, .. } if *id == model::TrackId(502)
            )
        })
        .await;
        player.read_with(cx, |player, _| {
            assert_eq!(
                player.queue_view().context_uri,
                "list:501,502,503,504",
                "o contexto é a shelf inteira"
            );
        });
        until(cx, Duration::from_secs(10), || {
            player.read_with(cx, |player, _| {
                player
                    .queue_view()
                    .next_up
                    .iter()
                    .map(|track| track.id)
                    .collect::<Vec<_>>()
                    == vec![503, 504]
            })
        })
        .await;
    }

    /// `home_staff_picks_has_no_shortcuts_or_recent` (D1): a aba Seleções
    /// carregada mostra só as shelves dela — sem atalhos, sem Tocadas
    /// recentemente, sem Músicas mais tocadas; o Para você mantém os três.
    #[gpui_kit::test]
    async fn home_staff_picks_has_no_shortcuts_or_recent(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });

        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(200, &feed_json("For shelf")),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v2/home/feed/editorial",
            ScriptedResponse::json(200, &feed_json("Editorial shelf")),
        );
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(200, &recent_json(31, "Recent Song")),
        );
        server.on(
            "GET",
            "/v1/me/toptracks",
            ScriptedResponse::json(200, &top_json(32, "Top Song")),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, _shell) = open_shell(cx, session, player, dirs);

        // O Para você tem os três.
        until_visible(cx, window, "home-shortcuts").await;
        until_visible(cx, window, "home-recently-section").await;
        until_visible(cx, window, "home-top-section").await;

        // Seleções não tem nenhum.
        click(cx, window, "home-tab-staff-picks");
        until_visible(cx, window, "home-shelf-0-editorial-shelf").await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("home-shortcuts").is_none());
            assert!(window.try_find("home-recently-section").is_none());
            assert!(window.try_find("home-top-section").is_none());
        })
        .unwrap();
    }
}
