//! O dropdown da busca numa janela real: rolagem, Enter no destacado, linhas
//! e clique fora. Rede só contra o servidor HTTP local.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Entity, ScrollDelta, TestAppContext, Window, point, px,
};
use tidalgpui_library::{RecentKind, RecentSearch};
use tidalgpui_model::{ArtistId, PlaylistId, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::player::{Player, PlayerState};
use crate::router::{Route, Router};
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::Shell;
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::theme::tokens::layout;

/// Uma faixa explícita, uma playlist e artistas até dar `count` hits.
fn suggestions(count: usize) -> String {
    let mut hits = vec![
        r#"{"type":"TRACKS","value":{"id":7,"title":"Faixa","duration":200,"explicit":true,"allowStreaming":true,"artists":[{"id":8,"name":"Artista"}]}}"#.to_string(),
        r#"{"type":"PLAYLISTS","value":{"uuid":"0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a22","title":"Essenciais","numberOfTracks":50,"duration":12000,"creator":{"id":0},"image":null}}"#.to_string(),
    ];
    for index in 2..count {
        hits.push(format!(
            r#"{{"type":"ARTISTS","value":{{"id":{},"name":"Artista {index}","picture":null}}}}"#,
            100 + index
        ));
    }
    format!(r#"{{"directHits":[{}]}}"#, hits.join(","))
}

struct Search {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    router: Entity<Router>,
    player: Entity<Player>,
    _server: TestServer,
    _dir: tempfile::TempDir,
}

impl Search {
    fn frame<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx)
        })
        .unwrap()
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.frame(cx, |window, cx| window.press(key, cx));
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        self.frame(cx, |window, cx| window.click(id, cx));
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        self.frame(cx, |window, _| window.try_find(id).is_some())
    }

    /// A linha cabe inteira na parte visível do dropdown?
    fn reachable(&self, cx: &mut TestAppContext, list: &'static str, row: &'static str) -> bool {
        self.frame(cx, |window, _| {
            let list = window.find(list).bounds();
            let row = window.find(row).bounds();
            row.top() >= list.top() && row.bottom() <= list.bottom()
        })
    }

    fn wheel(&self, cx: &mut TestAppContext, list: &'static str, delta: f32) {
        self.frame(cx, |window, cx| {
            window.scroll(list, ScrollDelta::Pixels(point(px(0.), px(delta))), cx)
        });
        cx.run_until_parked();
    }

    fn route(&self, cx: &mut TestAppContext) -> Route {
        self.router
            .read_with(cx, |router, _| router.current().clone())
    }
}

/// Abre a shell numa janela baixa, digita na busca e espera o dropdown.
async fn search(cx: &mut TestAppContext, count: usize) -> Search {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/suggestions/",
        ScriptedResponse::json(200, &suggestions(count)),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 500.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    let search = Search {
        window,
        shell,
        router,
        player,
        _server: server,
        _dir: dir,
    };
    search.click(cx, "search-input");
    search.frame(cx, |window, cx| window.input("a", cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if search.shows(cx, "suggestion-0") {
            return search;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o dropdown não abriu");
}

#[gpui_kit::test]
async fn dropdown_rows_reachable_by_scroll(cx: &mut TestAppContext) {
    let search = search(cx, 12).await;
    const LIST: &str = "suggestions-dropdown";
    assert!(!search.reachable(cx, LIST, "suggestion-11"));
    // Acima da barra do player.
    search.frame(cx, |window, _| {
        assert!(window.find(LIST).bounds().bottom() <= px(500. - 88.));
    });

    search.wheel(cx, LIST, -2000.);
    assert!(search.reachable(cx, LIST, "suggestion-11"));
    search.wheel(cx, LIST, 2000.);
    assert!(search.reachable(cx, LIST, "suggestion-0"));

    // As setas levam a lista junto com o destaque.
    search.press(cx, "up");
    search.frame(cx, |_, _| {});
    assert!(search.reachable(cx, LIST, "suggestion-11"));

    search.click(cx, "suggestion-11");
    assert_eq!(search.route(cx), Route::Artist(ArtistId(111)));
}

#[gpui_kit::test]
async fn recent_rows_reachable_by_scroll(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    let bar = search
        .shell
        .read_with(cx, |shell, _| shell.search().clone());
    // Campo vazio; sem banco no teste, as recentes entram direto.
    search.press(cx, "backspace");
    bar.update(cx, |bar, cx| {
        bar.recents = (0..10)
            .map(|index| RecentSearch {
                kind: RecentKind::Artist,
                id: (200 + index).to_string(),
                title: format!("Recente {index}"),
                subtitle: String::new(),
                cover: None,
            })
            .collect();
        bar.open = true;
        cx.notify();
    });
    const LIST: &str = "recent-searches";
    assert!(!search.reachable(cx, LIST, "recent-9"));

    search.wheel(cx, LIST, -2000.);
    assert!(search.reachable(cx, LIST, "recent-9"));
    search.click(cx, "recent-9");
    assert_eq!(search.route(cx), Route::Artist(ArtistId(209)));
}

/// O cliente das imagens que grava as URLs pedidas e recusa todas (sem
/// rede no teste; o pedido prova que o `img` renderizou com aquela URL).
#[derive(Clone, Default)]
struct RecordingImages(Arc<Mutex<Vec<String>>>);

impl HttpClient for RecordingImages {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        request: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send>> {
        self.0
            .lock()
            .expect("as urls pedidas")
            .push(request.uri().to_string());
        Box::pin(async { Err(anyhow::anyhow!("sem rede no teste")) })
    }
}

/// A recente de playlist usa a quadrada (não a larga) e mostra quem criou.
#[test]
fn recent_playlist_uses_square_image() {
    use tidalgpui_model as model;
    let square = model::Image("11111111-2222-3333-4444-555566667771".to_string());
    let wide = model::Image("22222222-2222-3333-4444-555566667772".to_string());
    let playlist = model::Playlist {
        id: model::PlaylistId("aaaaaaaa-1111-4222-8333-444444444444".to_string()),
        title: "Lista".to_string(),
        description: None,
        creator_name: Some("Ada".to_string()),
        image: Some(wide),
        square_image: Some(square.clone()),
        number_of_tracks: 2,
        duration_secs: 400,
        last_updated: None,
        public: None,
        followers: None,
    };
    let item = super::recent_of(&model::SearchTopHit::Playlist(playlist));
    assert_eq!(
        item.cover,
        Some(crate::shell::pages::cards::cover_url(&square)),
        "a quadrada vence a larga"
    );
    assert!(
        item.subtitle.contains("Ada"),
        "o subtítulo mostra quem criou: {}",
        item.subtitle
    );
}

/// A linha de recente cabe em duas linhas de texto (44 px) sem transbordar.
#[gpui_kit::test]
async fn recent_row_fits_two_lines(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    let bar = search
        .shell
        .read_with(cx, |shell, _| shell.search().clone());
    // Campo vazio; sem banco no teste, a recente entra direto.
    search.press(cx, "backspace");
    bar.update(cx, |bar, cx| {
        bar.recents = vec![RecentSearch {
            kind: RecentKind::Playlist,
            id: "400".to_string(),
            title: "Uma lista com nome bem comprido".to_string(),
            subtitle: "Ada Lovelace".to_string(),
            cover: None,
        }];
        bar.open = true;
        cx.notify();
    });
    let height = search.frame(cx, |window, _| {
        window
            .try_find("recent-0")
            .map(|found| f32::from(found.bounds().size.height))
    });
    assert!(
        height.is_some_and(|height| height >= 44.0),
        "a recente cabe em duas linhas: {height:?}"
    );
}

/// As buscas recentes mostram a capa (ou o placeholder sem capa), como as
/// sugestões: cada linha tem o `recent-{i}-cover`, e a capa com URL sai
/// para a rede (o `img` renderizou com ela).
#[gpui_kit::test]
async fn recent_searches_show_cover(cx: &mut TestAppContext) {
    const COVER: &str = "https://cdn.tidal.com/capa-recents-0.jpg";
    let search = search(cx, 3).await;
    let images = RecordingImages::default();
    cx.update(|cx| cx.set_http_client(Arc::new(images.clone())));
    let bar = search
        .shell
        .read_with(cx, |shell, _| shell.search().clone());
    // Campo vazio; sem banco no teste, as recentes entram direto.
    search.press(cx, "backspace");
    bar.update(cx, |bar, cx| {
        bar.recents = vec![
            RecentSearch {
                kind: RecentKind::Album,
                id: "300".to_string(),
                title: "Com capa".to_string(),
                subtitle: "Artista".to_string(),
                cover: Some(COVER.to_string()),
            },
            RecentSearch {
                kind: RecentKind::Artist,
                id: "301".to_string(),
                title: "Sem capa".to_string(),
                subtitle: String::new(),
                cover: None,
            },
        ];
        bar.open = true;
        cx.notify();
    });
    // O pedido da imagem é assíncrono: espera o `img` da recente ir à rede.
    for _ in 0..500 {
        cx.run_until_parked();
        search.frame(cx, |_, _| {});
        if !images.0.lock().expect("as urls pedidas").is_empty() {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert!(
        search.shows(cx, "recent-0-cover"),
        "a recente com capa não mostra a capa"
    );
    assert!(
        search.shows(cx, "recent-1-cover"),
        "a recente sem capa não mostra o placeholder"
    );
    assert_eq!(
        *images.0.lock().expect("as urls pedidas"),
        vec![COVER.to_string()],
        "só a capa da recente com cover sai para a rede"
    );
}

#[gpui_kit::test]
async fn enter_opens_highlighted_hit(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    search.press(cx, "down");
    search.press(cx, "down");
    search.press(cx, "enter");

    assert_eq!(
        search.route(cx),
        Route::Playlist(PlaylistId("0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a22".into()))
    );
    assert!(!search.shows(cx, "suggestions-dropdown"));
}

#[gpui_kit::test]
async fn dropdown_rows_show_kind_explicit_and_more(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    for id in [
        "suggestion-0-cover",
        "suggestion-0-kind",
        "suggestion-0-explicit",
        "suggestion-0-more",
        "suggestion-2-more",
    ] {
        assert!(search.shows(cx, id), "faltou {id}");
    }
    assert!(!search.shows(cx, "suggestion-1-explicit"));

    // O `…` abre o menu sem abrir o item, e o dropdown segue lá.
    search.click(cx, "suggestion-2-more");
    assert_eq!(search.route(cx), Route::Home);
    assert!(search.shows(cx, "suggestions-dropdown"));
    // Com o menu aberto, um clique nele (fora do dropdown) não o fecha.
    let bar = search
        .shell
        .read_with(cx, |shell, _| shell.search().clone());
    assert!(bar.read_with(cx, |bar, _| bar.menu_open));
}

#[gpui_kit::test]
async fn outside_click_closes_dropdown(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;

    search.click(cx, "nav-back");
    assert!(!search.shows(cx, "suggestions-dropdown"));

    // Voltar ao campo traz as sugestões de novo.
    search.click(cx, "search-input");
    assert!(search.shows(cx, "suggestions-dropdown"));
}

/// O campo cresce de 280 para 400 com o foco e volta sem ele.
#[gpui_kit::test]
async fn search_field_grows_on_focus(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    let bar = search
        .shell
        .read_with(cx, |shell, _| shell.search().clone());
    // A largura assentada, passada a animação. No teste não há quadro de
    // animação (e o relógio é o do executor): o avanço e o `notify` fazem o
    // papel dele.
    let width = |cx: &mut TestAppContext| {
        search.frame(cx, |_, _| {});
        cx.executor().advance_clock(Duration::from_millis(150));
        bar.update(cx, |_, cx| cx.notify());
        search.frame(cx, |window, _| {
            window.find("search-field").bounds().size.width
        })
    };
    assert_eq!(width(cx), px(400.));
    search.frame(cx, |window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(width(cx), px(280.));
}

#[gpui_kit::test]
async fn enter_on_track_hit_plays_it(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    let before = search.route(cx);
    search.press(cx, "down");
    search.press(cx, "enter");

    let playing = search.player.read_with(cx, |player, _| {
        matches!(player.state(), PlayerState::Loading { id } | PlayerState::Playing { id, .. } if *id == TrackId(7))
    });
    assert!(playing, "a faixa do dropdown não tocou");
    assert_eq!(search.route(cx), before);
    assert!(!search.shows(cx, "suggestions-dropdown"));
}

#[gpui_kit::test]
async fn enter_on_artist_hit_opens_page(cx: &mut TestAppContext) {
    let search = search(cx, 3).await;
    search.press(cx, "down");
    search.press(cx, "down");
    search.press(cx, "down");
    search.press(cx, "enter");

    assert_eq!(search.route(cx), Route::Artist(ArtistId(102)));
    assert!(!search.shows(cx, "suggestions-dropdown"));
}

/// Os cantos do elemento na janela: `(esquerda, topo, direita, base)`.
fn edges(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> [f32; 4] {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window
            .try_find(id.clone())
            .unwrap_or_else(|| panic!("falta o elemento {id}"))
            .bounds();
        [
            f32::from(bounds.left()),
            f32::from(bounds.top()),
            f32::from(bounds.right()),
            f32::from(bounds.bottom()),
        ]
    })
    .unwrap()
}

/// A barra superior flutua sobre a coluna e o conteúdo rola por baixo dela:
/// o overlay ocupa o topo da coluna (sem cobrir a sidebar), a página nasce
/// com o recuo do header e o clique na volta alcança a barra mesmo com o
/// conteúdo rolado para baixo dela.
#[gpui_kit::test]
async fn top_bar_overlays_content_column(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const UUID: &str = "aaaaaaaa-1111-4222-8333-444444444444";
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A Home (rota inicial) não tem dados aqui.
    for path in [
        "/v2/home/feed/static",
        "/v1/pages/home",
        "/v1/me/player/recently-played",
        "/v1/me/toptracks",
    ] {
        server.on("GET", path, ScriptedResponse::json(404, "{}"));
    }
    // A playlist alta: 30 faixas para a página rolar.
    server.on(
        "GET",
        &format!("/v1/playlists/{UUID}"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"uuid":"{UUID}","title":"Overlay","numberOfTracks":30,"duration":6000,"publicPlaylist":true,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}"#
            ),
        ),
    );
    let items = (0..30)
        .map(|index| {
            format!(
                r#"{{"type":"track","item":{{"id":{},"title":"Track {index}","duration":200,"dateAdded":"2026-09-01T10:00:00.000+0000","artists":[{{"id":8847,"name":"Daft Punk"}}],"album":{{"id":1,"title":"Album Um","cover":"cccc1111-2222-3333-4444-555566667780"}}}}}}"#,
                100 + index
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    server.on(
        "GET",
        &format!("/v1/playlists/{UUID}/items"),
        ScriptedResponse::json(
            200,
            &format!(r#"{{"limit":100,"offset":0,"totalNumberOfItems":30,"items":[{items}]}}"#),
        ),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{UUID}/recommendations/items"),
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Playlist(PlaylistId(UUID.into())), cx)
    });
    // A tabela é janelada: só as linhas visíveis existem (a 29 nasce na
    // rolagem). O herói e a primeira linha provam que a página carregou.
    for _ in 0..500 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("playlist-hero".to_string()).is_some()
                    && window.try_find("playlist-row-0".to_string()).is_some()
            })
            .unwrap();
        if found {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert!(
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("playlist-hero".to_string()).is_some()
                && window.try_find("playlist-row-0".to_string()).is_some()
        })
        .unwrap(),
        "a página da playlist não carregou"
    );

    // O overlay existe no topo da coluna, com a altura do header, sem
    // cobrir a sidebar (começa onde o painel dela termina).
    let overlay = edges(cx, window, "top-bar-overlay");
    let page = edges(cx, window, "page-column");
    let sidebar = edges(cx, window, "sidebar-panel");
    assert_eq!(
        [overlay[0], overlay[1], overlay[2]],
        [page[0], page[1], page[2]],
        "o overlay ocupa o topo da coluna: {overlay:?} {page:?}"
    );
    assert_eq!(
        overlay[0], sidebar[2],
        "o overlay não cobre a sidebar: {overlay:?} {sidebar:?}"
    );
    assert_eq!(
        overlay[3] - overlay[1],
        layout::HEADER_HEIGHT,
        "o overlay tem a altura do header: {overlay:?}"
    );
    // A página nasce com o recuo do header (não embaixo da barra).
    let body = edges(cx, window, "playlist-page");
    assert_eq!(
        body[1] - page[1],
        layout::HEADER_HEIGHT,
        "a página nasce abaixo do header: {body:?} {page:?}"
    );

    // Rola a página: o conteúdo passa por baixo do header.
    shell.update(cx, |shell, cx| {
        let route = router.read(cx).current().clone();
        shell
            .scroll_handle_for_test(&route)
            .set_offset(point(px(0.), px(-400.)));
        cx.notify();
    });
    cx.run_until_parked();
    let overlay = edges(cx, window, "top-bar-overlay");
    let hero = edges(cx, window, "playlist-hero");
    assert!(
        hero[1] < overlay[3],
        "a página rolada fica sob o header: {hero:?} {overlay:?}"
    );

    // Com o conteúdo por baixo, o clique na volta alcança a barra.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-back", cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Home, "a volta no overlay navega");
    });
}

/// Com o modo offline ligado, a faixa vai para dentro do overlay (que
/// cresce além do header) e ele segue ancorado no topo da coluna.
#[gpui_kit::test]
async fn top_bar_overlay_keeps_offline_banner_inside(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open_shell_with(
        cx,
        session.clone(),
        player,
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("offline-banner".to_string()).is_none(),
            "online não tem faixa"
        );
    })
    .unwrap();
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    for _ in 0..500 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("offline-banner".to_string()).is_some()
            })
            .unwrap();
        if found {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    let overlay = edges(cx, window, "top-bar-overlay");
    let banner = edges(cx, window, "offline-banner");
    let page = edges(cx, window, "page-column");
    assert!(
        banner[0] >= overlay[0]
            && banner[2] <= overlay[2]
            && banner[1] >= overlay[1]
            && banner[3] <= overlay[3],
        "a faixa mora dentro do overlay: {banner:?} {overlay:?}"
    );
    assert_eq!(
        overlay[1], page[1],
        "o overlay segue no topo da coluna: {overlay:?} {page:?}"
    );
}
