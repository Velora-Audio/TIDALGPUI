//! "Add to playlist" e os diálogos de playlist numa janela real, pelos
//! mesmos cliques e teclas do usuário, contra o servidor HTTP local do
//! `tidal`: o que sai na rede e o que a tela mostra antes e depois.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_tidal::test_server::{RecordedRequest, ScriptedResponse, TestServer};

use crate::player::Player;
use crate::router::{RadioSeed, Route};
use crate::session::tests::{USER_JSON, local_server};
use crate::shell::Shell;
use crate::shell::tests::{gated_player, open_shell, signed_in_session, test_player};
use tidalgpui_model as model;

/// A playlist da conta que já existe.
const FRIDAY: &str = "aaaaaaaa-1111-4222-8333-444444444444";
/// Uma playlist fora da conta (alheia): edita nada.
const OTHER: &str = "cccccccc-1111-4222-8333-444444444444";
/// A que o servidor devolve quando se cria uma.
const FRESH: &str = "bbbbbbbb-1111-4222-8333-444444444444";

const ROW_FRIDAY: &str = "playlist-row-aaaaaaaa-1111-4222-8333-444444444444";
const ROW_FRESH: &str = "playlist-row-bbbbbbbb-1111-4222-8333-444444444444";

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

/// O que o servidor responde à criação de uma playlist.
fn creation(server: &TestServer) {
    server.on(
        "POST",
        "/openapi/playlists",
        ScriptedResponse::json(201, &format!(r#"{{"data":{{"id":"{FRESH}"}}}}"#)),
    );
    server.on("GET", &items_path(FRESH), items_reply(&[], "fresh-1"));
    server.on(
        "POST",
        &items_path(FRESH),
        ScriptedResponse::json(200, "{}"),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{FRESH}"),
        ScriptedResponse::json(200, &playlist_json(FRESH, "Road trip", 1)),
    );
}

struct App {
    server: TestServer,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    player: Entity<Player>,
}

async fn start(cx: &mut TestAppContext, server: TestServer) -> App {
    cx.executor().allow_parking();
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    cx.update(|cx| cx.set_reduce_motion(true));
    let app = App {
        server,
        window,
        shell,
        player,
    };
    until_visible(cx, app.window, ROW_FRIDAY).await;
    app
}

fn go(cx: &mut TestAppContext, app: &App, route: Route) {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(route, cx));
}

fn route(cx: &mut TestAppContext, app: &App) -> Route {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.read_with(cx, |router, _| router.current().clone())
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

async fn until_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, text: &str) {
    wait(cx, &format!("{id} = {text}"), |cx| {
        label(cx, window, id).as_deref() == Some(text)
    })
    .await;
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

/// Estaciona o mouse fora de qualquer menu (o submenu abre no hover:
/// sem isso o `menu_index` vê dois popups).
fn park(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("queue", cx);
        // Hover para fora NÃO limpa a seleção do item-pai do submenu
        // (o gpui-component mantém `selected_index` no hover-out de
        // submenu), então o submenu pode seguir aberto com o mouse já
        // longe — e aí há dois `popup-menu` registrados, o que quebra
        // qualquer sonda por esse id. Uma seta para baixo tira a
        // seleção do pai (o foco segue no menu-pai: quem abre submenu
        // aqui é o hover, não o teclado) e o submenu fecha.
        if window.find_all("popup-menu").len() > 1 {
            window.press("down", cx);
            window.render_frame(cx);
            window.hover("queue", cx);
        }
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
    // O menu abre sob o cursor parado: conforme a altura do cabeçalho, o
    // item sob ele já abre o submenu sozinho e o `within("popup-menu")`
    // exige um só. Estaciona o mouse fora antes de abrir de propósito.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("artist-top-row-0-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    open_submenu(cx, app.window, "Add to playlist").await;
    pick(cx, app.window, "submenu", item).await;
}

/// Clique direito na playlist da sidebar → o item `item`.
async fn from_sidebar(cx: &mut TestAppContext, app: &App, item: &str) {
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(ROW_FRIDAY, cx);
    })
    .unwrap();
    cx.run_until_parked();
    pick(cx, app.window, "popup-menu", item).await;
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
    // Como em `add_from_row`: estaciona o mouse fora do menu recém-aberto.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("artist-top-row-0-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
    open_submenu(cx, app.window, "Add to playlist").await;
    for item in ["Create new playlist", "Show all playlists", "My Friday"] {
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

/// Sem título não há Save nem Enter; com título o diálogo cria e adiciona
/// as faixas pedidas.
#[gpui_kit::test]
async fn create_playlist_dialog_validates_title(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    creation(&server);
    let app = on_artist(cx, server).await;

    add_from_row(cx, &app, "Create new playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("Create playlist")
    );
    assert_eq!(
        label(cx, app.window, "dialog-count").as_deref(),
        Some("0/500 characters")
    );
    assert_eq!(
        label(cx, app.window, "dialog-tracks-note").as_deref(),
        Some("1 track will be added.")
    );

    click(cx, app.window, "dialog-submit");
    press(cx, app.window, "enter");
    click(cx, app.window, "dialog-title-input");
    typed(cx, app.window, "   ");
    press(cx, app.window, "enter");
    click(cx, app.window, "dialog-submit");
    settle(cx).await;
    assert!(sent(&app.server, "POST", "/openapi/playlists").is_empty());
    assert!(visible(cx, app.window, "dialog-card"));

    // A descrição para nos 500 caracteres, e o Enter nela não envia.
    click(cx, app.window, "dialog-description");
    typed(cx, app.window, &"a".repeat(620));
    until_label(cx, app.window, "dialog-count", "500/500 characters").await;
    press(cx, app.window, "enter");
    settle(cx).await;
    assert!(sent(&app.server, "POST", "/openapi/playlists").is_empty());

    // Espaço e letras vão para o campo, não para o player.
    click(cx, app.window, "dialog-title-input");
    press(cx, app.window, "ctrl-a");
    typed(cx, app.window, "Road trip");
    press(cx, app.window, "enter");
    let post = until_sent(cx, &app, "POST", "/openapi/playlists").await;
    let body = post.body_text();
    assert!(body.contains(r#""name":"Road trip""#), "{body}");
    assert!(body.contains(r#""accessType":"UNLISTED""#), "{body}");
    let add = until_sent(cx, &app, "POST", &items_path(FRESH)).await;
    assert!(add.body_text().contains("trackIds=43"));
    until_gone(cx, app.window, "dialog-card").await;
    assert_eq!(sent(&app.server, "POST", "/openapi/playlists").len(), 1);
}

/// A playlist criada aparece na sidebar sem reler a lista, a página dela
/// abre e o aviso confirma.
#[gpui_kit::test]
async fn sidebar_list_updates_after_create(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    creation(&server);
    let app = on_artist(cx, server).await;
    assert!(!visible(cx, app.window, ROW_FRESH));

    add_from_row(cx, &app, "Create new playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-title-input");
    typed(cx, app.window, "Road trip");
    click(cx, app.window, "dialog-public");
    click(cx, app.window, "dialog-submit");

    until_visible(cx, app.window, ROW_FRESH).await;
    assert!(visible(cx, app.window, ROW_FRIDAY), "as antigas ficam");
    let post = until_sent(cx, &app, "POST", "/openapi/playlists").await;
    assert!(post.body_text().contains(r#""accessType":"PUBLIC""#));
    until_toast(cx, &app, "Playlist created").await;
    assert_eq!(
        route(cx, &app),
        Route::Playlist(model::PlaylistId(FRESH.into()))
    );
    assert_eq!(
        sent(&app.server, "GET", "/v1/users/12345678/playlists").len(),
        1,
        "sem reler a lista"
    );
}

/// Apagar só depois da confirmação: Esc, clique fora e Cancel desistem.
#[gpui_kit::test]
async fn delete_playlist_requires_confirm(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11], "v-3"));
    let path = format!("/v1/playlists/{FRIDAY}");
    server.on("DELETE", &path, ScriptedResponse::json(200, "{}"));
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_visible(cx, app.window, "playlist-hero").await;

    from_sidebar(cx, &app, "Delete playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("Delete playlist")
    );
    assert_eq!(
        label(cx, app.window, "dialog-body").as_deref(),
        Some("Are you sure you want to delete this playlist? This action can't be undone.")
    );
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "dialog-card").await;

    from_sidebar(cx, &app, "Delete playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click_at(
            "dialog-backdrop",
            gpui_kit::point(gpui_kit::px(8.0), gpui_kit::px(8.0)),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    until_gone(cx, app.window, "dialog-card").await;

    from_sidebar(cx, &app, "Delete playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    // Com o diálogo aberto os atalhos de letra ficam quietos.
    press(cx, app.window, "q");
    assert!(!visible(cx, app.window, "queue-panel"));
    click(cx, app.window, "dialog-cancel");
    until_gone(cx, app.window, "dialog-card").await;
    settle(cx).await;
    assert!(sent(&app.server, "DELETE", &path).is_empty());
    assert!(visible(cx, app.window, ROW_FRIDAY));

    from_sidebar(cx, &app, "Delete playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-submit");
    until_gone(cx, app.window, ROW_FRIDAY).await;
    let delete = until_sent(cx, &app, "DELETE", &path).await;
    assert_eq!(delete.header("If-None-Match"), Some("v-3"));
    until_toast(cx, &app, "Playlist deleted").await;
    assert_eq!(route(cx, &app), Route::Collection, "a página apagada sai");
}

/// A recusa devolve a playlist à sidebar e avisa.
#[gpui_kit::test]
async fn refused_delete_restores_the_playlist(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11], "v-3"));
    server.on(
        "DELETE",
        &format!("/v1/playlists/{FRIDAY}"),
        ScriptedResponse::json(403, "{}").with_delay(Duration::from_millis(150)),
    );
    let app = start(cx, server).await;

    from_sidebar(cx, &app, "Delete playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-submit");
    assert!(
        !visible(cx, app.window, ROW_FRIDAY),
        "sai da sidebar na hora"
    );
    until_toast(cx, &app, "Couldn't delete the playlist").await;
    until_visible(cx, app.window, ROW_FRIDAY).await;
}

/// A edição aparece na página e na sidebar na hora, antes da resposta; só o
/// que mudou vai ao TIDAL.
#[gpui_kit::test]
async fn playlist_page_refreshes_after_edit(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 12], "v-7"));
    let path = format!("/openapi/playlists/{FRIDAY}");
    server.on(
        "PATCH",
        &path,
        ScriptedResponse::json(200, "{}").with_delay(Duration::from_millis(300)),
    );
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_label(cx, app.window, "playlist-hero-title", "My Friday").await;

    click(cx, app.window, "playlist-more");
    pick(cx, app.window, "popup-menu", "Edit playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("Edit playlist")
    );
    click(cx, app.window, "dialog-title-input");
    press(cx, app.window, "ctrl-a");
    typed(cx, app.window, "Saturday");
    click(cx, app.window, "dialog-submit");

    until_label(cx, app.window, "playlist-hero-title", "Saturday").await;
    assert_eq!(
        label(cx, app.window, &format!("{ROW_FRIDAY}-title")).as_deref(),
        Some("Saturday")
    );
    let patch = until_sent(cx, &app, "PATCH", &path).await;
    let body = patch.body_text();
    assert!(body.contains(r#""name":"Saturday""#), "{body}");
    assert!(!body.contains("accessType"), "{body}");
    assert!(!body.contains("description"), "{body}");
    until_gone(cx, app.window, "dialog-card").await;
    until_toast(cx, &app, "Playlist updated").await;
}

/// Um PNG válido para mandar como capa (o preparo re-encodea para JPEG).
fn cover_png() -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 128, 255, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    png.into_inner()
}

/// O diálogo de edição (só a playlist própria tem) mostra o campo de
/// imagem; a alheia nem oferece Editar no `…`.
#[gpui_kit::test]
async fn edit_playlist_shows_image_field(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 12], "v-7"));
    server.on(
        "GET",
        &format!("/v1/playlists/{OTHER}"),
        ScriptedResponse::json(200, &playlist_json(OTHER, "Other", 1)),
    );
    server.on("GET", &items_path(OTHER), items_reply(&[11], "o-1"));
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_label(cx, app.window, "playlist-hero-title", "My Friday").await;
    click(cx, app.window, "playlist-more");
    pick(cx, app.window, "popup-menu", "Edit playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert!(
        visible(cx, app.window, "dialog-cover"),
        "a edição mostra o campo de imagem"
    );
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "dialog-card").await;
    // A alheia não tem Editar no `…`.
    go(cx, &app, Route::Playlist(model::PlaylistId(OTHER.into())));
    until_label(cx, app.window, "playlist-hero-title", "Other").await;
    click(cx, app.window, "playlist-more");
    wait(cx, "o menu", |cx| visible(cx, app.window, "popup-menu")).await;
    assert!(
        menu_index(cx, app.window, "popup-menu", "Edit playlist").is_none(),
        "a alheia não oferece Editar"
    );
}

/// Editar com capa nova anuncia o artwork, manda os bytes ao link assinado
/// e amarra o artwork na playlist.
#[gpui_kit::test]
async fn edit_playlist_uploads_image(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    server.on("GET", &items_path(FRIDAY), items_reply(&[11, 12], "v-7"));
    let upload_path = "/upload/x9";
    server.on(
        "POST",
        "/openapi/artworks",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"data":{{"id":"art-9","attributes":{{"sourceFile":{{"uploadLink":{{"href":"{}{upload_path}","meta":{{"method":"PUT","headers":{{}}}}}}}}}}}}}}"#,
                server.base_url(),
            ),
        ),
    );
    server.on("PUT", upload_path, ScriptedResponse::json(200, "{}"));
    let cover_art = format!("/openapi/playlists/{FRIDAY}/relationships/coverArt");
    server.on("PATCH", &cover_art, ScriptedResponse::json(200, "{}"));
    server.on(
        "PATCH",
        &format!("/openapi/playlists/{FRIDAY}"),
        ScriptedResponse::json(200, "{}"),
    );
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FRIDAY.into())));
    until_label(cx, app.window, "playlist-hero-title", "My Friday").await;
    click(cx, app.window, "playlist-more");
    pick(cx, app.window, "popup-menu", "Edit playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
    // O clique na capa abre o diálogo de arquivo do sistema: o teste põe
    // os bytes direto no formulário e submete.
    cx.update(|cx| {
        let dialogs = cx
            .try_global::<super::Shared>()
            .expect("diálogos instalados")
            .0
            .clone();
        dialogs.update(cx, |dialogs, _cx| {
            let Some(super::Open::Form(form)) = &mut dialogs.open else {
                panic!("o diálogo de edição abriu");
            };
            form.cover = Some((std::path::PathBuf::from("capa.png"), cover_png()));
        });
    });
    click(cx, app.window, "dialog-title-input");
    press(cx, app.window, "ctrl-a");
    typed(cx, app.window, "Saturday");
    click(cx, app.window, "dialog-submit");
    let post = until_sent(cx, &app, "POST", "/openapi/artworks").await;
    assert!(
        post.body_text().contains("md5Hash"),
        "o anúncio leva o md5: {}",
        post.body_text()
    );
    let put = until_sent(cx, &app, "PUT", upload_path).await;
    assert_eq!(
        put.header("content-type"),
        Some("image/jpeg"),
        "os bytes sobem como JPEG"
    );
    assert!(!put.body.is_empty(), "os bytes da capa subiram");
    let patch = until_sent(cx, &app, "PATCH", &cover_art).await;
    assert!(
        patch.body_text().contains("art-9"),
        "a amarração leva o artwork: {}",
        patch.body_text()
    );
    until_gone(cx, app.window, "dialog-card").await;
    until_toast(cx, &app, "Playlist updated").await;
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

    // As recomendações nascem embaixo da barra do player (que retém os
    // cliques): rola até elas, como o usuário, e estaciona o mouse fora
    // do menu recém-aberto (como em `add_from_row`).
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.scroll(
            "playlist-row-0",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(-200.0))),
            cx,
        );
        window.hover("playlist-row-0-menu-button", cx);
    })
    .unwrap();
    cx.run_until_parked();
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

/// "Save as a playlist" da fila abre o diálogo e manda as faixas na ordem
/// em que o painel as mostra.
#[gpui_kit::test]
async fn save_queue_as_playlist_keeps_order(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    creation(&server);
    let app = start(cx, server).await;
    app.player.update(cx, |player, cx| {
        for id in [7, 9, 8] {
            player.queue_engine_track(
                tidalgpui_engine::Track {
                    id,
                    title: format!("Fila {id}"),
                    artist: "Artista".into(),
                    duration_secs: 180,
                    isrc: None,
                    artist_ids: Vec::new(),
                },
                true,
                cx,
            );
        }
    });
    click(cx, app.window, "queue");
    until_visible(cx, app.window, "queue-playing-next-2").await;

    click(cx, app.window, "queue-save");
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-tracks-note").as_deref(),
        Some("3 tracks will be added.")
    );
    settle(cx).await;
    assert!(sent(&app.server, "POST", "/openapi/playlists").is_empty());

    // O nome vem preenchido: Save basta.
    click(cx, app.window, "dialog-submit");
    let add = until_sent(cx, &app, "POST", &items_path(FRESH)).await;
    let form = add.body_text();
    assert!(form.contains("trackIds=7%2C9%2C8"), "{form}");
    let post = until_sent(cx, &app, "POST", "/openapi/playlists").await;
    assert!(post.body_text().contains(r#""name":"Queue "#));
}

/// "Save as playlist" da rádio leva o nome da estação e a ordem dela.
#[gpui_kit::test]
async fn save_radio_as_playlist_keeps_order(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    creation(&server);
    server.on(
        "GET",
        "/v1/artists/8847/radio",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":3,"items":[{"id":63,"title":"C","duration":1},{"id":61,"title":"A","duration":1},{"id":62,"title":"B","duration":1}]}"#,
        ),
    );
    let app = start(cx, server).await;
    go(
        cx,
        &app,
        Route::Radio(RadioSeed::Artist(model::ArtistId(8847))),
    );
    until_visible(cx, app.window, "radio-row-2").await;

    click(cx, app.window, "radio-save");
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-submit");
    let add = until_sent(cx, &app, "POST", &items_path(FRESH)).await;
    assert!(add.body_text().contains("trackIds=63%2C61%2C62"));
    let post = until_sent(cx, &app, "POST", "/openapi/playlists").await;
    assert!(post.body_text().contains(r#""name":"Artista Radio""#));
}

/// *Make public* aparece quando se sabe que a playlist não é, vale na hora
/// e a recusa volta atrás.
#[gpui_kit::test]
async fn make_public_is_optimistic_and_rolls_back(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    let path = format!("/openapi/playlists/{FRIDAY}");
    server.on("PATCH", &path, ScriptedResponse::json(403, "{}"));
    let app = start(cx, server).await;

    from_sidebar(cx, &app, "Make public").await;
    let patch = until_sent(cx, &app, "PATCH", &path).await;
    assert!(patch.body_text().contains(r#""accessType":"PUBLIC""#));
    until_toast(cx, &app, "Couldn't update the playlist").await;
    assert!(toasts(cx, &app).contains(&"Playlist is now public".to_string()));
    // De volta a privada: o menu oferece torná-la pública outra vez.
    from_sidebar(cx, &app, "Make public").await;
}

/// "Create folder" no *Move to folder* cria a pasta e leva a playlist.
#[gpui_kit::test]
async fn new_folder_receives_the_playlist(cx: &mut TestAppContext) {
    const FOLDERS: &str = "/v2/my-collection/playlists/folders";
    let server = local_server();
    account(&server);
    let empty = r#"{"items":[]}"#;
    // A leitura do menu e a de antes da criação; depois, a pasta nova.
    server.on("GET", FOLDERS, ScriptedResponse::json(200, empty));
    server.on("GET", FOLDERS, ScriptedResponse::json(200, empty));
    server.on(
        "GET",
        FOLDERS,
        ScriptedResponse::json(
            200,
            r#"{"items":[{"itemType":"FOLDER","data":{"id":"f-1","name":"Gym"}}]}"#,
        ),
    );
    server.on("GET", FOLDERS, ScriptedResponse::json(200, empty));
    let create = format!("{FOLDERS}/create-folder");
    let moved = format!("{FOLDERS}/move");
    server.on("PUT", &create, ScriptedResponse::json(200, "{}"));
    server.on("PUT", &moved, ScriptedResponse::json(200, "{}"));
    let app = start(cx, server).await;

    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(ROW_FRIDAY, cx);
    })
    .unwrap();
    cx.run_until_parked();
    open_submenu(cx, app.window, "Move to folder").await;
    pick(cx, app.window, "submenu", "Create folder").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("New folder")
    );
    press(cx, app.window, "enter");
    settle(cx).await;
    assert!(sent(&app.server, "PUT", &create).is_empty());
    typed(cx, app.window, "Gym");
    press(cx, app.window, "enter");

    let put = until_sent(cx, &app, "PUT", &create).await;
    assert!(put.path.contains("name=Gym"), "{}", put.path);
    let put = until_sent(cx, &app, "PUT", &moved).await;
    assert!(put.path.contains("folderId=f-1"), "{}", put.path);
    assert!(put.path.contains(FRIDAY), "{}", put.path);
    until_toast(cx, &app, "Folder created").await;
}

/// Sair da conta fecha o diálogo aberto.
#[gpui_kit::test]
async fn signing_out_closes_the_dialog(cx: &mut TestAppContext) {
    let server = local_server();
    account(&server);
    let app = on_artist(cx, server).await;
    add_from_row(cx, &app, "Create new playlist").await;
    until_visible(cx, app.window, "dialog-card").await;

    let session = app.shell.read_with(cx, |shell, _| shell.session.clone());
    session.update(cx, |session, cx| session.sign_out(cx));
    until_gone(cx, app.window, "dialog-card").await;
}

/// "Save as a playlist" leva a fila INTEIRA, além das 100 linhas de *Next up*
/// que o painel mostra.
#[gpui_kit::test]
async fn save_queue_saves_whole_queue(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    account(&server);
    creation(&server);
    // A faixa que toca resolve; o stream fica preso no portão.
    server.on(
        "GET",
        "/v1/tracks/1000/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            r#"{"trackId":1000,"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{\"mimeType\":\"audio/mp4\",\"codecs\":\"mp4a.40.2\",\"encryptionType\":\"NONE\",\"urls\":[\"https://cdn-teste/1000.mp4\"]}"}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (player, _gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    cx.update(|cx| cx.set_reduce_motion(true));
    let app = App {
        server,
        window,
        shell,
        player,
    };
    until_visible(cx, app.window, ROW_FRIDAY).await;
    let station: Vec<model::Track> = (1000..1150)
        .map(|id| model::Track {
            id: model::TrackId(id),
            title: format!("Radio {id}"),
            version: None,
            duration_secs: 180,
            track_number: 1,
            volume_number: 1,
            explicit: false,
            ai: false,
            artists: Vec::new(),
            album: None,
            quality: None,
            streamable: true,
            isrc: None,
            date_added: None,
            added_by: None,
        })
        .collect();
    app.player.update(cx, |player, cx| {
        player.play_station("tidal:station:track:1000".into(), &station, cx)
    });
    wait(cx, "o retrato da fila", |cx| {
        app.player
            .read_with(cx, |player, _| !player.queue_view().next_up.is_empty())
    })
    .await;

    click(cx, app.window, "queue");
    until_visible(cx, app.window, "queue-save").await;
    click(cx, app.window, "queue-save");
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-tracks-note").as_deref(),
        Some("150 tracks will be added.")
    );
    click(cx, app.window, "dialog-submit");
    let add = until_sent(cx, &app, "POST", &items_path(FRESH)).await;
    let wanted: Vec<String> = (1000..1150).map(|id| id.to_string()).collect();
    let form = add.body_text();
    assert!(
        form.contains(&format!("trackIds={}&", wanted.join("%2C"))),
        "{form}"
    );
}

fn playbackinfo(server: &TestServer, id: u64) {
    let manifest = format!(
        r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["https://cdn-teste/{id}.mp4"]}}"#
    )
    .replace('"', "\\\"");
    server.on(
        "GET",
        &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{manifest}"}}"#
            ),
        ),
    );
}

/// Os ids de uma seção da fila.
fn section(
    cx: &mut TestAppContext,
    app: &App,
    pick: fn(&tidalgpui_engine::QueueView) -> &Vec<tidalgpui_engine::Track>,
) -> Vec<u64> {
    app.player.read_with(cx, |player, _| {
        pick(player.queue_view())
            .iter()
            .map(|track| track.id)
            .collect()
    })
}

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// (queue.md regra 11) As linhas do painel abrem o menu de faixa pelo `…` e
/// pelo clique direito; *Playing next* e *Next up* oferecem "Remove from
/// queue" (aquela ocorrência), a tocando e o History não.
#[gpui_kit::test]
async fn queue_panel_row_menu_removes_from_queue(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    account(&server);
    playbackinfo(&server, 1000);
    playbackinfo(&server, 7);
    let session = signed_in_session(cx, &server).await;
    let (player, _gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    cx.update(|cx| cx.set_reduce_motion(true));
    let app = App {
        server,
        window,
        shell,
        player,
    };
    until_visible(cx, app.window, ROW_FRIDAY).await;
    let station: Vec<model::Track> = [1000, 1001, 1002, 1001]
        .into_iter()
        .map(plain_track)
        .collect();
    app.player.update(cx, |player, cx| {
        player.play_station("tidal:station:track:1000".into(), &station, cx);
        for id in [7, 9, 7] {
            player.queue_track(&plain_track(id), cx);
        }
    });
    wait(cx, "a fila", |cx| {
        section(cx, &app, |view| &view.queued) == [7, 9, 7]
    })
    .await;
    click(cx, app.window, "queue");
    until_visible(cx, app.window, "queue-next-up-2").await;

    // *Playing next*: sai a ocorrência da linha; a outra cópia fica.
    click(cx, app.window, "queue-playing-next-2-menu-button");
    park(cx, app.window);
    pick(cx, app.window, "popup-menu", "Remove from queue").await;
    wait(cx, "a segunda cópia fora", |cx| {
        section(cx, &app, |view| &view.queued) == [7, 9]
    })
    .await;

    // *Next up*, pelo clique direito: sai só a segunda 1001.
    right_click(cx, app.window, "queue-next-up-2");
    park(cx, app.window);
    pick(cx, app.window, "popup-menu", "Remove from queue").await;
    wait(cx, "a linha de Next up fora", |cx| {
        section(cx, &app, |view| &view.next_up) == [1001, 1002]
    })
    .await;

    // Abrir o `…` de uma linha de *Next up* não pula para ela.
    click(cx, app.window, "queue-next-up-1-menu-button");
    park(cx, app.window);
    wait(cx, "o menu", |cx| {
        menu_index(cx, app.window, "popup-menu", "Add to queue").is_some()
    })
    .await;
    settle(cx).await;
    assert_eq!(section(cx, &app, |view| &view.next_up), [1001, 1002]);
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "popup-menu").await;

    // A tocando tem o menu, sem "Remove from queue".
    click(cx, app.window, "queue-current-menu-button");
    park(cx, app.window);
    wait(cx, "o menu da tocando", |cx| {
        menu_index(cx, app.window, "popup-menu", "Add to queue").is_some()
    })
    .await;
    assert_eq!(
        menu_index(cx, app.window, "popup-menu", "Remove from queue"),
        None
    );
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "popup-menu").await;

    // O History também.
    app.player.update(cx, |player, cx| player.next(cx));
    until_visible(cx, app.window, "queue-history-0").await;
    right_click(cx, app.window, "queue-history-0");
    park(cx, app.window);
    wait(cx, "o menu do History", |cx| {
        menu_index(cx, app.window, "popup-menu", "Add to queue").is_some()
    })
    .await;
    assert_eq!(
        menu_index(cx, app.window, "popup-menu", "Remove from queue"),
        None
    );
}

fn plain_track(id: u64) -> model::Track {
    model::Track {
        id: model::TrackId(id),
        title: format!("Track {id}"),
        version: None,
        duration_secs: 180,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: Vec::new(),
        album: None,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}
