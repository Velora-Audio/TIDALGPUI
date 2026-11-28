//! O menu de contexto da faixa: as condições de cada entrada (puras, sobre
//! [`Facts`]) e os dois caminhos que o abrem numa janela real — o `…` e o
//! clique direito — contra o servidor HTTP local do `tidal`.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, AlbumRef, ArtistId, ArtistRef, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::{Entry, Facts, QueueRow, entries};
use crate::blocks::ContentFilter;
use crate::player::Player;
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server, until};
use crate::shell::Shell;
use crate::shell::tests::{open_shell, signed_in_session, test_player};

fn track(id: u64) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: "Rosewood".into(),
        version: None,
        duration_secs: 200,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: vec![ArtistRef {
            id: ArtistId(8847),
            name: "Artista".into(),
        }],
        album: Some(AlbumRef {
            id: AlbumId(1),
            title: "Deep Cuts".into(),
            cover: None,
        }),
        quality: None,
        streamable: true,
        isrc: None,
    }
}

fn facts() -> Facts {
    Facts {
        playing: false,
        queueable: true,
        liked: false,
        saved: false,
        route: Route::Home,
        block: None,
        removable: false,
    }
}

/// O menu de uma faixa que não toca nem está barrada começa pela fila.
#[test]
fn menu_orders_queue_actions_first() {
    let list = entries(&track(7), None, &facts());
    assert_eq!(
        list,
        vec![
            Entry::PlayNext,
            Entry::AddToQueue,
            Entry::AddToPlaylist,
            Entry::Like { liked: false },
            Entry::SaveLater { saved: false },
            Entry::TrackRadio,
            Entry::GoToAlbum(AlbumId(1)),
            Entry::GoToArtist(vec![(ArtistId(8847), "Artista".into())]),
            Entry::CopyLink,
        ]
    );
}

/// A faixa tocando não tem "Play next" (e ganha "Credits").
#[test]
fn playing_menu_has_no_play_next() {
    let list = entries(
        &track(7),
        None,
        &Facts {
            playing: true,
            ..facts()
        },
    );
    assert!(!list.contains(&Entry::PlayNext));
    assert!(list.contains(&Entry::AddToQueue));
    assert!(list.contains(&Entry::Credits));
    assert!(
        !entries(&track(7), None, &facts()).contains(&Entry::Credits),
        "Credits fala da faixa em reprodução"
    );
}

/// Na página do próprio álbum não há "Go to album"; em outra, há.
#[test]
fn go_to_album_hidden_on_own_album() {
    let own = Facts {
        route: Route::Album(AlbumId(1)),
        ..facts()
    };
    assert!(
        !entries(&track(7), None, &own)
            .iter()
            .any(|entry| matches!(entry, Entry::GoToAlbum(_)))
    );
    let other = Facts {
        route: Route::Album(AlbumId(2)),
        ..facts()
    };
    assert!(entries(&track(7), None, &other).contains(&Entry::GoToAlbum(AlbumId(1))));
}

/// "Remove from playlist" só na linha de uma playlist da conta.
#[test]
fn remove_from_playlist_only_when_editable() {
    assert!(!entries(&track(7), None, &facts()).contains(&Entry::RemoveFromPlaylist));
    let editable = Facts {
        removable: true,
        ..facts()
    };
    assert!(entries(&track(7), None, &editable).contains(&Entry::RemoveFromPlaylist));
}

/// "Remove from queue" só nas linhas futuras da fila (*Playing next* e
/// *Next up*).
#[test]
fn remove_from_queue_only_for_upcoming_rows() {
    assert!(
        !entries(&track(7), None, &facts())
            .iter()
            .any(|entry| matches!(entry, Entry::RemoveFromQueue(_)))
    );
    for row in [QueueRow::PlayingNext(2), QueueRow::NextUp(1)] {
        let list = entries(&track(7), Some(row), &facts());
        assert!(list.contains(&Entry::RemoveFromQueue(row)));
    }
}

const IDS: &str = "/v1/users/12345678/favorites/ids";

struct Harness {
    /// O servidor vive até o fim do teste.
    _server: TestServer,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    player: Entity<Player>,
}

fn artist_script(server: &TestServer) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(200, r#"{"id":8847,"name":"Artista"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":42,"title":"Rosewood","duration":200,"explicit":true,"artists":[{"id":8847,"name":"Artista"}]},{"id":43,"title":"Limpa","duration":200,"artists":[{"id":8847,"name":"Artista"}]}]}"#,
        ),
    );
}

/// A shell logada na página do artista, com a tabela das top tracks pronta.
async fn on_artist_page(cx: &mut TestAppContext) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
    artist_script(&server);
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Artist(ArtistId(8847)), cx)
    });
    for _ in 0..300 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("artist-top-row-0").is_some()
            })
            .unwrap();
        if found {
            return Harness {
                _server: server,
                window,
                shell,
                player,
            };
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("a tabela do artista não apareceu");
}

/// O texto do item `index` do menu aberto, ou `None` sem item.
fn item_label(cx: &mut TestAppContext, window: AnyWindowHandle, index: usize) -> Option<String> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .try_find(index)
            .and_then(|item| item.label().map(str::to_string))
    })
    .unwrap()
}

fn menu_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find("popup-menu").is_some()
    })
    .unwrap()
}

/// O `…` da linha abre o menu com "Play next" e "Add to queue"; escolher
/// "Add to queue" enfileira a faixa e avisa.
#[gpui_kit::test]
async fn row_menu_lists_play_next_and_add_to_queue(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-top-row-1-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(item_label(cx, app.window, 0).as_deref(), Some("Play next"));
    assert_eq!(
        item_label(cx, app.window, 1).as_deref(),
        Some("Add to queue")
    );
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    until(cx, Duration::from_secs(3), || {
        app.player.read_with(cx, |player, _| {
            player
                .queue_view()
                .queued
                .iter()
                .any(|queued| queued.id == 43)
        })
    })
    .await;
    let toasts = app
        .shell
        .read_with(cx, |shell, cx| shell.toasts.read(cx).messages());
    assert_eq!(toasts, vec!["Added to queue".to_string()]);
}

/// O clique direito na linha abre o MESMO menu, no ponteiro.
#[gpui_kit::test]
async fn right_click_opens_menu(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    assert!(!menu_open(cx, app.window));
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("artist-top-row-1", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(menu_open(cx, app.window), "o menu abriu");
    assert_eq!(item_label(cx, app.window, 0).as_deref(), Some("Play next"));
}

/// Faixa barrada pelo filtro de conteúdo ou bloqueada não tem "Play next"
/// nem "Add to queue" — as demais entradas continuam.
#[gpui_kit::test]
async fn add_to_queue_blocked_track_hidden(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    let explicit = {
        let mut explicit = track(42);
        explicit.explicit = true;
        explicit
    };
    let facts_of = |cx: &mut TestAppContext| {
        app.player.read_with(cx, |player, _| {
            Facts::read(&explicit, player, Route::Home, false, false)
        })
    };
    assert!(facts_of(cx).queueable, "tudo permitido: entra na fila");

    app.player.update(cx, |player, cx| {
        player.set_content_filter(
            ContentFilter {
                explicit: false,
                ai: true,
            },
            cx,
        )
    });
    let list = entries(&explicit, None, &facts_of(cx));
    assert!(!list.contains(&Entry::PlayNext));
    assert!(!list.contains(&Entry::AddToQueue));
    assert!(list.contains(&Entry::CopyLink));

    app.player.update(cx, |player, cx| {
        player.set_content_filter(ContentFilter::default(), cx);
        player.block_track(TrackId(42), cx);
    });
    let list = entries(&explicit, None, &facts_of(cx));
    assert!(!list.contains(&Entry::PlayNext));
    assert!(!list.contains(&Entry::AddToQueue));
}
