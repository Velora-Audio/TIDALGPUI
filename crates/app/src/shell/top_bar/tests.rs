//! O dropdown da busca numa janela real: rolagem, Enter no destacado, linhas
//! e clique fora. Rede só contra o servidor HTTP local.

use std::time::Duration;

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
