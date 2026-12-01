//! O menu de contexto da faixa: as condições de cada entrada (puras, sobre
//! [`Facts`]) e os dois caminhos que o abrem numa janela real — o `…` e o
//! clique direito — contra o servidor HTTP local do `tidal`.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, AlbumRef, ArtistId, ArtistRef, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::{
    Entry, Facts, PickedEntry, PickedFacts, QueueRow, embed_code, entries, picked_entries,
};
use crate::blocks::ContentFilter;
use crate::downloads;
use crate::player::Player;
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server, until};
use crate::settings::Settings;
use crate::shared_library;
use crate::shell::Shell;
use crate::shell::like::download_label;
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
            picture: None,
        }],
        album: Some(AlbumRef {
            id: AlbumId(1),
            title: "Deep Cuts".into(),
            cover: None,
        }),
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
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
        requested: false,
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
            Entry::Share,
            Entry::CopyEmbed,
            Entry::Download { requested: false },
        ]
    );
}

/// "Download" vem depois do Compartilhar e antes do bloqueio da barra; com
/// a faixa guardada ou na fila, o item é o de tirar.
#[test]
fn download_follows_the_link_and_names_the_state() {
    let list = entries(
        &track(7),
        None,
        &Facts {
            requested: true,
            block: Some(false),
            ..facts()
        },
    );
    assert_eq!(
        list[list.len() - 4..],
        [
            Entry::Share,
            Entry::CopyEmbed,
            Entry::Download { requested: true },
            Entry::Block { blocked: false },
        ]
    );
    assert_eq!(download_label(false), "Download");
    assert_eq!(download_label(true), "Remove download");
}

/// No menu da seleção, "Download" é o último; só vira "Remove download" com
/// todas pedidas.
#[test]
fn picked_menu_ends_with_download() {
    for all_requested in [false, true] {
        let list = picked_entries(&PickedFacts {
            queueable: true,
            removable: false,
            all_liked: false,
            all_saved: false,
            all_requested,
        });
        assert_eq!(list.last(), Some(&PickedEntry::Download { all_requested }));
    }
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

/// O embed aponta o player do TIDAL para a faixa.
#[test]
fn embed_code_points_at_the_track() {
    let code = embed_code(TrackId(7));
    assert!(
        code.contains("https://embed.tidal.com/tracks/7\""),
        "{code}"
    );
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
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":42,"title":"Rosewood","duration":200,"explicit":true,"artists":[{"id":8847,"name":"Artista"}]},{"id":43,"title":"Limpa","duration":200,"allowStreaming":true,"artists":[{"id":8847,"name":"Artista"}]}]}"#,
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

/// A shell logada na página do álbum 1, com a tabela numerada pronta.
async fn on_album_page(cx: &mut TestAppContext) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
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
        "/v1/albums/1",
        ScriptedResponse::json(
            200,
            r#"{"id":1,"title":"Album Um","artists":[{"id":8847,"name":"Daft Punk"}],"cover":"7e58f111-5b1a-492a-aaf1-88fb55ce8a44","numberOfTracks":2,"duration":500}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/1/tracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":41,"title":"Faixa Um","duration":200},{"id":42,"title":"Faixa Dois","duration":220}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Album(AlbumId(1)), cx));
    for _ in 0..300 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("album-row-0").is_some()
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
    panic!("a tabela do álbum não apareceu");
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
    // O menu abre sob o cursor parado: conforme a altura do cabeçalho, o
    // item sob o cursor pode ter submenu ("Add to playlist"), e o `within`
    // exige um só `popup-menu`. Estaciona o mouse fora do menu.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("artist-top-row-0-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // O cabeçalho (capa + título) não tem rótulo: acha os itens pelo nome.
    let play = (0..24)
        .find(|index| item_label(cx, app.window, *index).as_deref() == Some("Play next"))
        .expect("Play next no menu");
    let add = (0..24)
        .find(|index| item_label(cx, app.window, *index).as_deref() == Some("Add to queue"))
        .expect("Add to queue no menu");
    assert!(play < add, "a fila vem antes");
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").click(add, cx);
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
    let play = (0..24)
        .find(|index| item_label(cx, app.window, *index).as_deref() == Some("Play next"))
        .expect("Play next no menu");
    assert!(play > 0, "o cabeçalho vem antes");
}

/// O hover na linha traz o play no lugar do número.
#[gpui_kit::test]
async fn row_hover_reveals_row_play(cx: &mut TestAppContext) {
    // A T22: a fileira do artista tem capa (a capa toca), sem número —
    // o hover que revela o play vive na tabela numerada do álbum.
    let app = on_album_page(cx).await;
    // O herói com capa empurra a tabela: rola para a fileira ficar visível.
    app.shell.update(cx, |shell, cx| {
        use gpui_kit::{point, px};
        shell
            .scroll_handle_for_test(&crate::router::Route::Album(AlbumId(1)))
            .set_offset(point(px(0.0), px(-300.0)));
        cx.notify();
    });
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("album-row-1", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let play = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("album-row-1-row-play").is_some()
        })
        .unwrap();
    assert!(play, "o hover mostra o row-play");
}

/// O `+` da linha abre o seletor de playlist.
#[gpui_kit::test]
async fn row_add_opens_playlist_picker(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-top-row-1-add", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let create = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .try_find_by_label("Create new playlist")
                .is_some()
        })
        .unwrap();
    assert!(create, "o + abre o seletor");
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
        app.player.read_with(cx, |player, cx| {
            Facts::read(&explicit, player, Route::Home, false, false, cx)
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
    assert!(list.contains(&Entry::Share));

    app.player.update(cx, |player, cx| {
        player.set_content_filter(ContentFilter::default(), cx);
        player.block_track(TrackId(42), cx);
    });
    let list = entries(&explicit, None, &facts_of(cx));
    assert!(!list.contains(&Entry::PlayNext));
    assert!(!list.contains(&Entry::AddToQueue));
}

/// A janela logada mínima para abrir o modal de compartilhar (sem página).
async fn share_window(cx: &mut TestAppContext) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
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
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    Harness {
        _server: server,
        window,
        shell,
        player,
    }
}

/// O modal de compartilhar cabe em 345: nenhum filho passa da largura.
#[gpui_kit::test]
async fn share_sheet_text_wraps_inside(cx: &mut TestAppContext) {
    let app = share_window(cx).await;
    let link = "https://tidal.com/browse/track/7".to_string();
    cx.update_window(app.window, |_, window, cx| {
        crate::shell::share_sheet::open_share_sheet(link, window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    let widths = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            [
                "share-sheet",
                "share-sheet-title",
                "share-sheet-note",
                "share-sheet-row",
            ]
            .iter()
            .map(|id| {
                let found = window
                    .try_find(*id)
                    .unwrap_or_else(|| panic!("{id} no modal"));
                (id.to_string(), f32::from(found.bounds().size.width))
            })
            .collect::<Vec<_>>()
        })
        .unwrap();
    for (id, width) in widths {
        assert!(width <= 345.0, "{id} com {width} passa de 345");
    }
}

/// O Copiar do modal grava o link e avisa.
#[gpui_kit::test]
async fn share_sheet_copy_writes_clipboard(cx: &mut TestAppContext) {
    let app = share_window(cx).await;
    let link = "https://tidal.com/browse/track/7".to_string();
    cx.update_window(app.window, |_, window, cx| {
        crate::shell::share_sheet::open_share_sheet(link, window, cx);
        window.render_frame(cx);
        window.click("share-sheet-copy", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let copied = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("https://tidal.com/browse/track/7"));
    let expected = crate::messages::LINK_COPIED.text().to_string();
    let toasts = app
        .shell
        .read_with(cx, |shell, cx| shell.toasts.read(cx).messages());
    assert!(toasts.contains(&expected), "copiou e avisou: {toasts:?}");
}

/// `track_menu_share_opens_sheet`: o "Compartilhar" da faixa abre o modal
/// direto (sem submenu) e o "Copiar código de incorporação" é item próprio
/// do mesmo grupo.
#[gpui_kit::test]
async fn track_menu_share_opens_sheet(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-top-row-1-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // Estaciona o mouse fora do menu (o `within` exige um só popup-menu).
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("artist-top-row-0-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(menu_open(cx, app.window), "o menu da faixa abriu");
    assert!(
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("track-menu-share-heading").is_none()
        })
        .unwrap(),
        "sem submenu de compartilhar"
    );
    let labels = (0..24)
        .filter_map(|index| item_label(cx, app.window, index))
        .collect::<Vec<_>>();
    assert!(
        labels.contains(&"Share".to_string()),
        "Compartilhar é item do menu: {labels:?}"
    );
    assert!(
        labels.contains(&"Copy embed code".to_string()),
        "o embed é item próprio: {labels:?}"
    );
    let share = (0..24)
        .find(|index| item_label(cx, app.window, *index).as_deref() == Some("Share"))
        .expect("Compartilhar no menu");
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").click(share, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("share-sheet").is_some(),
            "o Compartilhar abre o modal"
        );
        assert!(
            window.try_find("popup-menu").is_none(),
            "sem submenu pendente"
        );
    })
    .unwrap();
}

/// O cabeçalho do menu do item: álbum com capa mostra o `img` 38; o artista
/// mantém o glifo redondo.
#[gpui_kit::test]
async fn item_menu_head_shows_cover(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    // A fileira de ações do herói nasce na dobra: rola um pouco para o Mais
    // ficar visível antes do clique.
    app.shell.update(cx, |shell, cx| {
        use gpui_kit::{point, px};
        shell
            .scroll_handle_for_test(&crate::router::Route::Album(AlbumId(1)))
            .set_offset(point(px(0.0), px(-200.0)));
        cx.notify();
    });
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (cover, icon) = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            let cover = window
                .try_find("item-menu-head-cover")
                .map(|found| found.bounds());
            let icon = window.try_find("item-menu-head-icon").is_some();
            (cover, icon)
        })
        .unwrap();
    let bounds = cover.expect("álbum com capa mostra a capa");
    assert_eq!(f32::from(bounds.size.width), 38.0);
    assert_eq!(f32::from(bounds.size.height), 38.0);
    assert!(!icon, "com capa não há glifo");

    let app = on_artist_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (cover, icon) = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            let cover = window.try_find("item-menu-head-cover").is_some();
            let icon = window.try_find("item-menu-head-icon").is_some();
            (cover, icon)
        })
        .unwrap();
    assert!(!cover, "artista não tem capa");
    assert!(icon, "artista mantém o glifo");
}

/// "Download" no menu da linha põe a faixa na fila; reaberto, o item é
/// "Remove download", que a tira.
#[gpui_kit::test]
async fn row_menu_downloads_and_removes_the_track(cx: &mut TestAppContext) {
    let app = on_artist_page(cx).await;
    let state = tempfile::tempdir().expect("diretório temporário");
    let root = state.path().to_path_buf();
    let session = app.shell.read_with(cx, |shell, _| shell.session.clone());
    let downloads = cx.update(|cx| {
        shared_library::install(session.clone(), Some(root), cx);
        let settings = cx.new(|_| Settings::default());
        downloads::install(session, settings, cx)
    });
    until(cx, Duration::from_secs(5), || {
        downloads.read_with(cx, |downloads, _| downloads.ready())
    })
    .await;

    for (label, requested) in [("Download", true), ("Remove download", false)] {
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("artist-top-row-1-menu-button", cx);
        })
        .unwrap();
        cx.run_until_parked();
        // Como acima: estaciona o mouse fora do menu antes do `within`.
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.hover("artist-top-row-0-menu-button", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let index = (0..24)
            .find(|index| item_label(cx, app.window, *index).as_deref() == Some(label))
            .unwrap_or_else(|| panic!("o item {label}"));
        cx.update_window(app.window, |_, window, cx| {
            window.within("popup-menu").click(index, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            downloads.read_with(cx, |downloads, _| downloads.requested(43)),
            requested,
            "depois de {label}"
        );
    }
}
