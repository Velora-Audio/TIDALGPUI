//! A seleção múltipla das tabelas de faixas numa janela real da shell, pelos
//! mesmos cliques e teclas do usuário, contra o servidor HTTP local do
//! `tidal`: Shift estende, Ctrl alterna, Delete tira só de playlist da
//! conta e a seleção segue as linhas EXIBIDAS (filtro e ordem).

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, Modifiers, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_tidal::test_server::{RecordedRequest, ScriptedResponse, TestServer};

use super::{Selection, picked_label};
use crate::router::Route;
use crate::session::Session;
use crate::session::tests::{USER_JSON, local_server};
use crate::shell::Shell;
use crate::shell::pages::track_table::{SortColumn, SortDir, TrackTable};
use crate::shell::tests::{open_shell, signed_in_session, test_player};

/// A playlist da conta.
const OWN: &str = "aaaaaaaa-1111-4222-8333-444444444444";
/// A playlist de outra pessoa (fora da lista da conta).
const FOREIGN: &str = "cccccccc-1111-4222-8333-444444444444";

const TITLES: [&str; 5] = ["Alpha", "Bravo", "Charlie", "Delta", "Echo"];
const ALBUMS: [&str; 5] = ["Quinto", "Quarto", "Terceiro", "Segundo", "Primeiro"];

fn items_path(uuid: &str) -> String {
    format!("/v1/playlists/{uuid}/items")
}

/// A página de itens com as faixas `keep` (posições de `TITLES`).
fn items_json(keep: &[usize]) -> String {
    let items: Vec<String> = keep
        .iter()
        .map(|index| {
            format!(
                r#"{{"type":"track","item":{{"id":{},"title":"{}","duration":200,"artists":[{{"id":8847,"name":"Zed"}}],"album":{{"id":{},"title":"{}"}}}}}}"#,
                11 + index,
                TITLES[*index],
                70 + index,
                ALBUMS[*index]
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{}]}}"#,
        keep.len(),
        items.join(",")
    )
}

fn playlist_json(uuid: &str, title: &str) -> String {
    format!(
        r#"{{"uuid":"{uuid}","title":"{title}","numberOfTracks":5,"duration":1000,"publicPlaylist":false,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}"#
    )
}

fn account(server: &TestServer) {
    server.on(
        "GET",
        &items_path(OWN),
        ScriptedResponse::json(200, &items_json(&[0, 1, 2, 3, 4])).with_header("ETag", "v-1"),
    );
    account_without_own_items(server);
}

/// A conta sem a lista de faixas da própria playlist.
fn account_without_own_items(server: &TestServer) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/ids",
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{}]}}"#,
                playlist_json(OWN, "My Friday")
            ),
        ),
    );
    for (uuid, title) in [(OWN, "My Friday"), (FOREIGN, "Somebody's")] {
        server.on(
            "GET",
            &format!("/v1/playlists/{uuid}"),
            ScriptedResponse::json(200, &playlist_json(uuid, title)).with_header("ETag", "meta"),
        );
    }
    server.on(
        "GET",
        &items_path(FOREIGN),
        ScriptedResponse::json(200, &items_json(&[0, 1, 2, 3, 4])).with_header("ETag", "v-1"),
    );
}

struct App {
    server: TestServer,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    session: Entity<Session>,
}

/// A shell logada na página da playlist `uuid`, com as cinco linhas.
async fn on_playlist(cx: &mut TestAppContext, uuid: &str) -> App {
    cx.executor().allow_parking();
    let server = local_server();
    account(&server);
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session.clone(), player);
    cx.update(|cx| cx.set_reduce_motion(true));
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Playlist(model::PlaylistId(uuid.into())), cx)
    });
    let app = App {
        server,
        window,
        shell,
        session,
    };
    until_visible(cx, app.window, "playlist-row-4").await;
    app
}

fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

async fn wait(
    cx: &mut TestAppContext,
    what: &str,
    mut done: impl FnMut(&mut TestAppContext) -> bool,
) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("não aconteceu: {what}");
}

async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    wait(cx, id, |cx| visible(cx, window, id)).await;
}

async fn until_gone(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    wait(cx, &format!("{id} sumir"), |cx| !visible(cx, window, id)).await;
}

fn table(cx: &mut TestAppContext, app: &App) -> Entity<TrackTable> {
    let view = app
        .shell
        .read_with(cx, |shell, _| shell.playlist_view().clone());
    view.read_with(cx, |view, _| view.table().clone())
}

fn click_with(cx: &mut TestAppContext, app: &App, row: usize, modifiers: Modifiers) {
    let id = format!("playlist-row-{row}");
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(id, modifiers, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, app: &App, row: usize) {
    click_with(cx, app, row, Modifiers::default());
}

fn shift_click(cx: &mut TestAppContext, app: &App, row: usize) {
    click_with(cx, app, row, Modifiers::shift());
}

fn ctrl_click(cx: &mut TestAppContext, app: &App, row: usize) {
    click_with(cx, app, row, Modifiers::control());
}

/// Rola a página para trazer o fim à vista: a barra do player flutua
/// sobre a base e retém os cliques (ver `gap_click_does_not_pass_through`);
/// sem rolar, o centro das últimas linhas cai embaixo dela e o clique não
/// chega, como para o usuário que precisa rolar até elas.
fn scroll_down(cx: &mut TestAppContext, app: &App) {
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.scroll(
            "playlist-row-0",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(-200.0))),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
}

fn press(cx: &mut TestAppContext, app: &App, key: &str) {
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn picked(cx: &mut TestAppContext, table: &Entity<TrackTable>) -> Vec<usize> {
    table.read_with(cx, |table, cx| table.picked_rows(cx))
}

fn sent(server: &TestServer, method: &str, path_prefix: &str) -> Vec<RecordedRequest> {
    server
        .requests()
        .into_iter()
        .filter(|request| {
            request.method == method
                && request
                    .path
                    .split('?')
                    .next()
                    .is_some_and(|path| path.starts_with(path_prefix))
        })
        .collect()
}

fn toasts(cx: &mut TestAppContext, app: &App) -> Vec<String> {
    app.shell
        .read_with(cx, |shell, cx| shell.toasts.read(cx).messages())
}

/// A posição do item `text` no menu aberto.
fn menu_index(cx: &mut TestAppContext, app: &App, text: &str) -> Option<usize> {
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find("popup-menu")?;
        let menu = window.within("popup-menu");
        (0..24).find(|index| {
            menu.try_find(*index)
                .is_some_and(|item| item.label() == Some(text))
        })
    })
    .unwrap()
}

fn right_click(cx: &mut TestAppContext, app: &App, row: usize) {
    let id = format!("playlist-row-{row}");
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn head_label(cx: &mut TestAppContext, app: &App) -> Option<String> {
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find("picked-menu-head")
            .and_then(|head| head.label().map(str::to_string))
    })
    .unwrap()
}

/// Shift+clique estende do âncora ao clicado, em linhas inteiras.
#[gpui_kit::test]
async fn shift_click_selects_range(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    click(cx, &app, 1);
    assert_eq!(picked(cx, &table), [1], "o clique escolhe só a linha");
    shift_click(cx, &app, 3);
    assert_eq!(picked(cx, &table), [1, 2, 3]);
    // O âncora fica: Shift de novo em outra linha refaz o intervalo.
    shift_click(cx, &app, 0);
    assert_eq!(picked(cx, &table), [0, 1]);
    // Um clique simples volta a uma linha só (rolando até ela, que nasce
    // embaixo da barra do player).
    scroll_down(cx, &app);
    click(cx, &app, 4);
    assert_eq!(picked(cx, &table), [4]);
}

/// Ctrl+clique liga e desliga a linha, sem tirar as outras.
#[gpui_kit::test]
async fn ctrl_click_toggles_row(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    click(cx, &app, 0);
    ctrl_click(cx, &app, 2);
    assert_eq!(picked(cx, &table), [0, 2]);
    ctrl_click(cx, &app, 0);
    assert_eq!(picked(cx, &table), [2]);
    // A última linha nasce embaixo da barra do player: rola até ela.
    scroll_down(cx, &app);
    ctrl_click(cx, &app, 4);
    assert_eq!(picked(cx, &table), [2, 4]);
}

/// Delete tira as linhas escolhidas só da playlist da conta (com o ETag e
/// o aviso); numa playlist alheia nada sai.
#[gpui_kit::test]
async fn delete_removes_picked_from_editable_playlist_only(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    // A varredura das posições e, depois do DELETE, a releitura da página.
    let items = items_path(OWN);
    app.server.on(
        "GET",
        &items,
        ScriptedResponse::json(200, &items_json(&[0, 1, 2, 3, 4])).with_header("ETag", "v-1"),
    );
    app.server.on(
        "GET",
        &items,
        ScriptedResponse::json(200, &items_json(&[1, 3, 4])).with_header("ETag", "v-2"),
    );
    app.server.on(
        "DELETE",
        &format!("{}/2,0", items_path(OWN)),
        ScriptedResponse::json(200, "{}").with_header("ETag", "v-2"),
    );
    let table = table(cx, &app);
    click(cx, &app, 0);
    ctrl_click(cx, &app, 2);
    press(cx, &app, "delete");
    wait(cx, "o DELETE", |_| {
        !sent(&app.server, "DELETE", &items_path(OWN)).is_empty()
    })
    .await;
    let delete = sent(&app.server, "DELETE", &items_path(OWN)).remove(0);
    assert!(delete.path.contains("/items/2,0"), "{}", delete.path);
    assert_eq!(delete.header("If-None-Match"), Some("v-1"));
    until_gone(cx, app.window, "playlist-row-3").await;
    assert!(visible(cx, app.window, "playlist-row-2"));
    wait(cx, "o aviso", |cx| {
        toasts(cx, &app)
            .iter()
            .any(|toast| toast == "Removed 2 tracks from playlist")
    })
    .await;
    assert!(picked(cx, &table).is_empty(), "a seleção some depois");

    // Playlist alheia: Delete não faz nada e a seleção fica.
    let other = on_playlist(cx, FOREIGN).await;
    let other_table = self::table(cx, &other);
    click(cx, &other, 0);
    ctrl_click(cx, &other, 1);
    press(cx, &other, "delete");
    cx.executor().timer(Duration::from_millis(100)).await;
    cx.run_until_parked();
    assert!(sent(&other.server, "DELETE", &items_path(FOREIGN)).is_empty());
    assert!(visible(cx, other.window, "playlist-row-4"), "5 linhas");
    assert_eq!(picked(cx, &other_table), [0, 1]);
}

/// O menu de várias linhas: título com a contagem e as ações da seleção.
#[gpui_kit::test]
async fn picked_menu_shows_count(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    click(cx, &app, 0);
    shift_click(cx, &app, 2);
    right_click(cx, &app, 1);
    wait(cx, "o menu da seleção", |cx| {
        head_label(cx, &app).is_some()
    })
    .await;
    assert_eq!(head_label(cx, &app).as_deref(), Some("3 tracks"));
    for item in [
        "Play next",
        "Add to playlist",
        "Remove from playlist",
        "Add to My Collection",
    ] {
        assert!(menu_index(cx, &app, item).is_some(), "falta {item}");
    }
    assert!(
        menu_index(cx, &app, "Go to album").is_none(),
        "itens de faixa única ficam de fora"
    );
    assert_eq!(picked_label(1), "1 track");
    assert_eq!(picked_label(3), "3 tracks");
}

/// Numa playlist alheia o menu da seleção não oferece tirar da playlist.
#[gpui_kit::test]
async fn picked_menu_hides_remove_on_foreign_playlist(cx: &mut TestAppContext) {
    let app = on_playlist(cx, FOREIGN).await;
    click(cx, &app, 0);
    ctrl_click(cx, &app, 1);
    right_click(cx, &app, 1);
    wait(cx, "o menu da seleção", |cx| {
        head_label(cx, &app).is_some()
    })
    .await;
    assert_eq!(head_label(cx, &app).as_deref(), Some("2 tracks"));
    assert!(menu_index(cx, &app, "Play next").is_some());
    assert!(menu_index(cx, &app, "Remove from playlist").is_none());
}

/// A seleção indexa as linhas EXIBIDAS: com filtro e com ordem, o
/// intervalo segue a ordem da vista, não a da lista.
#[gpui_kit::test]
async fn selection_follows_displayed_order_under_filter(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    // "l": Alpha, Charlie, Delta (posições 0, 2 e 3 da lista).
    table.update(cx, |table, cx| table.set_filter("l", cx));
    until_gone(cx, app.window, "playlist-row-3").await;
    click(cx, &app, 0);
    shift_click(cx, &app, 2);
    assert_eq!(picked(cx, &table), [0, 1, 2], "as três linhas da vista");
    assert_eq!(
        table.read_with(cx, |table, _| table.picked_sources()),
        [0, 2, 3],
        "mapeadas para a lista, sem a Bravo do meio"
    );
    // Ordem por título descendente: Delta, Charlie, Alpha.
    table.update(cx, |table, cx| {
        table.sort_by(SortColumn::Title, cx);
        table.sort_by(SortColumn::Title, cx);
    });
    assert_eq!(
        table.read_with(cx, |table, _| table.sort()),
        Some((SortColumn::Title, SortDir::Desc))
    );
    click(cx, &app, 0);
    shift_click(cx, &app, 1);
    assert_eq!(picked(cx, &table), [0, 1]);
    assert_eq!(
        table.read_with(cx, |table, _| table.picked_sources()),
        [2, 3],
        "Delta e Charlie"
    );
    // Esc limpa a seleção (e nada mais acontece).
    press(cx, &app, "escape");
    assert!(picked(cx, &table).is_empty());
}

/// Ctrl+A escolhe tudo o que se vê; Shift+↓/↑ estende e encolhe.
#[gpui_kit::test]
async fn keyboard_selects_all_and_extends(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    click(cx, &app, 1);
    press(cx, &app, "ctrl-a");
    assert_eq!(picked(cx, &table), [0, 1, 2, 3, 4]);
    click(cx, &app, 1);
    press(cx, &app, "shift-down");
    press(cx, &app, "shift-down");
    assert_eq!(picked(cx, &table), [1, 2, 3]);
    press(cx, &app, "shift-up");
    assert_eq!(picked(cx, &table), [1, 2]);
    press(cx, &app, "down");
    assert_eq!(picked(cx, &table), [3], "↓ move a ponta e fica só nela");
}

/// Cada ocorrência escolhida acha a posição dela; se as contagens não
/// batem (a lista mudou lá fora), o casamento não vale.
#[test]
fn pair_positions_maps_each_occurrence() {
    use model::TrackId;
    // A página: 11, 12, 11, 13, 11 — escolhidas: 11 (3 vezes) e 13.
    let local = [11, 12, 11, 13, 11].map(TrackId);
    let wanted = [TrackId(11), TrackId(13)];
    let paired = crate::playlists::pair_positions(&local, &wanted, &[0, 2, 3, 4]).unwrap();
    assert_eq!(paired[&(TrackId(11), 0)], 0);
    assert_eq!(paired[&(TrackId(11), 1)], 2);
    assert_eq!(paired[&(TrackId(13), 0)], 3);
    assert_eq!(paired[&(TrackId(11), 2)], 4);
    // O servidor tem uma ocorrência a menos: não adivinha.
    assert!(crate::playlists::pair_positions(&local, &wanted, &[0, 2, 3]).is_none());
}

/// A regra pura: Shift, Ctrl e a contagem.
#[test]
fn selection_rules_are_pure() {
    let order = [4, 3, 2, 1, 0];
    let mut selection = Selection::default();
    selection.only(3);
    selection.range(&order, 1);
    assert_eq!(selection.sources(), [1, 2, 3]);
    selection.toggle(2);
    assert_eq!(selection.sources(), [1, 3]);
    selection.all(&order);
    assert_eq!(selection.len(), 5);
    selection.clear();
    assert!(selection.is_empty());
}

/// A tabela é a mesma entre playlists: trocar de rota zera a seleção (os
/// índices da outra lista seriam outras faixas).
#[gpui_kit::test]
async fn selection_clears_when_route_changes(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    click(cx, &app, 1);
    ctrl_click(cx, &app, 3);
    assert_eq!(picked(cx, &table), [1, 3]);
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Playlist(model::PlaylistId(FOREIGN.into())), cx)
    });
    cx.run_until_parked();
    assert!(
        picked(cx, &table).is_empty(),
        "a seleção ficou da outra lista"
    );
}

/// Sair da conta leva a seleção e o filtro junto: a conta seguinte, na mesma
/// rota, não herda as posições escolhidas por esta.
#[gpui_kit::test]
async fn signout_clears_selection(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    let table = table(cx, &app);
    table.update(cx, |table, cx| table.set_filter("l", cx));
    click(cx, &app, 0);
    ctrl_click(cx, &app, 2);
    assert_eq!(
        table.read_with(cx, |table, _| table.picked_sources()),
        [0, 3]
    );
    app.session.update(cx, |session, cx| session.sign_out(cx));
    cx.run_until_parked();
    assert!(
        table
            .read_with(cx, |table, _| table.picked_sources())
            .is_empty(),
        "a seleção sobreviveu à saída"
    );
    assert!(
        !table.read_with(cx, |table, _| table.view_active()),
        "o filtro sobreviveu à saída"
    );
}

/// A tabela da playlist tem a coluna "Album", que ordena por ela.
#[gpui_kit::test]
async fn playlist_table_has_a_sortable_album_column(cx: &mut TestAppContext) {
    let app = on_playlist(cx, OWN).await;
    assert!(visible(cx, app.window, "playlist-row-0-album"));
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("playlist-sort-album", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let table = table(cx, &app);
    let titles: Vec<String> = table.read_with(cx, |table, cx| {
        table
            .displayed_tracks(cx)
            .into_iter()
            .map(|track| track.title)
            .collect()
    });
    assert_eq!(
        titles,
        [4, 1, 0, 3, 2].map(|index: usize| TITLES[index].to_string())
    );
}

/// A playlist com 250 faixas das quais a última janela demora.
async fn on_partial_playlist(cx: &mut TestAppContext, late: Duration) -> App {
    cx.executor().allow_parking();
    let server = local_server();
    let page = |offset: usize, count: usize| {
        let items: Vec<String> = (offset..offset + count)
            .map(|id| {
                format!(
                    r#"{{"type":"track","item":{{"id":{},"title":"Faixa {id}","duration":200,"artists":[{{"id":8847,"name":"Zed"}}]}}}}"#,
                    1000 + id
                )
            })
            .collect();
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":250,"items":[{}]}}"#,
                items.join(",")
            ),
        )
        .with_header("ETag", "v-1")
    };
    let items = items_path(OWN);
    // Sem a lista de 5 faixas da conta, que entraria na frente destas.
    server.on("GET", &items, page(0, 100));
    server.on("GET", &items, page(100, 100));
    server.on("GET", &items, page(200, 50).with_delay(late));
    // A varredura das posições, antes do DELETE.
    server.on("GET", &items, page(0, 100));
    server.on("GET", &items, page(100, 100));
    server.on("GET", &items, page(200, 50));
    account_without_own_items(&server);
    // A resposta não chega: a releitura depois dela não é o assunto, e o
    // servidor de teste não responde por janela.
    server.on(
        "DELETE",
        &format!("{items}/2,0"),
        ScriptedResponse::json(200, "{}").with_delay(Duration::from_secs(60)),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session.clone(), player);
    cx.update(|cx| cx.set_reduce_motion(true));
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Playlist(model::PlaylistId(OWN.into())), cx)
    });
    let app = App {
        server,
        window,
        shell,
        session,
    };
    until_visible(cx, app.window, "playlist-row-4").await;
    app
}

/// Delete de várias linhas espera a playlist inteira: com janela faltando
/// nada sai, o aviso (e a dica do item do menu) explica; carregada, sai.
#[gpui_kit::test]
async fn multi_delete_waits_for_the_full_playlist(cx: &mut TestAppContext) {
    let app = on_partial_playlist(cx, Duration::from_millis(700)).await;
    let table = table(cx, &app);
    click(cx, &app, 0);
    ctrl_click(cx, &app, 2);
    right_click(cx, &app, 2);
    wait(cx, "o item desligado", |cx| {
        visible(cx, app.window, "picked-remove-loading")
    })
    .await;
    press(cx, &app, "escape");
    wait(cx, "o menu fechar", |cx| {
        !visible(cx, app.window, "popup-menu")
    })
    .await;
    press(cx, &app, "delete");
    wait(cx, "o aviso", |cx| {
        toasts(cx, &app)
            .iter()
            .any(|toast| toast.starts_with("Still loading the playlist"))
    })
    .await;
    assert!(sent(&app.server, "DELETE", &items_path(OWN)).is_empty());
    assert_eq!(picked(cx, &table), [0, 2], "a seleção fica para depois");
    // A última janela chega: o mesmo Delete agora sai, direto.
    cx.executor().timer(Duration::from_millis(100)).await;
    for step in 0..200 {
        cx.run_until_parked();
        if !sent(&app.server, "DELETE", &items_path(OWN)).is_empty() {
            break;
        }
        if step % 10 == 0 {
            press(cx, &app, "delete");
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    let delete = sent(&app.server, "DELETE", &items_path(OWN));
    assert!(delete[0].path.contains("/items/2,0"), "{}", delete[0].path);
}
