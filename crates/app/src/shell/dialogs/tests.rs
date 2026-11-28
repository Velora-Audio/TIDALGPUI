//! "Add to playlist" e os diálogos dele numa janela real, pelos
//! mesmos cliques e teclas do usuário, contra o servidor HTTP local do
//! `tidal`: o que sai na rede e o que a tela mostra antes e depois.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_tidal::test_server::{RecordedRequest, ScriptedResponse, TestServer};

use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::shell::Shell;
use crate::shell::tests::{open_shell, signed_in_session, test_player};
use tidalgpui_model as model;

/// A playlist da conta que já existe.
const FRIDAY: &str = "aaaaaaaa-1111-4222-8333-444444444444";
const ROW_FRIDAY: &str = "playlist-row-aaaaaaaa-1111-4222-8333-444444444444";

fn items_path(uuid: &str) -> String {
    format!("/v1/playlists/{uuid}/items")
}

/// A página de itens embrulhados da playlist.
fn items_json(ids: &[u64]) -> String {
    let items: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r#"{{"type":"track","item":{{"id":{id},"title":"Track {id}","duration":200,"artists":[{{"id":8847,"name":"Artista"}}]}}}}"#
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{}]}}"#,
        ids.len(),
        items.join(",")
    )
}

fn items_reply(ids: &[u64], etag: &str) -> ScriptedResponse {
    ScriptedResponse::json(200, &items_json(ids)).with_header("ETag", etag)
}

fn playlist_json(uuid: &str, title: &str, count: u32) -> String {
    format!(
        r#"{{"uuid":"{uuid}","title":"{title}","numberOfTracks":{count},"duration":400,"publicPlaylist":false,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}"#
    )
}

/// A conta com a playlist "My Friday" e a página do artista (duas faixas,
/// 42 e 43).
fn account(server: &TestServer) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{}]}}"#,
                playlist_json(FRIDAY, "My Friday", 2)
            ),
        ),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{FRIDAY}"),
        ScriptedResponse::json(200, &playlist_json(FRIDAY, "My Friday", 2))
            .with_header("ETag", "meta"),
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
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":42,"title":"Rosewood","duration":200,"artists":[{"id":8847,"name":"Artista"}]},{"id":43,"title":"Limpa","duration":200,"artists":[{"id":8847,"name":"Artista"}]}]}"#,
        ),
    );
}

struct App {
    server: TestServer,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
}

async fn start(cx: &mut TestAppContext, server: TestServer) -> App {
    cx.executor().allow_parking();
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    cx.update(|cx| cx.set_reduce_motion(true));
    let app = App {
        server,
        window,
        shell,
    };
    until_visible(cx, app.window, ROW_FRIDAY).await;
    app
}

fn go(cx: &mut TestAppContext, app: &App, route: Route) {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(route, cx));
}

/// O app na página do artista, com a tabela pronta.
async fn on_artist(cx: &mut TestAppContext, server: TestServer) -> App {
    let app = start(cx, server).await;
    go(cx, &app, Route::Artist(model::ArtistId(8847)));
    until_visible(cx, app.window, "artist-top-row-1").await;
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

/// O rótulo acessível do elemento.
fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<String> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|element| element.label().map(str::to_string))
    })
    .unwrap()
}

/// Espera (com o runtime real da rede andando) a condição valer.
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

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn typed(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// A posição do item `text` no menu `scope` aberto ("popup-menu" ou
/// "submenu").
fn menu_index(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    scope: &'static str,
    text: &str,
) -> Option<usize> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(scope)?;
        let menu = window.within(scope);
        (0..24).find(|index| {
            menu.try_find(*index)
                .is_some_and(|item| item.label() == Some(text))
        })
    })
    .unwrap()
}

/// Clica o item `text` do menu aberto.
async fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, scope: &'static str, text: &str) {
    wait(cx, &format!("o item {text} em {scope}"), |cx| {
        menu_index(cx, window, scope, text).is_some()
    })
    .await;
    let index = menu_index(cx, window, scope, text).expect("o item");
    cx.update_window(window, |_, window, cx| {
        window.within(scope).click(index, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Abre o submenu `text` do menu aberto.
async fn open_submenu(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    wait(cx, &format!("o item {text}"), |cx| {
        menu_index(cx, window, "popup-menu", text).is_some()
    })
    .await;
    let index = menu_index(cx, window, "popup-menu", text).expect("o item");
    cx.update_window(window, |_, window, cx| {
        window.within("popup-menu").hover(index, cx);
    })
    .unwrap();
    wait(cx, "o submenu", |cx| visible(cx, window, "submenu")).await;
}

/// O `…` da segunda linha do artista (a faixa 43, "Limpa") → Add to
/// playlist → o item `item` do submenu.
async fn add_from_row(cx: &mut TestAppContext, app: &App, item: &str) {
    click(cx, app.window, "artist-top-row-1-menu-button");
    open_submenu(cx, app.window, "Add to playlist").await;
    pick(cx, app.window, "submenu", item).await;
}

fn sent(server: &TestServer, method: &str, path: &str) -> Vec<RecordedRequest> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == method && request.path.split('?').next() == Some(path))
        .collect()
}

async fn until_sent(
    cx: &mut TestAppContext,
    app: &App,
    method: &str,
    path: &str,
) -> RecordedRequest {
    wait(cx, &format!("{method} {path}"), |_| {
        !sent(&app.server, method, path).is_empty()
    })
    .await;
    sent(&app.server, method, path).remove(0)
}

fn toasts(cx: &mut TestAppContext, app: &App) -> Vec<String> {
    app.shell
        .read_with(cx, |shell, cx| shell.toasts.read(cx).messages())
}

async fn until_toast(cx: &mut TestAppContext, app: &App, text: &str) {
    wait(cx, &format!("o aviso {text}"), |cx| {
        toasts(cx, app).iter().any(|message| message == text)
    })
    .await;
}

/// Deixa o runtime da rede andar: o que não devia sair já teria saído.
async fn settle(cx: &mut TestAppContext) {
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor().timer(Duration::from_millis(10)).await;
    }
}

/// Escolher a playlist no submenu manda a faixa ao fim dela com o ETag lido
/// na hora, e avisa.
#[gpui_kit::test]
async fn add_to_playlist_calls_add_tracks_with_etag(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 12], "v-7"));
    server.on(
        "POST",
        &items_path(FRIDAY),
        ScriptedResponse::json(200, "{}"),
    );
    let app = on_artist(cx, server).await;

    click(cx, app.window, "artist-top-row-1-menu-button");
    open_submenu(cx, app.window, "Add to playlist").await;
    for item in ["Show all playlists", "My Friday"] {
        assert!(
            menu_index(cx, app.window, "submenu", item).is_some(),
            "o submenu tem {item}"
        );
    }
    pick(cx, app.window, "submenu", "My Friday").await;

    let post = until_sent(cx, &app, "POST", &items_path(FRIDAY)).await;
    assert_eq!(post.header("If-None-Match"), Some("v-7"));
    let form = post.body_text();
    assert!(form.contains("trackIds=43"), "{form}");
    assert!(form.contains("toIndex=2"), "{form}");
    until_toast(cx, &app, "Added to My Friday").await;
}

/// A faixa que já está lá pergunta antes: nada sai até "Add anyway".
#[gpui_kit::test]
async fn duplicate_prompt_before_adding(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 43], "v-7"));
    server.on(
        "POST",
        &items_path(FRIDAY),
        ScriptedResponse::json(200, "{}"),
    );
    let app = on_artist(cx, server).await;

    add_from_row(cx, &app, "My Friday").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("Track already in this playlist")
    );
    assert_eq!(
        label(cx, app.window, "dialog-body").as_deref(),
        Some("“Limpa” is already in “My Friday”. Add it again?")
    );
    assert_eq!(
        label(cx, app.window, "dialog-submit-state").as_deref(),
        Some("Add anyway")
    );
    settle(cx).await;
    assert!(sent(&app.server, "POST", &items_path(FRIDAY)).is_empty());

    click(cx, app.window, "dialog-cancel");
    until_gone(cx, app.window, "dialog-card").await;
    settle(cx).await;
    assert!(sent(&app.server, "POST", &items_path(FRIDAY)).is_empty());

    add_from_row(cx, &app, "My Friday").await;
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-submit");
    let post = until_sent(cx, &app, "POST", &items_path(FRIDAY)).await;
    assert!(post.body_text().contains("trackIds=43"));
    until_gone(cx, app.window, "dialog-card").await;
}

/// "Show all playlists" abre o seletor com o filtro focado; Enter adiciona
/// à playlist escolhida.
#[gpui_kit::test]
async fn show_all_playlists_filters_and_adds_with_enter(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[], "v-1"));
    server.on(
        "POST",
        &items_path(FRIDAY),
        ScriptedResponse::json(200, "{}"),
    );
    let app = on_artist(cx, server).await;
    let row = format!("playlist-picker-row-{FRIDAY}");

    add_from_row(cx, &app, "Show all playlists").await;
    until_visible(cx, app.window, &row).await;
    typed(cx, app.window, "zzz");
    until_gone(cx, app.window, &row).await;
    assert_eq!(
        label(cx, app.window, "playlist-picker-empty").as_deref(),
        Some("No matching playlists")
    );
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "dialog-card").await;

    add_from_row(cx, &app, "Show all playlists").await;
    until_visible(cx, app.window, &row).await;
    typed(cx, app.window, "fri");
    press(cx, app.window, "enter");
    until_sent(cx, &app, "POST", &items_path(FRIDAY)).await;
    until_gone(cx, app.window, "dialog-card").await;
}

/// A faixa adicionada à playlist aberta aparece na tabela na hora; a recusa
/// a tira e avisa.
#[gpui_kit::test]
async fn refused_add_rolls_back_and_toasts(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 12], "v-7"));
    server.on(
        "POST",
        &items_path(FRIDAY),
        ScriptedResponse::json(403, "{}").with_delay(Duration::from_millis(400)),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{FRIDAY}/recommendations/items"),
        ScriptedResponse::json(200, &items_json(&[21])),
    );
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_visible(cx, app.window, "playlist-recs-row-0").await;

    click(cx, app.window, "playlist-recs-row-0-menu-button");
    open_submenu(cx, app.window, "Add to playlist").await;
    pick(cx, app.window, "submenu", "My Friday").await;
    until_visible(cx, app.window, "playlist-row-2").await;
    until_toast(cx, &app, "Added to My Friday").await;

    until_toast(cx, &app, "Couldn't add to My Friday").await;
    until_gone(cx, app.window, "playlist-row-2").await;
}

/// "Remove from playlist" tira a ocorrência clicada, não as outras.
#[gpui_kit::test]
async fn remove_from_playlist_removes_the_clicked_row(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on(
        "GET",
        &items_path(FRIDAY),
        items_reply(&[11, 12, 11], "v-9"),
    );
    let removal = format!("{}/2", items_path(FRIDAY));
    server.on("DELETE", &removal, ScriptedResponse::json(200, "{}"));
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_visible(cx, app.window, "playlist-row-2").await;

    click(cx, app.window, "playlist-row-2-menu-button");
    pick(cx, app.window, "popup-menu", "Remove from playlist").await;
    let delete = until_sent(cx, &app, "DELETE", &removal).await;
    assert_eq!(delete.header("If-None-Match"), Some("v-9"));
    until_toast(cx, &app, "Removed from playlist").await;
}

/// Sair da conta fecha o diálogo aberto.
#[gpui_kit::test]
async fn signing_out_closes_the_dialog(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    let app = on_artist(cx, server).await;
    add_from_row(cx, &app, "Show all playlists").await;
    until_visible(cx, app.window, "dialog-card").await;

    let session = app.shell.read_with(cx, |shell, _| shell.session.clone());
    session.update(cx, |session, cx| session.sign_out(cx));
    until_gone(cx, app.window, "dialog-card").await;
}
