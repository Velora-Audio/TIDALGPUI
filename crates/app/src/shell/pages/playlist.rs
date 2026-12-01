//! A página de playlist: o herói (capa quadrada 320, título, criador,
//! contagem + duração), o pill Play, a tabela de faixas virtualizada com
//! capa na 1ª coluna (itens de playlist) e, ao fim, a seção **Recommended**
//! (`playlists/{id}/recommendations/items`) na mesma tabela, em forma
//! compacta.
//!
//! Como na página de álbum, tocar da página chama `Player::play_ids` com os
//! ids carregados (da linha clicada ao fim do carregado); shuffle não
//! entra (o motor não tem). O menu `…` das linhas traz "Go to album" neste
//! contexto (além de Go to artist e Copy link).
//!
//! Layout: a página inteira rola junto (a tabela virtualizada não tem
//! rolagem própria) e a seção de recomendações fica depois da tabela.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};
use tidalgpui_model as model;

use tidalgpui_library::{CollectionKind, CollectionRef};

use super::cover_backdrop;
use super::header;
use super::hero::{Hero, hero};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable, format_duration};
use crate::favorites;
use crate::messages;
use crate::pages::store::{Loadable, PageData, Pages, PlaylistData};
use crate::player::Player;
use crate::playlists;
use crate::router::{Route, Router};
use crate::session::Session;
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{content_width, icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use crate::theme::tracked_caps;

/// Teto da coluna da página (como a Home e o álbum).
const PAGE_CAP: f32 = 1500.0;
/// A capa do herói (quadrada, tamanho válido do TIDAL).
const HERO_COVER: f32 = 320.0;

const HEADER_IDS: header::ActionIds = header::ActionIds {
    play: "playlist-play",
    shuffle: "playlist-shuffle",
    like: "playlist-like",
    share: "playlist-share",
    more: "playlist-more",
    edit: "playlist-edit",
    download: "playlist-download",
};
const STICKY_IDS: header::ActionIds = header::ActionIds {
    play: "playlist-sticky-play",
    shuffle: "playlist-sticky-shuffle",
    like: "playlist-sticky-like",
    share: "playlist-sticky-share",
    more: "playlist-sticky-more",
    edit: "playlist-sticky-edit",
    download: "playlist-sticky-download",
};
/// A janela das recomendações (o endpoint pagina em 100).
const RECOMMENDATIONS_WINDOW: u32 = 100;

/// A página de playlist, despachada em `Route::Playlist`.
pub struct PlaylistView {
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    session: Entity<Session>,
    router: Entity<Router>,
    pages: Entity<Pages>,
    /// A tabela dos itens da playlist (segue a rota corrente; 1ª coluna
    /// com capa; menu com "Go to album").
    table: Entity<TrackTable>,
    /// A tabela das recomendações (lista própria, forma compacta).
    recs: Entity<TrackTable>,
    /// A playlist cujas recomendações já foram pedidas.
    recs_for: Option<model::PlaylistId>,
    /// A geração das recomendações em voo.
    era: u64,
    /// O borrado do fundo, pronto fora da UI (a capa do 1.º disco).
    blurred: Option<cover_backdrop::BlurredCover>,
    /// O URL para o qual o borrado foi pedido (não repete o download).
    blurred_for: Option<String>,
    _tasks: Vec<Task<()>>,
    _table: Subscription,
    _router: Subscription,
    _pages: Subscription,
    _session: Subscription,
    /// Re-renderiza quando as recomendações chegam (a seção aparece).
    _recs: Subscription,
    _favorites: Option<Subscription>,
    /// Re-renderiza quando as playlists da conta mudam (o `…` aparece).
    _playlists: Option<Subscription>,
}

impl PlaylistView {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::CurrentRoute,
                TableConfig {
                    prefix: "playlist",
                    layout: TableLayout::Virtual,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let recs = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "playlist-recs",
                    layout: TableLayout::Compact,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        table.update(cx, |table, _| {
            table.enable_sorting();
            table.enable_filter(messages::FILTER_PLAYLIST);
        });
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        let _router = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let _pages = cx.observe(&pages, |this, _, cx| this.refresh_blur(cx));
        let _session = cx.observe(&session, |this, _, cx| this.route_changed(cx));
        let _recs = cx.observe(&recs, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            router,
            pages,
            table,
            recs,
            recs_for: None,
            era: 0,
            blurred: None,
            blurred_for: None,
            _tasks: Vec::new(),
            _table,
            _router,
            _pages,
            _session,
            _recs,
            _favorites: favorites::observe(cx),
            header_end: header::HeaderEnd::default(),
            _playlists: playlists::observe(cx),
        };
        this.route_changed(cx);
        this
    }

    /// A tabela da página (os testes tocam por ela).
    #[cfg(test)]
    pub fn table(&self) -> &Entity<TrackTable> {
        &self.table
    }

    /// O URL do borrado pedido (os testes leem por ele: é a capa do fundo).
    #[cfg(test)]
    pub fn blurred_for(&self) -> Option<String> {
        self.blurred_for.clone()
    }

    /// A rota mudou (ou a sessão chegou): busca as recomendações da playlist
    /// e prepara o borrado do fundo.
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        if let Route::Playlist(id) = self.router.read(cx).current().clone() {
            self.fetch_recommendations(id, cx);
        }
        self.refresh_blur(cx);
    }

    /// Prepara o borrado do fundo ao carregar (a capa do 1.º disco): baixa e
    /// desfoca fora da UI; a resposta de outra capa é descartada. Sem capa
    /// ou com o pedido igual, só re-renderiza.
    fn refresh_blur(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        let url = match self.pages.read(cx).page(&route) {
            Some(Loadable::Ready {
                data: PageData::Playlist(data),
                ..
            }) => backdrop_cover(data).map(|image| image.url(320, 320)),
            _ => None,
        };
        if self.blurred_for == url {
            cx.notify();
            return;
        }
        self.blurred_for = url.clone();
        self.blurred = None;
        let Some(url) = url else {
            cx.notify();
            return;
        };
        let asked = url.clone();
        let task = cx.spawn(async move |this, cx| {
            let prepared = crate::runtime::spawn(async move {
                // A capa sai do cache (na máxima) ou baixa uma vez e guarda.
                let bytes = match crate::image_cache::global().cloned() {
                    Some(cache) => cache
                        .fetch(&url)
                        .await
                        .and_then(|caminho| std::fs::read(caminho).ok()),
                    None => reqwest::get(&url)
                        .await
                        .ok()?
                        .bytes()
                        .await
                        .ok()
                        .map(|corpo| corpo.to_vec()),
                }?;
                tokio::task::spawn_blocking(move || cover_backdrop::prepare_blurred(url, &bytes))
                    .await
                    .ok()?
            })
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| {
                // Só vale para a capa pedida; a falha libera o pedido
                // para tentar de novo na próxima abertura.
                if this.blurred_for.as_deref() != Some(asked.as_str()) {
                    return;
                }
                match prepared {
                    Some(blurred) => {
                        this.blurred = Some(blurred);
                    }
                    None => {
                        this.blurred_for = None;
                        this.blurred = None;
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
        cx.notify();
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// Busca as recomendações no runtime, aplicando pela geração.
    /// Só marca "pedido" DEPOIS de ter API na mão: sem sessão, a página
    /// aberta não trava o pedido — o login que chega busca as
    /// recomendações.
    fn fetch_recommendations(&mut self, id: model::PlaylistId, cx: &mut Context<Self>) {
        if self.recs_for.as_ref() == Some(&id) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.recs_for = Some(id.clone());
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        let recs = self.recs.clone();
        recs.update(cx, |recs, cx| recs.set_owned(Vec::new(), cx));
        let load = crate::runtime::spawn(async move {
            api.playlist_recommendations(&id, 0, RECOMMENDATIONS_WINDOW)
                .await
                .map(|page| page.items)
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok(Ok(tracks)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.recs.update(cx, |recs, cx| recs.set_owned(tracks, cx));
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Os botões do cabeçalho — e da barra fixa, com outros ids. À
    /// esquerda os pills Play e Shuffle (a vista exibida, b-paginas §4);
    /// à direita Adicionar (alheia) ou Editar (própria), Baixar,
    /// Compartilhar e Mais, com o espaço livre entre os grupos. No
    /// estreito, só o Reproduzir e o Mais. A playlist da própria conta já
    /// é dela: sem coração.
    fn actions(
        &self,
        playlist: &model::Playlist,
        ids: header::ActionIds,
        width: f32,
        cx: &App,
    ) -> gpui_kit::Div {
        let route = Route::Playlist(playlist.id.clone());
        let owned =
            favorites::shared(cx).is_some_and(|favorites| favorites.read(cx).owns(&playlist.id));
        let more = header::more_button(
            ids.more,
            route.clone(),
            self.pages.clone(),
            ItemMenu::new(
                Subject::playlist(playlist),
                self.table.read(cx).player(),
                &self.router,
            ),
        );
        let spacer = div().flex_1();
        if header::is_narrow(width) {
            return h_flex()
                .items_center()
                .child(header::play_button(ids.play, &self.table, cx))
                .child(spacer)
                .child(more);
        }
        h_flex()
            .items_center()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[4]))
                    .child(header::play_button(ids.play, &self.table, cx))
                    .child(header::shuffle_button(ids.shuffle, &self.table, cx)),
            )
            .child(spacer)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .when(owned, |actions| {
                        actions.child(header::edit_button(ids.edit, playlist.id.clone()))
                    })
                    .when(!owned, |actions| {
                        actions.child(self.add_button(playlist, ids.like, cx))
                    })
                    .child(header::download_button(
                        ids.download,
                        CollectionRef::new(CollectionKind::Playlist, playlist.id.0.clone()),
                        playlist.title.clone(),
                        cx,
                    ))
                    .children(header::share_button(ids.share, &route))
                    .child(more),
            )
    }

    /// O Adicionar/Adicionado da playlist alheia: o coração com legenda,
    /// 80×48, no invólucro `{id}-state` que os testes leem (como o
    /// [`like::header_heart`], que ele substitui aqui).
    fn add_button(&self, playlist: &model::Playlist, id: &'static str, cx: &App) -> AnyElement {
        let item = model::FavoriteItem::Playlist(playlist.id.clone());
        let liked = like::is_liked(&item, cx);
        let button = header::captioned_button(
            id,
            like::heart_icon(liked, 20.0),
            if liked {
                messages::ADDED.text()
            } else {
                messages::ADD.text()
            },
        )
        .tooltip(like::heart_hint(liked))
        .on_click(move |_, _, cx| like::toggle(item.clone(), cx));
        like::labelled(id, like::heart_hint(liked), button).into_any_element()
    }

    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// A barra fixa da página (o título e as ações), quando a playlist
    /// está pronta.
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        let route = self.router.read(cx).current().clone();
        let Some(Loadable::Ready {
            data: PageData::Playlist(data),
            ..
        }) = self.pages.read(cx).page(&route)
        else {
            return None;
        };
        let cover = data
            .playlist
            .square_image
            .as_ref()
            .or(data.playlist.image.as_ref())
            .map(|image| image.url(320, 320));
        let byline = data
            .playlist
            .creator_name
            .clone()
            .unwrap_or_else(|| messages::PLAYLIST.text().into());
        Some(header::Sticky {
            title: data.playlist.title.clone(),
            cover,
            byline,
            // A barra fixa mostra a linha cheia (a largura dela é a da
            // coluna com o recuo, sempre folgada).
            actions: self
                .actions(&data.playlist, STICKY_IDS, f32::MAX, cx)
                .into_any_element(),
        })
    }

    /// A página pronta: herói, ações, tabela e as recomendações (se
    /// houver). O fundo vem do `render` (a capa do 1.º disco, desfocada).
    fn page(
        &mut self,
        data: &PlaylistData,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playlist = &data.playlist;
        let cover = playlist.square_image.as_ref().or(playlist.image.as_ref());
        // O tipo sai do `publicPlaylist`; o criador abre o perfil SÓ na
        // playlist da conta (a única página de perfil do app é a dela) —
        // nas outras, o nome fica sem link.
        let kind = kind_label(playlist.public);
        let owned =
            favorites::shared(cx).is_some_and(|favorites| favorites.read(cx).owns(&playlist.id));
        let creator = playlist
            .creator_name
            .clone()
            .unwrap_or_else(|| messages::PLAYLIST.text().into());
        // As metas do TIDAL: faixas + duração, e quem salvou, quando o
        // web API conta (o v1 não traz seguidores).
        let mut meta = vec![messages::TRACKS_DURATION.fill(
            u64::from(playlist.number_of_tracks),
            &[("duration", &format_duration(playlist.duration_secs))],
        )];
        if let Some(followers) = playlist.followers {
            meta.push(format_saves(followers));
        }
        let width = content_width(window);
        let kind_kicker = with_text_style(
            div()
                .id("playlist-kind")
                .aria_label(kind.text())
                .test_support()
                .child(tracked_caps(kind.text())),
            typography::PARAGRAPH_10,
        )
        .text_color(tidal.text_20);
        let hero = hero(
            "playlist-hero",
            Hero {
                cover: cover.map(|image| image.url(320, 320)),
                title: playlist.title.clone(),
                kind: Some(kind.text().into()),
                description: playlist.description.clone(),
                byline: vec![(creator, owned.then_some(Route::Profile))],
                avatar: None,
                meta,
                badge: None,
                title_color: None,
            },
            &self.router,
            width,
            tidal,
        );
        let actions = self
            .actions(playlist, HEADER_IDS, width, cx)
            .id("playlist-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        let mut column = v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(kind_kicker)
            .child(hero)
            .child(header::measured(actions, &self.header_end));
        column = column.child(self.table.clone());
        // Recomendações, depois da tabela; só aparecem quando há faixas
        // recomendadas.
        let recs_len = self.recs.read(cx).len(cx);
        if recs_len > 0 {
            column = column.child(
                v_flex()
                    .id("playlist-recs-section")
                    .test_support()
                    .w_full()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(messages::RECOMMENDED.text()),
                            typography::HEADING_20,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(self.recs.clone()),
            );
        }
        column.into_any_element()
    }
}

/// A capa do fundo: a do álbum da 1.ª faixa; sem faixas, a da playlist;
/// sem capa, não há fundo.
fn backdrop_cover(data: &PlaylistData) -> Option<model::Image> {
    data.tracks
        .item_at(0)
        .and_then(|track| track.album.as_ref())
        .and_then(|album| album.cover.clone())
        .or_else(|| {
            data.playlist
                .square_image
                .clone()
                .or(data.playlist.image.clone())
        })
}

/// O tipo do herói: a pública mostra "Public Playlist"; o resto é
/// "Playlist" (a colaborativa o v1 não conta: sem `collaborative` nele,
/// todo tipo sai daqui).
fn kind_label(public: Option<bool>) -> messages::Message {
    if public == Some(true) {
        messages::PUBLIC_PLAYLIST
    } else {
        messages::PLAYLIST
    }
}

/// Quem salvou a playlist como o desktop do TIDAL: `1,951,000 saves`
/// (a mesma conta do herói do artista).
fn format_saves(followers: u64) -> String {
    let digits = followers.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    messages::FOLLOWERS.fill(followers, &[("count", &grouped)])
}

impl Render for PlaylistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        let state = self.pages.read(cx).page(&route).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank(&tidal)
                } else {
                    v_flex()
                        .id("playlist-failed")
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
                            Button::new("playlist-retry")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match data {
                PageData::Playlist(playlist) => {
                    let backdrop = cover_backdrop::cover_backdrop(
                        backdrop_cover(playlist).as_ref(),
                        cover_backdrop::BackdropStyle::Blurred,
                        self.blurred.as_ref(),
                        cx,
                    );
                    let body = self.page(playlist, &tidal, window, cx);
                    cover_backdrop::over_backdrop(
                        backdrop,
                        div()
                            .w_full()
                            .max_w(px(PAGE_CAP))
                            .mx_auto()
                            .pt(px(space::SCALE[6]))
                            .child(body)
                            .into_any_element(),
                    )
                }
                // A rota Playlist só traz `PageData::Playlist`.
                _ => skeleton(&tidal),
            },
        };
        v_flex()
            .id("playlist-page")
            .test_support()
            .w_full()
            .child(body)
    }
}

/// O esqueleto enquanto a página carrega.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("playlist-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[4]))
        .child(
            h_flex().w_full().gap(px(space::SCALE[6])).child(
                skeleton::block(tidal)
                    .w(px(HERO_COVER))
                    .h(px(HERO_COVER))
                    .rounded(px(radius::EXTRA_SMALL)),
            ),
        )
        .children((0..5).map(|_| {
            skeleton::block(tidal)
                .w_full()
                .h(px(48.0))
                .rounded(px(radius::EXTRA_SMALL))
        }))
        .into_any_element()
}

/// O estado vazio offline: texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("playlist-offline")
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
                div().child(messages::PLAYLIST_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("playlist-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `playlist_page_renders_items_and_recommendations`: a página de
    //! playlist renderiza o herói, as linhas da tabela (com capa) e a seção
    //! "Recommended" ao fim. Janela real, rede só no servidor local.
    //!
    //! O aceite da T29/T30: o herói mostra o tipo e o criador (que abre o
    //! perfil), a playlist própria tem Editar sem coração, a alheia tem
    //! Adicionar/Baixar/Compartilhar/Mais, o filtro mede 40 de altura e a
    //! tabela mostra capa, álbum e as colunas de adição (a data de 1970, que
    //! o TIDAL carimba sem ter, fica escondida).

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
    use crate::session::tests::{USER_JSON, endpoints, local_server};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// O uuid da playlist dos testes.
    const UUID: &str = "aaaaaaaa-1111-4222-8333-444444444444";
    /// A capa da playlist (X); a das faixas (Y) vem do [`wrapped`].
    const PLAYLIST_COVER: &str = "dddd1111-2222-3333-4444-555566667770";
    /// A capa do álbum das faixas dos testes (Y).
    const ALBUM_COVER: &str = "cccc1111-2222-3333-4444-555566667780";

    /// Itens embrulhados (`{type, item}`) com os ids e as datas de adição
    /// dados (o 1970 é o carimbo do TIDAL para a data que ele não registrou).
    fn wrapped(dated: &[(u64, &str)]) -> String {
        let items: Vec<String> = dated
            .iter()
            .map(|(id, added)| {
                format!(
                    r#"{{"type":"track","item":{{"id":{id},"title":"Track {id}","duration":200,"dateAdded":"{added}","artists":[{{"id":8847,"name":"Daft Punk"}}],"album":{{"id":1,"title":"Album Um","cover":"{ALBUM_COVER}"}}}}}}"#
                )
            })
            .collect();
        format!(
            r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{}]}}"#,
            dated.len(),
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

    /// A fábrica de saída falsa do teste.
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

    #[gpui_kit::test]
    async fn playlist_page_renders_items_and_recommendations(cx: &mut TestAppContext) {
        let (window, shell, _keep) = on_playlist_page(cx).await;

        // A tabela da página tem os 2 itens carregados.
        let playlist_view = shell.read_with(cx, |shell, _| shell.playlist_view().clone());
        let len = playlist_view.read_with(cx, |view, cx| view.table().read(cx).len(cx));
        assert_eq!(len, 2, "os itens da playlist estão na tabela");
        until_visible(cx, window, "playlist-recs-row-1").await;
    }

    /// A tabela da playlist vem antes; Recommended fica depois dela.
    #[gpui_kit::test]
    async fn playlist_table_renders_before_recs(cx: &mut TestAppContext) {
        let (window, _shell, _keep) = on_playlist_page(cx).await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let last_row = window.find("playlist-row-1").bounds();
            let recs = window.find("playlist-recs-section").bounds();
            assert!(
                recs.top() >= last_row.bottom(),
                "Recommended acima da tabela: {recs:?} {last_row:?}"
            );
        })
        .unwrap();
    }

    /// A shell logada na página da playlist, com itens e recomendações.
    async fn on_playlist_page(
        cx: &mut TestAppContext,
    ) -> (
        AnyWindowHandle,
        Entity<Shell>,
        (TestServer, tempfile::TempDir),
    ) {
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
        // A Home (rota inicial) e as seções finais não têm dados aqui.
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(404, "{}"),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(404, "{}"),
        );
        server.on("GET", "/v1/me/toptracks", ScriptedResponse::json(404, "{}"));
        // A playlist com 2 itens e 2 recomendações.
        server.on(
            "GET",
            &format!("/v1/playlists/{UUID}"),
            ScriptedResponse::json(
                200,
                &format!(
                    r#"{{"uuid":"{UUID}","title":"My Friday","squareImage":"{PLAYLIST_COVER}","numberOfTracks":2,"duration":400,"publicPlaylist":true,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}"#
                ),
            ),
        );
        server.on(
            "GET",
            &format!("/v1/playlists/{UUID}/items"),
            ScriptedResponse::json(
                200,
                &wrapped(&[
                    (11, "2026-09-01T10:00:00.000+0000"),
                    (12, "1970-01-01T00:00:00.000+0000"),
                ]),
            ),
        );
        server.on(
            "GET",
            &format!("/v1/playlists/{UUID}/recommendations/items"),
            ScriptedResponse::json(
                200,
                &wrapped(&[
                    (21, "2026-09-02T10:00:00.000+0000"),
                    (22, "2026-09-03T10:00:00.000+0000"),
                ]),
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Navega para a playlist: herói, itens e recomendações renderizam.
        router.update(cx, |router, cx| {
            router.open(Route::Playlist(model::PlaylistId(UUID.into())), cx)
        });
        until_visible(cx, window, "playlist-hero").await;
        until_visible(cx, window, "playlist-row-0").await;
        until_visible(cx, window, "playlist-row-1").await;
        until_visible(cx, window, "playlist-recs-section").await;
        until_visible(cx, window, "playlist-recs-row-0").await;
        until_visible(cx, window, "playlist-recs-row-1").await;
        (window, shell, (server, dir))
    }

    /// O rótulo do tipo: pública mostra "Public Playlist", o resto é
    /// "Playlist" (a colaborativa o v1 não conta — ver `kind_label`).
    #[test]
    fn playlist_kind_labels_public_and_private() {
        assert_eq!(kind_label(Some(true)), messages::PUBLIC_PLAYLIST);
        assert_eq!(kind_label(Some(false)), messages::PLAYLIST);
        assert_eq!(kind_label(None), messages::PLAYLIST);
    }

    /// O rótulo acessível de um elemento da janela.
    fn label_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> String {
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

    /// A visibilidade de um elemento na janela.
    fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id.to_string()).is_some()
        })
        .unwrap()
    }

    /// O herói mostra o tipo (pública aqui) e o criador, que abre o perfil
    /// SÓ na playlist da conta — na alheia, o nome fica sem link.
    #[gpui_kit::test]
    async fn playlist_creator_links_only_own(cx: &mut TestAppContext) {
        let (window, shell, _keep) = on_playlist_page(cx).await;
        assert_eq!(
            label_of(cx, window, "playlist-kind"),
            messages::PUBLIC_PLAYLIST.text(),
            "a pública mostra o tipo"
        );
        assert!(
            label_of(cx, window, "playlist-hero-artist-0").contains("Ada Lovelace"),
            "o criador está no herói"
        );
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Alheia: clicar no criador não sai da playlist.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("playlist-hero-artist-0", cx);
        })
        .unwrap();
        cx.run_until_parked();
        router.read_with(cx, |router, _| {
            assert!(
                matches!(router.current(), Route::Playlist(_)),
                "na alheia, o criador não abre o perfil"
            );
        });

        // Própria: o criador abre o perfil da conta.
        let playlist = shell.read_with(cx, |shell, cx| {
            let route = Route::Playlist(model::PlaylistId(UUID.into()));
            match shell.pages().read(cx).page(&route) {
                Some(Loadable::Ready {
                    data: PageData::Playlist(data),
                    ..
                }) => data.playlist.clone(),
                _ => panic!("a playlist não carregou"),
            }
        });
        cx.update(|cx| {
            crate::favorites::shared(cx)
                .expect("os favoritos existem na shell")
                .update(cx, |favorites, cx| {
                    favorites.note_own_playlists(&[playlist], cx)
                });
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("playlist-hero-artist-0", cx);
        })
        .unwrap();
        cx.run_until_parked();
        router.read_with(cx, |router, _| {
            assert_eq!(
                router.current(),
                &Route::Profile,
                "na própria, o criador abre o perfil"
            );
        });
    }

    /// A playlist alheia tem Adicionar, Baixar, Compartilhar e Mais — sem
    /// Editar.
    #[gpui_kit::test]
    async fn foreign_playlist_shows_add_download_share_more(cx: &mut TestAppContext) {
        let (window, _shell, _keep) = on_playlist_page(cx).await;
        for id in [
            "playlist-play",
            "playlist-shuffle",
            "playlist-like",
            "playlist-download",
            "playlist-share",
            "playlist-more",
        ] {
            assert!(shown(cx, window, id), "falta {id}");
        }
        assert!(
            !shown(cx, window, "playlist-edit"),
            "a alheia não tem Editar"
        );
    }

    /// A playlist própria tem Editar e não tem coração.
    #[gpui_kit::test]
    async fn own_playlist_shows_edit_without_heart(cx: &mut TestAppContext) {
        let (window, shell, _keep) = on_playlist_page(cx).await;
        let playlist = shell.read_with(cx, |shell, cx| {
            let route = Route::Playlist(model::PlaylistId(UUID.into()));
            match shell.pages().read(cx).page(&route) {
                Some(Loadable::Ready {
                    data: PageData::Playlist(data),
                    ..
                }) => data.playlist.clone(),
                _ => panic!("a playlist não carregou"),
            }
        });
        cx.update(|cx| {
            crate::favorites::shared(cx)
                .expect("os favoritos existem na shell")
                .update(cx, |favorites, cx| {
                    favorites.note_own_playlists(&[playlist], cx)
                });
        });
        cx.run_until_parked();
        assert!(shown(cx, window, "playlist-edit"), "a própria tem Editar");
        assert!(
            !shown(cx, window, "playlist-like"),
            "a própria não tem coração"
        );
    }

    /// O filtro da playlist mede 40 de altura.
    #[gpui_kit::test]
    async fn playlist_filter_is_40_high(cx: &mut TestAppContext) {
        let (window, _shell, _keep) = on_playlist_page(cx).await;
        let height = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                f32::from(
                    window
                        .try_find("playlist-filter".to_string())
                        .expect("a playlist tem filtro")
                        .bounds()
                        .size
                        .height,
                )
            })
            .unwrap();
        assert!(
            (height - 40.0).abs() < 1.0,
            "filtro com {height:?}, esperado 40"
        );
    }

    /// A coluna de adição mostra a data real e esconde a de 1970.
    #[gpui_kit::test]
    async fn playlist_added_column_shows_dates_and_hides_1970(cx: &mut TestAppContext) {
        let (window, _shell, _keep) = on_playlist_page(cx).await;
        assert!(
            shown(cx, window, "playlist-col-added"),
            "a tabela tem a coluna de adição"
        );
        assert_eq!(
            label_of(cx, window, "playlist-row-0-added"),
            "2026-09-01",
            "a data real aparece"
        );
        assert!(
            !shown(cx, window, "playlist-row-1-added"),
            "a data de 1970 fica escondida"
        );
    }

    /// Um PNG sintético para desfocar (metade vermelha, metade azul).
    fn blur_png_bytes() -> Vec<u8> {
        let mut image = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        for y in 0..64 {
            for x in 0..64 {
                if x > 32 {
                    image.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
                }
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        png.into_inner()
    }

    /// Sem faixas, o fundo cai na capa da playlist; sem capa, não há fundo.
    #[test]
    fn playlist_blur_falls_back_to_playlist_cover() {
        let playlist = model::Playlist {
            id: model::PlaylistId(UUID.into()),
            title: "My Friday".into(),
            description: None,
            creator_name: None,
            image: None,
            square_image: Some(model::Image(PLAYLIST_COVER.into())),
            number_of_tracks: 0,
            duration_secs: 0,
            last_updated: None,
            public: None,
            followers: None,
        };
        let data = PlaylistData {
            playlist,
            tracks: model::WindowedList::default(),
        };
        assert_eq!(
            backdrop_cover(&data),
            Some(model::Image(PLAYLIST_COVER.into())),
            "sem faixas, o fundo é a capa da playlist"
        );
        let mut bare = data;
        bare.playlist.square_image = None;
        assert_eq!(backdrop_cover(&bare), None, "sem capa não há fundo");
    }

    /// `playlist_blur_failure_retries` (D1): a 1.ª baixa do borrado falha —
    /// o pedido sai do ar (`blurred_for` volta a `None`); reabrir a página
    /// pede de novo.
    #[gpui_kit::test]
    async fn playlist_blur_failure_retries(cx: &mut TestAppContext) {
        let (window, shell, _keep) = on_playlist_page(cx).await;
        let view = shell.read_with(cx, |shell, _| shell.playlist_view().clone());
        let want = model::Image(ALBUM_COVER.into()).url(320, 320);
        for _ in 0..500 {
            if view.read_with(cx, |view, _| view.blurred_for().clone()) == Some(want.clone()) {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        // A baixa falha (a capa mora fora do servidor local): o pedido
        // sai do ar em vez de ficar preso na URL.
        for _ in 0..1000 {
            if view
                .read_with(cx, |view, _| view.blurred_for().clone())
                .is_none()
            {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.blurred_for(),
                None,
                "a falha do borrado libera o pedido"
            );
        });

        // Reabrir a página pede de novo.
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| {
            router.open(Route::Collection, cx);
        });
        until_visible(cx, window, "collection-page").await;
        router.update(cx, |router, cx| {
            router.open(Route::Playlist(model::PlaylistId(UUID.into())), cx);
        });
        for _ in 0..500 {
            if view.read_with(cx, |view, _| view.blurred_for().clone()) == Some(want.clone()) {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.blurred_for(),
                Some(want),
                "reabrir a página pede o borrado de novo"
            );
        });
    }

    /// O fundo usa a capa do 1.º disco (Y), não a da playlist (X): a página
    /// pede o borrado dela ao carregar, com o raio forte (320 px, blur 50).
    #[gpui_kit::test]
    async fn playlist_blur_uses_first_track_cover(cx: &mut TestAppContext) {
        let (window, shell, _keep) = on_playlist_page(cx).await;
        let playlist_view = shell.read_with(cx, |shell, _| shell.playlist_view().clone());
        let want = model::Image(ALBUM_COVER.into()).url(320, 320);
        for _ in 0..500 {
            let asked = playlist_view.read_with(cx, |view, _| view.blurred_for().clone());
            if asked.as_deref() == Some(want.as_str()) {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        assert_eq!(
            playlist_view.read_with(cx, |view, _| view.blurred_for().clone()),
            Some(want.clone()),
            "o fundo pede a capa do 1.º disco, não a da playlist"
        );
        // O borrado dessa capa: o URL pedido, em 320 px com o raio forte.
        let blurred =
            cover_backdrop::prepare_blurred(want.clone(), &blur_png_bytes()).expect("o borrado");
        assert_eq!(blurred.url, want, "o borrado é da capa do disco");
        assert_eq!(
            blurred.image().size(0).width.0,
            320,
            "o borrado sai em 320 px (raio forte)"
        );
        // O fundo existe mesmo sem o borrado pronto (cai na capa direta).
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("cover-backdrop").is_some(),
                "o fundo existe sem o borrado pronto"
            );
        })
        .unwrap();
    }
}
