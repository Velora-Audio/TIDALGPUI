//! A página de álbum (T11–T14): o fundo de capa `Sharp`, o herói (capa
//! 240, título, foto + artista com link para a rota, contagem + duração
//! total, ano + selo), a linha de ações (pills 160×48 à esquerda;
//! Adicionar, Créditos, Compartilhar e Mais 80×48 à direita — o Download
//! mora dentro do Mais) e a tabela de faixas virtualizada
//! ([`TrackTable`]), sem filtro de faixas. Os Créditos abrem a
//! [`Route::AlbumCredits`].
//!
//! **Tocar da página**: o pill Play e o duplo clique numa linha chamam
//! `Player::play_context_from` com a vista exibida (ver [`TrackTable`]) — uma
//! faixa morta pula com aviso no player (Review Focus 1) e a página segue
//! viva. O Shuffle liga o modo aleatório do player e toca o mesmo
//! contexto; Share copia o link e More tem o Refresh ([`super::header`]).
//!
//! A página inteira rola junto (a tabela não tem rolagem própria).
//!
//! Estados como na Home (T10): `Loading` → esqueleto; `Failed` → aviso
//! legível + "Try again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::cards;
use super::cover_backdrop;
use super::header;
use super::hero::{self, Hero};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable, format_duration};
use crate::favorites;
use crate::messages;
use crate::pages::store::{AlbumData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::Session;
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::{content_width, icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;

const HEADER_IDS: header::ActionIds = header::ActionIds {
    play: "album-play",
    shuffle: "album-shuffle",
    like: "album-like",
    share: "album-share",
    more: "album-more",
    edit: "album-edit",
    download: "album-download",
};
const STICKY_IDS: header::ActionIds = header::ActionIds {
    play: "album-sticky-play",
    shuffle: "album-sticky-shuffle",
    like: "album-sticky-like",
    share: "album-sticky-share",
    more: "album-sticky-more",
    edit: "album-sticky-edit",
    download: "album-sticky-download",
};
/// O botão Créditos do cabeçalho e o da barra fixa.
const HEADER_CREDITS_ID: &str = "album-show-credits";
const STICKY_CREDITS_ID: &str = "album-sticky-show-credits";

/// A página de álbum, despachada em `Route::Album`.
pub struct AlbumView {
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
    router: Entity<Router>,
    pages: Entity<Pages>,
    /// A tabela de faixas do álbum (segue a rota corrente; ela guarda o
    /// player para o play da página).
    table: Entity<TrackTable>,
    _table: Subscription,
    _router: Subscription,
    _pages: Subscription,
    _session: Subscription,
    _favorites: Option<Subscription>,
}

impl AlbumView {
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
                    prefix: "album",
                    layout: TableLayout::Virtual,
                    covers: false,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        table.update(cx, |table, _| {
            table.hide_album_column();
            table.enable_sorting();
            // A página do álbum não tem filtro de faixas (T14).
        });
        // O Play liga e desliga com a vista da tabela (filtro, ordem).
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        let _router = cx.observe(&router, |_, _, cx| cx.notify());
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _session = cx.observe(&session, |_, _, cx| cx.notify());
        Self {
            router,
            pages,
            table,
            _table,
            _router,
            _pages,
            _session,
            _favorites: favorites::observe(cx),
            header_end: header::HeaderEnd::default(),
        }
    }

    /// A tabela da página (os testes tocam por ela).
    #[cfg(test)]
    pub fn table(&self) -> &Entity<TrackTable> {
        &self.table
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// Os botões do cabeçalho — e da barra fixa, com outros ids. À
    /// esquerda os pills Play e Shuffle (a vista exibida, b-paginas §4);
    /// à direita Adicionar, Créditos, Compartilhar e Mais, com o espaço
    /// livre entre os grupos. No estreito, só o Reproduzir e o Mais.
    /// O Download mora dentro do Mais (o menu do item).
    fn actions(
        &self,
        album: &model::Album,
        ids: header::ActionIds,
        credits_id: &'static str,
        width: f32,
        cx: &App,
    ) -> gpui_kit::Div {
        let route = Route::Album(album.id);
        let more = header::more_button(
            ids.more,
            route.clone(),
            self.pages.clone(),
            ItemMenu::new(
                Subject::album(album),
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
                    .child(self.add_button(album, ids.like, cx))
                    .child(header::credits_button(credits_id, album.id, &self.router))
                    .children(header::share_button(ids.share, &route))
                    .child(more),
            )
    }

    /// O Adicionar/Adicionado do álbum: o coração com legenda, 80×48, no
    /// invólucro `{id}-state` que os testes leem (como o
    /// [`like::header_heart`]).
    fn add_button(&self, album: &model::Album, id: &'static str, cx: &App) -> AnyElement {
        let item = model::FavoriteItem::Album(album.id);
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

    /// A tabela das faixas (os testes tocam por ela).
    #[cfg(test)]
    pub(crate) fn table_for_test(&self) -> &Entity<TrackTable> {
        &self.table
    }

    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// A barra fixa da página (o título e as ações), quando o álbum está
    /// pronto.
    pub fn sticky(&self, cx: &App) -> Option<header::Sticky> {
        let route = self.router.read(cx).current().clone();
        let Some(Loadable::Ready {
            data: PageData::Album(data),
            ..
        }) = self.pages.read(cx).page(&route)
        else {
            return None;
        };
        Some(header::Sticky {
            title: data.album.title.clone(),
            cover: data.album.cover.as_ref().map(|image| image.url(320, 320)),
            byline: cards::artists_names(&data.album.artists),
            // A barra fixa mostra a linha cheia (a largura dela é a da
            // coluna com o recuo, sempre folgada).
            actions: self
                .actions(&data.album, STICKY_IDS, STICKY_CREDITS_ID, f32::MAX, cx)
                .into_any_element(),
        })
    }

    /// A página pronta: herói + ações + a tabela.
    fn page(
        &mut self,
        data: &AlbumData,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album = &data.album;
        // A foto da byline é a do primeiro artista, como no TidalFast (o
        // `load_page` já a completou com o artista buscado); sem foto, o
        // vazio — o herói desenha o círculo do placeholder nele.
        let avatar = Some(
            album
                .artists
                .first()
                .and_then(|artist| artist.picture.as_ref())
                .map(|picture| picture.url(80, 80))
                .unwrap_or_default(),
        );
        let byline = album
            .artists
            .iter()
            .map(|artist| (artist.name.clone(), Some(Route::Artist(artist.id))))
            .collect();
        // As metas do TIDAL: faixas + duração, ano; o selo fecha o ano.
        let mut meta = vec![messages::TRACKS_DURATION.fill(
            u64::from(album.number_of_tracks),
            &[("duration", &format_duration(album.duration_secs))],
        )];
        if let Some(year) = album.release_date.as_deref().and_then(|date| date.get(..4)) {
            meta.push(year.to_string());
        }
        let width = content_width(window);
        let hero = hero::hero(
            "album-hero",
            Hero {
                cover: album.cover.as_ref().map(|image| image.url(320, 320)),
                title: album.title.clone(),
                kind: None,
                description: None,
                byline,
                avatar,
                meta,
                // As tags mandam; sem tag que dê selo, a qualidade
                // declarada; `DOLBY_ATMOS` sozinho não dá selo.
                badge: model::quality_badge_of(&album.quality_tags, album.quality),
                title_color: None,
            },
            &self.router,
            width,
            tidal,
        );
        let actions = self
            .actions(album, HEADER_IDS, HEADER_CREDITS_ID, width, cx)
            .id("album-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(hero)
            .child(header::measured(actions, &self.header_end))
            .child(self.table.clone())
            .child(self.footer(data, tidal, cx))
            .into_any_element()
    }

    /// O rodapé: a data por extenso, a contagem de faixas, as linhas
    /// `℗`/`©` e as shelves (`album_page`), com o `shelf()` novo (T20)
    /// via [`cards::shelf_section`].
    fn footer(&self, data: &AlbumData, tidal: &Palette, cx: &App) -> AnyElement {
        let album = &data.album;
        let mut column = v_flex()
            .id("album-footer")
            .test_support()
            .w_full()
            .pt(px(space::SCALE[6]))
            .pb(px(space::SCALE[10]))
            .gap(px(space::SCALE[2]));
        // Sem data, sem linha dela (a data crua vazia não pinta nada).
        if let Some(date) = album
            .release_date
            .as_deref()
            .map(long_date)
            .filter(|date| !date.is_empty())
        {
            column = column.child(
                with_text_style(
                    div().id("album-footer-date").test_support().child(date),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_20),
            );
        }
        column = column.child(
            with_text_style(
                div().child(messages::TRACKS.fill(u64::from(album.number_of_tracks), &[])),
                typography::PARAGRAPH_10,
            )
            .text_color(tidal.text_30),
        );
        for line in copyright_lines(album) {
            column = column.child(
                with_text_style(div().child(line), typography::PARAGRAPH_10)
                    .text_color(tidal.text_30),
            );
        }
        let player = self.table.read(cx).player().clone();
        for (index, shelf) in data.shelves.iter().enumerate() {
            if let Some(section) =
                cards::shelf_section("album", index, shelf, &self.router, &player, tidal)
            {
                column = column.child(section);
            }
        }
        column.into_any_element()
    }
}

/// A data do lançamento por extenso ("September 27, 2011", como o
/// TidalFast): sem dia válido, a data crua.
pub(crate) fn long_date(iso: &str) -> String {
    let mut parts = iso.get(..10).unwrap_or(iso).split('-');
    let (year, month, day) = match (
        parts.next(),
        parts.next().and_then(|month| month.parse::<u32>().ok()),
        parts.next().and_then(|day| day.parse::<u8>().ok()),
    ) {
        (Some(year), Some(month), Some(day)) if (1..=12).contains(&month) => (year, month, day),
        _ => return iso.to_string(),
    };
    messages::ALBUM_LONG_DATE.fill(&[
        ("month", &crate::activity::month_name(month)),
        ("day", &day.to_string()),
        ("year", &year.to_string()),
    ])
}

/// As linhas `℗`/`©` do lançamento: o mesmo texto sob os dois direitos sai
/// numa linha só com as duas marcas (como o TidalFast).
fn copyright_lines(album: &model::Album) -> Vec<String> {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for copyright in &album.copyrights {
        let mark = match copyright.kind {
            model::CopyrightKind::P => "℗",
            model::CopyrightKind::C => "©",
        };
        let core = copyright
            .text
            .trim_start_matches(['©', '℗'])
            .trim_start_matches("(C)")
            .trim_start_matches("(P)")
            .trim()
            .to_string();
        match groups.iter_mut().find(|(held, _)| *held == core) {
            Some((_, marks)) => {
                if !marks.contains(&mark) {
                    marks.push(mark);
                }
            }
            None => groups.push((core, vec![mark])),
        }
    }
    groups
        .into_iter()
        .map(|(core, marks)| format!("{} {core}", marks.join(" ")))
        .collect()
}

impl Render for AlbumView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        let state = self.pages.read(cx).page(&route).cloned();
        let (backdrop, body): (Option<AnyElement>, AnyElement) = match &state {
            None | Some(Loadable::Loading) => (None, skeleton(&tidal)),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    (None, offline_blank(&tidal))
                } else {
                    (
                        None,
                        v_flex()
                            .id("album-failed")
                            .test_support()
                            .w_full()
                            .items_center()
                            .gap(px(space::SCALE[3]))
                            .py(px(space::SCALE[10]))
                            .child(
                                with_text_style(
                                    div().child(notice.clone()),
                                    typography::PARAGRAPH_20,
                                )
                                .text_color(tidal.text_20),
                            )
                            .child(
                                Button::new("album-retry")
                                    .ghost()
                                    .label(messages::TRY_AGAIN.text())
                                    .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                            )
                            .into_any_element(),
                    )
                }
            }
            Some(Loadable::Ready { data, .. }) => match data {
                PageData::Album(album) => (
                    cover_backdrop::cover_backdrop(
                        album.album.cover.as_ref(),
                        cover_backdrop::BackdropStyle::Sharp,
                        None,
                        cx,
                    ),
                    self.page(album, &tidal, window, cx),
                ),
                // A rota Album só traz `PageData::Album`.
                _ => (None, skeleton(&tidal)),
            },
        };
        v_flex()
            .id("album-page")
            .test_support()
            .w_full()
            .child(cover_backdrop::over_backdrop(
                backdrop,
                div()
                    .w_full()
                    .max_w(px(PAGE_CAP))
                    .mx_auto()
                    .pt(px(space::SCALE[6]))
                    .child(body)
                    .into_any_element(),
            ))
    }
}

/// O esqueleto enquanto a página carrega: capa + linhas de texto + linhas
/// da tabela.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("album-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[4]))
        .child(
            h_flex().w_full().gap(px(space::SCALE[6])).child(
                skeleton::block(tidal)
                    .w(px(hero::HERO_COVER))
                    .h(px(hero::HERO_COVER))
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

/// O estado vazio offline (sem cache de página): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("album-offline")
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
                div().child(messages::ALBUM_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("album-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `dead_track_in_page_skips_not_freezes` (Review Focus 1): numa página
    //! com uma faixa morta, `play_ids` é chamado a partir da linha, o
    //! player mostra o aviso (`Notice`) e a página segue renderizada —
    //! nada trava. Janela real, rede só no servidor local do `tidal`.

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
    use crate::player::PlayerState;
    use crate::session::tests::{USER_JSON, endpoints, local_server};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// A página do álbum 1 com duas faixas: a 1 é morta, a 2 existe.
    const ALBUM_TRACKS_TWO: &str = r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":1,"title":"Morta","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}]},{"id":2,"title":"Viva","duration":300,"artists":[{"id":8847,"name":"Daft Punk"}],"album":{"id":1,"title":"Album Um"}}]}"#;

    /// A faixa do catálogo que o teste pede.
    fn track_json(id: u64) -> String {
        format!(
            r#"{{"id":{id},"title":"Faixa {id}","duration":369,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
        )
    }

    /// A resposta `playbackinfopostpaywall` com manifesto BTS (o stream
    /// recusa no fetch falso — o que importa é a resolução).
    fn bts_playbackinfo(track_id: u64, stream_url: &str) -> String {
        let manifest = format!(
            r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
        );
        let escaped = manifest.replace('"', "\\\"");
        format!(
            r#"{{"trackId":{track_id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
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

    /// Um fetch que não serve nada (o stream da faixa viva recusa).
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
    async fn dead_track_in_page_skips_not_freezes(cx: &mut TestAppContext) {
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
        // A Home (rota inicial) não tem feed neste servidor.
        server.on(
            "GET",
            "/v2/home/feed/static",
            ScriptedResponse::json(404, "{}"),
        );
        server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
        // As seções finais da Home não têm dados aqui.
        server.on(
            "GET",
            "/v1/me/player/recently-played",
            ScriptedResponse::json(404, "{}"),
        );
        server.on("GET", "/v1/me/toptracks", ScriptedResponse::json(404, "{}"));
        // O álbum 1 com duas faixas: a 1 é morta (404 no catálogo), a 2 existe.
        server.on(
            "GET",
            "/v1/albums/1",
            ScriptedResponse::json(
                200,
                r#"{"id":1,"title":"Album Um","artists":[{"id":8847,"name":"Daft Punk"}],"numberOfTracks":2,"duration":500}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/albums/1/tracks",
            ScriptedResponse::json(200, ALBUM_TRACKS_TWO),
        );
        // A faixa morta: 404 no catálogo. A viva: resolve o manifesto.
        server.on(
            "GET",
            "/v1/tracks/1",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":404}"#),
        );
        server.on(
            "GET",
            "/v1/tracks/2",
            ScriptedResponse::json(200, &track_json(2)),
        );
        server.on(
            "GET",
            "/v1/tracks/2/playbackinfopostpaywall",
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(2, "https://cdn-teste/2.mp4?token=t1~b"),
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player.clone(), dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Navega para o álbum: a página carrega e as linhas renderizam.
        router.update(cx, |router, cx| {
            router.open(Route::Album(model::AlbumId(1)), cx)
        });
        until_visible(cx, window, "album-row-0").await;
        until_visible(cx, window, "album-row-1").await;

        // Toca DA PÁGINA a partir da linha 0 (a faixa morta está lá):
        // a tabela chama `play_ids` com os ids carregados.
        let album_view = shell.read_with(cx, |shell, _| shell.album_view().clone());
        let table = album_view.read_with(cx, |view, _| view.table().clone());
        table.update(cx, |table, cx| table.play_from(0, cx));

        // A faixa morta pula com aviso: o player mostra o Notice (e o
        // aviso não vaza URL nem token de stream).
        cx.condition(&player, |player, _| {
            matches!(player.state(), PlayerState::Notice(_))
        })
        .await;
        player.read_with(cx, |player, _| match player.state() {
            PlayerState::Notice(notice) => {
                assert!(
                    notice.contains("couldn't be played"),
                    "o aviso da faixa morta: {notice}"
                );
                assert!(!notice.contains("http"), "URL vazou: {notice}");
                assert!(!notice.contains("t1~"), "token vazou: {notice}");
            }
            other => panic!("o estado do player: {other:?}"),
        });
        assert_eq!(
            gets_to(&server, "/v1/tracks/1").len(),
            1,
            "o play foi tentado (a faixa morta foi pedida uma vez)"
        );

        // A página NÃO travou: as linhas seguem na tela e a página segue
        // pronta no armazenamento.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("album-row-0").is_some(),
                "a página segue renderizada depois do play"
            );
            assert!(
                window.try_find("album-row-1").is_some(),
                "a página segue renderizada depois do play"
            );
        })
        .unwrap();
        let pages = shell.read_with(cx, |shell, _| shell.pages().clone());
        pages.read_with(cx, |pages, _| {
            assert!(
                matches!(
                    pages.page(&Route::Album(model::AlbumId(1))),
                    Some(Loadable::Ready { .. })
                ),
                "a página segue pronta no armazenamento"
            );
        });
    }

    /// Uma janela de 100 faixas de um álbum de `total`.
    fn tracks_window(offset: u32, total: u32) -> String {
        let items: Vec<String> = (offset..(offset + 100).min(total))
            .map(|index| {
                format!(
                    r#"{{"id":{},"title":"Faixa {index}","duration":200}}"#,
                    100_000 + index
                )
            })
            .collect();
        format!(
            r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
            items.join(",")
        )
    }

    /// `album_table_rows_visible_in_window`: numa janela 1200x800 as linhas
    /// da tabela aparecem com altura, abaixo do cabeçalho da página, rolam
    /// junto com ela e só as visíveis (e uma folga) são montadas.
    #[gpui_kit::test]
    async fn album_table_rows_visible_in_window(cx: &mut TestAppContext) {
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
            "/v1/albums/3",
            ScriptedResponse::json(
                200,
                r#"{"id":3,"title":"Album Longo","artists":[{"id":8847,"name":"Daft Punk"}],"numberOfTracks":300,"duration":36000}"#,
            ),
        );
        for offset in [0, 100, 200] {
            server.on(
                "GET",
                "/v1/albums/3/tracks",
                ScriptedResponse::json(200, &tracks_window(offset, 300)),
            );
        }
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        let route = Route::Album(model::AlbumId(3));
        router.update(cx, |router, cx| router.open(route.clone(), cx));
        until_visible(cx, window, "album-row-0").await;

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let header = window.find("album-actions").bounds();
            let first = window.find("album-row-0");
            let second = window.find("album-row-1");
            assert!(first.visible(), "a linha 0 está recortada: {first:?}");
            assert_eq!(first.bounds().size.height, px(48.));
            assert!(first.bounds().size.width > px(0.));
            assert!(
                first.bounds().top() >= header.bottom(),
                "a linha 0 vem abaixo do cabeçalho: {first:?}"
            );
            assert!(second.visible(), "a linha 1 está recortada: {second:?}");
            assert_eq!(second.bounds().top(), first.bounds().bottom());
            assert!(
                window.try_find("album-row-40").is_none(),
                "linhas fora da janela não são montadas"
            );
        })
        .unwrap();

        // A página rola até o fim: a última linha aparece e a primeira sai.
        let handle = shell.update(cx, |shell, _| shell.scroll_handle_for_test(&route));
        assert!(
            handle.max_offset().y >= px(300. * 48. - 800.),
            "a rolagem da página cobre a lista inteira: {:?}",
            handle.max_offset()
        );
        handle.set_offset(point(px(0.), -handle.max_offset().y));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let last = window.find("album-row-299");
            assert!(last.visible(), "a última linha aparece: {last:?}");
            assert_eq!(last.bounds().size.height, px(48.));
            assert!(
                window.try_find("album-row-0").is_none(),
                "a primeira linha saiu da janela"
            );
            assert!(
                window.try_find("album-row-150").is_none(),
                "o meio da lista não é montado"
            );
        })
        .unwrap();
        // O scroll fundo da página pede a janela que apareceu.
        crate::session::tests::until(cx, Duration::from_secs(4), || {
            gets_to(&server, "/v1/albums/3/tracks").len() >= 2
        })
        .await;
    }
}
