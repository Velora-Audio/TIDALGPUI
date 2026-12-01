//! A sidebar e a Coleção numa janela real, pelos mesmos cliques do usuário,
//! contra o servidor HTTP local do `tidal`: ordem, pins, pastas, play no
//! hover, o menu de cada linha e a ordem de cada página da Coleção.

use std::sync::Arc;
use std::time::Duration;

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use tidalgpui_library::{CollectionKind, CollectionRef};
use tidalgpui_model as model;
use tidalgpui_tidal::test_server::{RecordedRequest, ScriptedResponse, TestServer};

use crate::router::Route;
use crate::session::tests::{USER_JSON, endpoints, local_server};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings, ThemeChoice};
use crate::shell::Shell;
use crate::shell::tests::test_player;
use crate::theme::ActiveTidalTheme;

const ADA: u64 = 12_345_678;
const GRACE: u64 = 87_654_321;

/// As playlists da conta, na ordem em que o TIDAL as lista.
const CHARLIE: &str = "cccccccc-1111-4222-8333-444444444444";
const ALPHA: &str = "aaaaaaaa-1111-4222-8333-444444444444";
const BRAVO: &str = "bbbbbbbb-1111-4222-8333-444444444444";

const FOLDERS: &str = "/v2/my-collection/playlists/folders";

fn row(uuid: &str) -> String {
    format!("playlist-row-{uuid}")
}

const FOLDER_ROW: &str = "folder-row-f-1";

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

fn grant_json(user: u64) -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":{user},"country_code":"BR","scope":"r_usr"}}}}"#,
        now_secs() + 3600
    )
}

fn playlist_json(uuid: &str, title: &str) -> String {
    format!(
        r#"{{"uuid":"{uuid}","title":"{title}","numberOfTracks":3,"duration":600,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}"#
    )
}

fn page_json(items: &[String]) -> String {
    format!(
        r#"{{"limit":50,"offset":0,"totalNumberOfItems":{},"items":[{}]}}"#,
        items.len(),
        items.join(",")
    )
}

/// As duas contas, cada uma com as três playlists.
fn accounts(server: &TestServer) {
    server.on(
        "GET",
        &format!("/v1/users/{ADA}"),
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/v1/users/{GRACE}"),
        ScriptedResponse::json(
            200,
            r#"{"id":87654321,"firstName":"Grace","lastName":"Hopper","countryCode":"BR"}"#,
        ),
    );
    let playlists = page_json(&[
        playlist_json(CHARLIE, "Charlie"),
        playlist_json(ALPHA, "alpha"),
        playlist_json(BRAVO, "Bravo"),
    ]);
    for user in [ADA, GRACE] {
        server.on(
            "GET",
            &format!("/v1/users/{user}/playlists"),
            ScriptedResponse::json(200, &playlists),
        );
    }
}

/// A pasta "Road trip" na raiz, com "alpha" dentro.
fn one_folder(server: &TestServer) {
    server.on(
        "GET",
        FOLDERS,
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"items":[{{"itemType":"FOLDER","data":{{"id":"f-1","name":"Road trip"}}}},{{"itemType":"PLAYLIST","data":{{"uuid":"{CHARLIE}"}}}}],"cursor":null}}"#
            ),
        ),
    );
    server.on(
        "GET",
        FOLDERS,
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"items":[{{"itemType":"PLAYLIST","data":{{"uuid":"{ALPHA}"}}}}],"cursor":null}}"#
            ),
        ),
    );
}

struct App {
    server: TestServer,
    store: Arc<MemoryStore>,
    session: Entity<Session>,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    dirs: AppDirs,
    _root: tempfile::TempDir,
}

/// Abre uma janela do app sobre as configurações gravadas em `dirs`.
fn open_window(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
    dirs: &AppDirs,
) -> (AnyWindowHandle, Entity<Shell>) {
    let player = test_player(cx, session);
    let saved = Settings::load(dirs);
    let settings = cx.update(|cx| cx.new(|_| saved));
    let session = session.clone();
    let dirs = dirs.clone();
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
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
    })
}

async fn sign_in(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
    store: &MemoryStore,
    user: u64,
) {
    store
        .save(VAULT_KEY, &grant_json(user))
        .expect("grant no cofre de teste");
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(session, move |session, _| {
        matches!(session.state(), AuthState::SignedIn { user: signed, .. } if signed.id.0 == user)
    })
    .await;
}

async fn switch_to(cx: &mut TestAppContext, app: &App, user: u64) {
    app.session.update(cx, |session, cx| session.sign_out(cx));
    cx.condition(&app.session, |session, _| {
        matches!(session.state(), AuthState::SignedOut { .. })
    })
    .await;
    let store = app.store.clone();
    crate::session::tests::until(cx, Duration::from_secs(2), || {
        store.load(VAULT_KEY).unwrap().is_none()
    })
    .await;
    sign_in(cx, &app.session, &app.store, user).await;
}

/// O app logado na conta A, com a janela aberta.
async fn start(cx: &mut TestAppContext, server: TestServer) -> App {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let session = cx.update(|cx| {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store: store.clone(),
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(&server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        })
    });
    sign_in(cx, &session, &store, ADA).await;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
        cx.set_reduce_motion(true);
    });
    let root = tempfile::tempdir().expect("diretório temporário");
    let dirs = AppDirs::under(root.path());
    let (window, shell) = open_window(cx, &session, &dirs);
    App {
        server,
        store,
        session,
        window,
        shell,
        dirs,
        _root: root,
    }
}

fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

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

/// O canto superior esquerdo do elemento.
fn origin(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<(f32, f32)> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|element| {
            let origin = element.bounds().origin;
            (f32::from(origin.x), f32::from(origin.y))
        })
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

async fn until_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, text: &str) {
    wait(cx, &format!("{id} = {text}"), |cx| {
        label(cx, window, id).as_deref() == Some(text)
    })
    .await;
}

/// Espera os elementos aparecerem, de cima para baixo, nesta ordem.
async fn until_order(cx: &mut TestAppContext, window: AnyWindowHandle, ids: &[String]) {
    wait(cx, &format!("a ordem {ids:?}"), |cx| {
        let places: Vec<Option<(f32, f32)>> = ids.iter().map(|id| origin(cx, window, id)).collect();
        places.windows(2).all(|pair| match (pair[0], pair[1]) {
            // Leitura: linha a linha e, na linha, da esquerda à direita.
            (Some((ax, ay)), Some((bx, by))) => ay < by || (ay == by && ax < bx),
            _ => false,
        })
    })
    .await;
}

async fn sidebar_order(cx: &mut TestAppContext, window: AnyWindowHandle, uuids: &[&str]) {
    let ids: Vec<String> = uuids.iter().map(|uuid| row(uuid)).collect();
    until_order(cx, window, &ids).await;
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

fn right_click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn hover(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.hover(id, cx);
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

fn menu_index(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) -> Option<usize> {
    cx.update_window(window, |_, window, cx| {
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

async fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    wait(cx, &format!("o item {text}"), |cx| {
        menu_index(cx, window, text).is_some()
    })
    .await;
    let index = menu_index(cx, window, text).expect("o item");
    cx.update_window(window, |_, window, cx| {
        window.within("popup-menu").click(index, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn route(cx: &mut TestAppContext, app: &App) -> Route {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.read_with(cx, |router, _| router.current().clone())
}

fn go(cx: &mut TestAppContext, app: &App, to: Route) {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(to, cx));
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

async fn until_toast(cx: &mut TestAppContext, app: &App, text: &str) {
    wait(cx, &format!("o aviso {text}"), |cx| {
        app.shell
            .read_with(cx, |shell, cx| shell.toasts.read(cx).messages())
            .iter()
            .any(|message| message == text)
    })
    .await;
}

/// O que o `settings.json` guarda da biblioteca da conta.
fn saved(app: &App, user: u64) -> serde_json::Value {
    let json = serde_json::to_value(Settings::load(&app.dirs)).expect("settings em JSON");
    json["library"][user.to_string()].clone()
}

async fn sort_sidebar(cx: &mut TestAppContext, app: &App, choice: &str) {
    until_visible(cx, app.window, "sidebar-sort").await;
    click(cx, app.window, "sidebar-sort");
    pick(cx, app.window, choice).await;
}

/// A ordem escolhida é de cada conta e volta depois de reabrir o app.
#[gpui_kit::test]
async fn sidebar_sort_persists_per_account(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    click(cx, app.window, "sidebar-sort");
    wait(cx, "o menu de ordem", |cx| {
        menu_index(cx, app.window, "Recently played").is_some()
    })
    .await;
    for choice in ["Recently played", "Name", "TIDAL order"] {
        assert!(menu_index(cx, app.window, choice).is_some(), "{choice}");
    }
    for hidden in ["Library order", "Recently added", "Local custom order"] {
        assert!(menu_index(cx, app.window, hidden).is_none(), "{hidden}");
    }
    pick(cx, app.window, "Name").await;
    sidebar_order(cx, app.window, &[ALPHA, BRAVO, CHARLIE]).await;
    assert_eq!(saved(&app, ADA)["sidebar_sort"], "name");

    switch_to(cx, &app, GRACE).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;
    assert!(saved(&app, GRACE)["sidebar_sort"].is_null());

    switch_to(cx, &app, ADA).await;
    sidebar_order(cx, app.window, &[ALPHA, BRAVO, CHARLIE]).await;

    let (again, _shell) = open_window(cx, &app.session, &app.dirs);
    sidebar_order(cx, again, &[ALPHA, BRAVO, CHARLIE]).await;
}

/// Fixar leva a playlist ao topo, na ordem em que foi fixada, em qualquer
/// ordem da lista.
#[gpui_kit::test]
async fn pin_moves_playlist_to_top(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    right_click(cx, app.window, &row(BRAVO));
    pick(cx, app.window, "Pin to top").await;
    sidebar_order(cx, app.window, &[BRAVO, CHARLIE, ALPHA]).await;
    assert!(visible(cx, app.window, &format!("{}-pin", row(BRAVO))));
    assert!(!visible(cx, app.window, &format!("{}-pin", row(ALPHA))));

    right_click(cx, app.window, &row(ALPHA));
    pick(cx, app.window, "Pin to top").await;
    sidebar_order(cx, app.window, &[BRAVO, ALPHA, CHARLIE]).await;
    assert_eq!(
        saved(&app, ADA)["pinned"],
        serde_json::json!([BRAVO, ALPHA])
    );

    sort_sidebar(cx, &app, "Name").await;
    sidebar_order(cx, app.window, &[BRAVO, ALPHA, CHARLIE]).await;

    right_click(cx, app.window, &row(BRAVO));
    pick(cx, app.window, "Unpin").await;
    sidebar_order(cx, app.window, &[ALPHA, BRAVO, CHARLIE]).await;
    assert!(!visible(cx, app.window, &format!("{}-pin", row(BRAVO))));
    assert_eq!(saved(&app, ADA)["pinned"], serde_json::json!([ALPHA]));
}

/// A pasta vem antes das soltas, com as playlists dela recuadas; recolher
/// as esconde (e grava); a fixada sai da pasta.
#[gpui_kit::test]
async fn folder_groups_playlists(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    let app = start(cx, server).await;

    until_order(
        cx,
        app.window,
        &[FOLDER_ROW.into(), row(ALPHA), row(CHARLIE), row(BRAVO)],
    )
    .await;
    assert_eq!(
        label(cx, app.window, "folder-row-f-1-title").as_deref(),
        Some("Road trip")
    );
    assert_eq!(
        label(cx, app.window, "folder-row-f-1-subtitle").as_deref(),
        Some("1 item")
    );
    let inside = origin(cx, app.window, &format!("{}-title", row(ALPHA))).unwrap();
    let loose = origin(cx, app.window, &format!("{}-title", row(CHARLIE))).unwrap();
    assert_eq!(inside.0 - loose.0, 14.0, "recuo de um nível");

    click(cx, app.window, FOLDER_ROW);
    until_gone(cx, app.window, &row(ALPHA)).await;
    assert!(visible(cx, app.window, &row(CHARLIE)));
    assert_eq!(
        saved(&app, ADA)["collapsed_folders"],
        serde_json::json!(["f-1"])
    );
    click(cx, app.window, FOLDER_ROW);
    until_visible(cx, app.window, &row(ALPHA)).await;

    right_click(cx, app.window, &row(ALPHA));
    pick(cx, app.window, "Pin to top").await;
    until_order(
        cx,
        app.window,
        &[row(ALPHA), FOLDER_ROW.into(), row(CHARLIE)],
    )
    .await;
    let pinned = origin(cx, app.window, &format!("{}-title", row(ALPHA))).unwrap();
    let loose = origin(cx, app.window, &format!("{}-title", row(CHARLIE))).unwrap();
    assert_eq!(pinned.0, loose.0, "a fixada fica no nível raiz");
}

/// "Rename" no menu da pasta abre o diálogo e a linha muda antes da
/// resposta.
#[gpui_kit::test]
async fn sidebar_rename_updates_row(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    let rename = format!("{FOLDERS}/rename");
    server.on(
        "PUT",
        &rename,
        ScriptedResponse::json(200, "{}").with_delay(Duration::from_millis(400)),
    );
    let app = start(cx, server).await;
    until_visible(cx, app.window, FOLDER_ROW).await;

    right_click(cx, app.window, FOLDER_ROW);
    wait(cx, "o menu da pasta", |cx| {
        menu_index(cx, app.window, "Delete folder").is_some()
    })
    .await;
    pick(cx, app.window, "Rename").await;
    until_visible(cx, app.window, "dialog-card").await;
    assert_eq!(
        label(cx, app.window, "dialog-heading").as_deref(),
        Some("Rename folder")
    );
    click(cx, app.window, "dialog-title-input");
    press(cx, app.window, "ctrl-a");
    typed(cx, app.window, "Gym");
    press(cx, app.window, "enter");

    assert_eq!(
        label(cx, app.window, "folder-row-f-1-title").as_deref(),
        Some("Gym"),
        "na hora"
    );
    let put = until_sent(cx, &app, "PUT", &rename).await;
    assert!(put.path.contains("name=Gym"), "{}", put.path);
    assert!(put.path.contains("trn%3Afolder%3Af-1"), "{}", put.path);
    until_toast(cx, &app, "Folder renamed").await;
}

/// A recusa devolve o nome antigo e avisa.
#[gpui_kit::test]
async fn refused_folder_rename_restores_the_row(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    server.on(
        "PUT",
        &format!("{FOLDERS}/rename"),
        ScriptedResponse::json(403, "{}").with_delay(Duration::from_millis(150)),
    );
    let app = start(cx, server).await;
    until_visible(cx, app.window, FOLDER_ROW).await;

    right_click(cx, app.window, FOLDER_ROW);
    pick(cx, app.window, "Rename").await;
    until_visible(cx, app.window, "dialog-card").await;
    click(cx, app.window, "dialog-title-input");
    press(cx, app.window, "ctrl-a");
    typed(cx, app.window, "Gym");
    press(cx, app.window, "enter");
    until_label(cx, app.window, "folder-row-f-1-title", "Gym").await;

    until_toast(cx, &app, "Couldn't rename the folder").await;
    until_label(cx, app.window, "folder-row-f-1-title", "Road trip").await;
}

/// "Delete folder" tira a pasta na hora e as playlists ficam; a recusa a
/// devolve.
#[gpui_kit::test]
async fn delete_folder_keeps_playlists_and_rolls_back(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    server.on(
        "PUT",
        &format!("{FOLDERS}/move"),
        ScriptedResponse::json(403, "{}").with_delay(Duration::from_millis(200)),
    );
    let app = start(cx, server).await;
    until_visible(cx, app.window, FOLDER_ROW).await;

    right_click(cx, app.window, FOLDER_ROW);
    pick(cx, app.window, "Delete folder").await;
    assert!(!visible(cx, app.window, FOLDER_ROW), "sai na hora");
    assert!(visible(cx, app.window, &row(ALPHA)), "a playlist fica");

    until_toast(cx, &app, "Couldn't delete the folder").await;
    until_visible(cx, app.window, FOLDER_ROW).await;
    let put = until_sent(cx, &app, "PUT", &format!("{FOLDERS}/move")).await;
    assert!(put.path.contains("folderId=root"), "{}", put.path);
    assert!(put.path.contains(ALPHA), "{}", put.path);
    assert!(sent(&app.server, "PUT", &format!("{FOLDERS}/remove")).is_empty());
}

/// Mover para uma pasta aparece na sidebar na hora; a recusa desfaz.
#[gpui_kit::test]
async fn move_to_folder_is_optimistic(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    server.on(
        "PUT",
        &format!("{FOLDERS}/move"),
        ScriptedResponse::json(403, "{}").with_delay(Duration::from_millis(300)),
    );
    let app = start(cx, server).await;
    until_visible(cx, app.window, FOLDER_ROW).await;

    right_click(cx, app.window, &row(ALPHA));
    wait(cx, "o menu", |cx| {
        menu_index(cx, app.window, "Move to folder").is_some()
    })
    .await;
    let index = menu_index(cx, app.window, "Move to folder").unwrap();
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").hover(index, cx);
    })
    .unwrap();
    until_visible(cx, app.window, "submenu").await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let menu = window.within("submenu");
        let root = (0..12)
            .find(|index| {
                menu.try_find(*index)
                    .is_some_and(|item| item.label() == Some("Playlists"))
            })
            .expect("a raiz");
        window.within("submenu").click(root, cx);
    })
    .unwrap();
    cx.run_until_parked();
    until_label(cx, app.window, "folder-row-f-1-subtitle", "0 items").await;

    until_toast(cx, &app, "Couldn't move the playlist").await;
    until_label(cx, app.window, "folder-row-f-1-subtitle", "1 item").await;
}

/// O botão "Create a playlist" oferece playlist ou pasta.
#[gpui_kit::test]
async fn sidebar_create_opens_dialogs(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA]).await;
    assert_eq!(
        label(cx, app.window, "sidebar-list-title").as_deref(),
        Some("All playlists")
    );

    for (item, heading) in [("Playlist", "Create playlist"), ("Folder", "New folder")] {
        click(cx, app.window, "sidebar-create");
        pick(cx, app.window, item).await;
        until_visible(cx, app.window, "dialog-card").await;
        assert_eq!(
            label(cx, app.window, "dialog-heading").as_deref(),
            Some(heading)
        );
        press(cx, app.window, "escape");
        until_gone(cx, app.window, "dialog-card").await;
    }
}

/// As medidas do inventário: linhas de 52 com capa de 36, cabeçalho de 54 e
/// navegação de 40.
#[gpui_kit::test]
async fn sidebar_matches_inventory_sizes(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA]).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let size = |id: String| {
            let bounds = window.find(id).bounds().size;
            (f32::from(bounds.width), f32::from(bounds.height))
        };
        assert_eq!(size(row(CHARLIE)), (219.0, 52.0));
        assert_eq!(size(format!("{}-cover", row(CHARLIE))), (36.0, 36.0));
        assert_eq!(size("sidebar-list-header".into()).1, 54.0);
        assert_eq!(size("sidebar-create".into()), (24.0, 24.0));
        assert_eq!(size("sidebar-sort".into()), (24.0, 24.0));
        assert_eq!(size("nav-music".into()).1, 40.0);
        assert_eq!(size("collapse-sidebar".into()), (28.0, 28.0));
    })
    .unwrap();
}

/// O play sobre a capa toca a playlist sem abrir a página, e ela passa ao
/// topo de "Recently played".
#[gpui_kit::test]
async fn cover_play_starts_playlist(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let items = format!("/v1/playlists/{BRAVO}/items");
    server.on(
        "GET",
        &items,
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"type":"track","item":{"id":42,"title":"Rosewood","duration":200,"artists":[{"id":8847,"name":"Artista"}]}}]}"#,
        ),
    );
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;
    let before = route(cx, &app);

    hover(cx, app.window, &row(BRAVO));
    click(cx, app.window, &format!("{}-play", row(BRAVO)));

    until_sent(cx, &app, "GET", &items).await;
    assert_eq!(route(cx, &app), before, "tocar não abre a página");
    sidebar_order(cx, app.window, &[BRAVO, CHARLIE, ALPHA]).await;
    assert_eq!(saved(&app, ADA)["recent"], serde_json::json!([BRAVO]));
}

/// O que o TIDAL diz que foi tocado há pouco ordena a sidebar.
#[gpui_kit::test]
async fn recently_played_history_orders_the_sidebar(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        "/v1/me/player/recently-played",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"items":[{{"type":"playlist","item":{},"playedAt":"2026-11-27T10:00:00Z"}}]}}"#,
                playlist_json(BRAVO, "Bravo")
            ),
        ),
    );
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[BRAVO, CHARLIE, ALPHA]).await;
}

/// "Liked Songs" abre a lista sem precisar de pin: fixar só mostra o pin
/// e desafixar não tira a linha do topo.
#[gpui_kit::test]
async fn liked_songs_lead_the_list_without_a_pin(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let liked = format!("/v1/users/{ADA}/favorites/tracks");
    server.on("GET", &liked, ScriptedResponse::json(200, &page_json(&[])));
    let app = start(cx, server).await;
    until_order(cx, app.window, &["playlist-row-liked".into(), row(CHARLIE)]).await;

    right_click(cx, app.window, "playlist-row-liked");
    pick(cx, app.window, "Play now").await;
    until_sent(cx, &app, "GET", &liked).await;

    right_click(cx, app.window, "playlist-row-liked");
    pick(cx, app.window, "Pin to top").await;
    until_visible(cx, app.window, "playlist-row-liked-pin").await;
    right_click(cx, app.window, "playlist-row-liked");
    pick(cx, app.window, "Unpin").await;
    until_gone(cx, app.window, "playlist-row-liked-pin").await;
    assert!(
        visible(cx, app.window, "playlist-row-liked"),
        "as curtidas continuam no topo sem pin"
    );
}

/// Clicar nas curtidas abre `Route::LikedSongs`, e o subtítulo conta as
/// faixas quando a página delas carrega.
#[gpui_kit::test]
async fn liked_row_opens_liked_songs_with_track_count(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let liked = format!("/v1/users/{ADA}/favorites/tracks");
    let track = |id: u64, title: &str| {
        format!(
            r#"{{"item":{{"id":{id},"title":"{title}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}}}"#
        )
    };
    server.on(
        "GET",
        &liked,
        ScriptedResponse::json(200, &page_json(&[track(1, "One"), track(2, "Two")])),
    );
    let app = start(cx, server).await;
    until_visible(cx, app.window, "playlist-row-liked").await;
    assert_eq!(
        label(cx, app.window, "playlist-row-liked-subtitle").as_deref(),
        Some("Playlist"),
        "sem a página, o subtítulo é o fallback"
    );
    click(cx, app.window, "playlist-row-liked");
    assert_eq!(route(cx, &app), Route::LikedSongs);
    until_label(cx, app.window, "playlist-row-liked-subtitle", "2 songs").await;
}

/// Sem uma ordem própria da sidebar (ainda não há), o menu da playlist não
/// oferece "Sort by recently played".
#[gpui_kit::test]
async fn playlist_menu_hides_recently_played_without_custom_order(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA]).await;
    sort_sidebar(cx, &app, "Name").await;
    sidebar_order(cx, app.window, &[ALPHA, BRAVO, CHARLIE]).await;

    right_click(cx, app.window, &row(ALPHA));
    wait(cx, "o menu da playlist", |cx| {
        menu_index(cx, app.window, "Pin to top").is_some()
    })
    .await;
    assert_eq!(menu_index(cx, app.window, "Sort by recently played"), None);
}

/// O topo do rail tem a marca (glifo genérico de música, sem logo da
/// TIDAL) ao lado do botão expandir — no macOS, a faixa é dos semáforos
/// e o expandir mora na top bar, depois deles (como o Talune).
#[gpui_kit::test]
async fn rail_header_has_mark_and_expand(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "collapse-sidebar").await;
    click(cx, app.window, "collapse-sidebar");
    until_visible(cx, app.window, "expand-sidebar").await;

    if cfg!(target_os = "macos") {
        assert!(
            !visible(cx, app.window, "sidebar-rail-mark"),
            "a marca sai do topo do rail no macOS"
        );
    }
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let expand = window.find("expand-sidebar").bounds();
        if cfg!(target_os = "macos") {
            assert!(
                expand.left() >= px(80.0),
                "o expandir fica depois dos semáforos: {expand:?}"
            );
            assert!(
                expand.bottom() <= px(crate::theme::tokens::layout::HEADER_HEIGHT),
                "o expandir fica na faixa da top bar: {expand:?}"
            );
        } else {
            let header = window.find("sidebar-rail-header").bounds();
            let mark = window.find("sidebar-rail-mark").bounds();
            assert!(header.contains(&mark.center()), "{header:?} {mark:?}");
            assert!(header.contains(&expand.center()), "{header:?} {expand:?}");
            assert!(mark.right() <= expand.left(), "{mark:?} {expand:?}");
        }
    })
    .unwrap();
}

/// Recolhida, a sidebar mostra as capas das playlists, que abrem a página.
#[gpui_kit::test]
async fn rail_lists_playlist_covers(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA]).await;
    click(cx, app.window, "collapse-sidebar");

    let tile = format!("rail-playlist-{ALPHA}");
    until_visible(cx, app.window, &tile).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let size = window.find(tile.clone()).bounds().size;
        assert_eq!((size.width, size.height), (px(52.), px(52.)));
    })
    .unwrap();
    click(cx, app.window, &tile);
    assert_eq!(
        route(cx, &app),
        Route::Playlist(model::PlaylistId(ALPHA.into()))
    );
}

fn mixes(server: &TestServer) {
    server.on(
        "GET",
        "/v2/favorites/mixes",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":2,"items":[{"id":"m-1","title":"My Mix 1","subTitle":"Daft Punk and more","mixType":"DISCOVERY_MIX"},{"id":"m-2","title":"Get Lucky Radio","mixType":"TRACK_MIX"}]}"#,
        ),
    );
}

fn albums(server: &TestServer) {
    let album = |id: u64, title: &str| {
        format!(
            r#"{{"item":{{"id":{id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":10,"duration":600}}}}"#
        )
    };
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/albums"),
        ScriptedResponse::json(200, &page_json(&[album(1, "Zeta"), album(2, "alpha")])),
    );
    let artist = |id: u64, name: &str| format!(r#"{{"item":{{"id":{id},"name":"{name}"}}}}"#);
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/artists"),
        ScriptedResponse::json(200, &page_json(&[artist(1, "Yara"), artist(2, "Abel")])),
    );
}

/// Os vídeos favoritados da conta.
/// Os itens de uma playlist para a fila de downloads a ler.
fn playlist_items(server: &TestServer, uuid: &str, ids: &[u64]) {
    let items: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r#"{{"type":"track","item":{{"id":{id},"title":"Faixa {id}","duration":100,"allowStreaming":true,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}}}"#
            )
        })
        .collect();
    server.on(
        "GET",
        &format!("/v1/playlists/{uuid}/items"),
        ScriptedResponse::json(200, &page_json(&items)),
    );
}

fn videos(server: &TestServer) {
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/videos"),
        ScriptedResponse::json(
            200,
            &page_json(&[
                r#"{"item":{"id":1,"title":"Around the World","duration":244,"artists":[{"id":8847,"name":"Daft Punk"}],"releaseDate":"2007-05-14"}}"#.into(),
                r#"{"item":{"id":2,"title":"Starboy","duration":281,"artists":[{"id":5534200,"name":"The Weeknd"}]}}"#.into(),
            ]),
        ),
    );
}

async fn open_section(cx: &mut TestAppContext, app: &App, section: &str) {
    go(cx, app, Route::Collection);
    let pill = format!("collection-section-{section}");
    until_visible(cx, app.window, &pill).await;
    click(cx, app.window, &pill);
}

fn card_title(section: &str, index: usize) -> String {
    format!("collection-{section}-card-{index}-title")
}

/// A seção "Mixes & Radio" lista os mixes da conta, sem filtro, e o card
/// abre o mix.
#[gpui_kit::test]
async fn collection_mixes_section_lists_mixes(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "mixes").await;

    until_label(cx, app.window, &card_title("mixes", 0), "My Mix 1").await;
    until_label(cx, app.window, &card_title("mixes", 1), "Get Lucky Radio").await;
    assert_eq!(
        label(cx, app.window, "collection-title").as_deref(),
        Some("Mixes & Radio")
    );
    assert!(!visible(cx, app.window, "collection-filter"));
    let get = until_sent(cx, &app, "GET", "/v2/favorites/mixes").await;
    assert!(get.path.contains("limit=50"), "{}", get.path);

    click(cx, app.window, "collection-mixes-card-0");
    assert_eq!(route(cx, &app), Route::Mix(model::MixId("m-1".into())));
}

/// Cada página guarda a própria ordem, também depois de reabrir o app.
#[gpui_kit::test]
async fn page_sort_saved_per_page(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;

    click(cx, app.window, "collection-options");
    wait(cx, "o menu de ordem", |cx| {
        menu_index(cx, app.window, "Release date").is_some()
    })
    .await;
    for choice in ["Date added", "A-Z", "Artist", "Release date"] {
        assert!(menu_index(cx, app.window, choice).is_some(), "{choice}");
    }
    pick(cx, app.window, "A-Z").await;
    until_label(cx, app.window, &card_title("albums", 0), "alpha").await;
    assert_eq!(saved(&app, ADA)["page_sort"]["albums"], "name");

    click(cx, app.window, "collection-section-artists");
    until_label(cx, app.window, &card_title("artists", 0), "Yara").await;
    assert!(saved(&app, ADA)["page_sort"]["artists"].is_null());

    click(cx, app.window, "collection-section-albums");
    until_label(cx, app.window, &card_title("albums", 0), "alpha").await;

    let (again, shell) = open_window(cx, &app.session, &app.dirs);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Collection, cx));
    until_visible(cx, again, "collection-section-albums").await;
    click(cx, again, "collection-section-albums");
    until_label(cx, again, &card_title("albums", 0), "alpha").await;
}

/// O menu da página de playlists cria playlist ou pasta e tem "Sorting".
#[gpui_kit::test]
async fn playlists_page_options_create_and_sort(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "playlists").await;
    until_label(cx, app.window, &card_title("playlists", 0), "Charlie").await;

    click(cx, app.window, "collection-options");
    wait(cx, "o menu", |cx| {
        menu_index(cx, app.window, "Sorting").is_some()
    })
    .await;
    assert!(menu_index(cx, app.window, "Create folder").is_some());
    let index = menu_index(cx, app.window, "Sorting").unwrap();
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").hover(index, cx);
    })
    .unwrap();
    until_visible(cx, app.window, "submenu").await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let menu = window.within("submenu");
        let labels: Vec<String> = (0..8)
            .filter_map(|index| menu.try_find(index))
            .filter_map(|item| item.label().map(str::to_string))
            .collect();
        assert_eq!(labels, ["Created date", "Updated date", "Alphabetical"]);
        window.within("submenu").click(2, cx);
    })
    .unwrap();
    cx.run_until_parked();
    until_label(cx, app.window, &card_title("playlists", 0), "alpha").await;
    assert_eq!(saved(&app, ADA)["page_sort"]["playlists"], "name");

    click(cx, app.window, "collection-options");
    pick(cx, app.window, "Create playlist").await;
    until_visible(cx, app.window, "dialog-card").await;
}

/// Cada seção tem o seu vazio, e o filtro avisa quando nada casa.
#[gpui_kit::test]
async fn collection_sections_have_their_empty_states(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    for path in [
        format!("/v1/users/{ADA}/favorites/albums"),
        format!("/v1/users/{ADA}/favorites/artists"),
        "/v2/favorites/mixes".to_string(),
    ] {
        server.on("GET", &path, ScriptedResponse::json(200, &page_json(&[])));
    }
    let app = start(cx, server).await;
    for (section, title, body) in [
        ("albums", "No saved albums", "Saved albums appear here."),
        (
            "artists",
            "No followed artists",
            "Followed artists appear here.",
        ),
        (
            "mixes",
            "No mixes yet",
            "Mixes and radios you add to your collection appear here.",
        ),
    ] {
        open_section(cx, &app, section).await;
        until_label(
            cx,
            app.window,
            &format!("collection-{section}-empty-title"),
            title,
        )
        .await;
        assert_eq!(
            label(cx, app.window, &format!("collection-{section}-empty-body")).as_deref(),
            Some(body)
        );
    }

    open_section(cx, &app, "playlists").await;
    until_visible(cx, app.window, &card_title("playlists", 0)).await;
    click(cx, app.window, "collection-filter");
    typed(cx, app.window, "bra");
    until_label(cx, app.window, &card_title("playlists", 0), "Bravo").await;
    assert!(!visible(cx, app.window, &card_title("playlists", 1)));
    typed(cx, app.window, "zzz");
    until_label(
        cx,
        app.window,
        "collection-playlists-empty-title",
        "No matching playlists",
    )
    .await;
}

/// Uma leitura que falha mostra o aviso, não o vazio, e tenta de novo.
#[gpui_kit::test]
async fn collection_failed_section_retries(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        "/v2/favorites/mixes",
        ScriptedResponse::json(403, "{}"),
    );
    mixes(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "mixes").await;
    until_visible(cx, app.window, "collection-mixes-failed").await;
    assert!(!visible(cx, app.window, "collection-mixes-empty-title"));
    click(cx, app.window, "collection-mixes-retry");
    until_label(cx, app.window, &card_title("mixes", 0), "My Mix 1").await;
}

/// O chip "Offline" filtra cada seção pelos baixados: ligado, só o baixado
/// ("1 offline"); desligado, tudo de volta; sem baixados, um vazio próprio
/// (nunca a página de sem-rede).
#[gpui_kit::test]
async fn collection_offline_chip_filters_each_section(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    albums(&server);
    videos(&server);
    section_playlists(&server);
    section_tracks(&server);
    server.on(
        "GET",
        "/v1/albums/1/tracks",
        ScriptedResponse::json(200, &tracks_page(&[11, 12])),
    );
    playlist_items(&server, CHARLIE, &[41, 42]);
    // O áudio de verdade das faixas baixadas: o chip Offline só conta a
    // coleção pronta, sem jobs na fila.
    for id in [11, 12, 41, 42] {
        serve_track_audio(&server, id);
    }
    let app = start(cx, server).await;
    let state = tempfile::tempdir().expect("diretório temporário");
    let root = state.path().to_path_buf();
    let session = app.session.clone();
    let downloads = cx.update(|cx| {
        crate::shared_library::install(session.clone(), Some(root), cx);
        let settings = cx.new(|_| Settings::default());
        crate::downloads::install(session, settings, cx)
    });
    wait(cx, "os downloads", |cx| {
        downloads.read_with(cx, |downloads, _| downloads.ready())
    })
    .await;

    // Um álbum baixado (pelo menu, como o usuário faz).
    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
    right_click(cx, app.window, "collection-albums-card-0");
    pick(cx, app.window, "Download").await;
    until_toast(cx, &app, "Download started").await;

    // O chip só conta a coleção pronta: espera os jobs concluírem.
    wait(cx, "o álbum baixa", |cx| {
        downloads.read_with(cx, |downloads, _| {
            downloads.downloaded().contains(&11) && downloads.downloaded().contains(&12)
        })
    })
    .await;

    // Ligado: só o baixado, com a contagem. Desligado: tudo de volta.
    click(cx, app.window, "collection-albums-offline-chip");
    until_label(
        cx,
        app.window,
        "collection-albums-offline-count",
        "1 offline",
    )
    .await;
    assert!(!visible(cx, app.window, &card_title("albums", 1)));
    click(cx, app.window, "collection-albums-offline-chip");
    until_label(cx, app.window, &card_title("albums", 1), "alpha").await;

    // Uma playlist espelhada (pelo menu): o chip acha pelo `keeps`, com o
    // mesmo `CollectionRef` que o menu grava.
    open_section(cx, &app, "playlists").await;
    until_label(cx, app.window, &card_title("playlists", 0), "Charlie").await;
    right_click(cx, app.window, "collection-playlists-card-0");
    pick(cx, app.window, "Download").await;
    until_toast(cx, &app, "Download started").await;
    let charlie = CollectionRef::new(CollectionKind::Playlist, CHARLIE);
    assert!(downloads.read_with(cx, |downloads, _| downloads.keeps(&charlie)));
    wait(cx, "a playlist baixa", |cx| {
        downloads.read_with(cx, |downloads, _| {
            downloads.downloaded().contains(&41) && downloads.downloaded().contains(&42)
        })
    })
    .await;
    click(cx, app.window, "collection-playlists-offline-chip");
    until_label(
        cx,
        app.window,
        "collection-playlists-offline-count",
        "1 offline",
    )
    .await;
    assert!(!visible(cx, app.window, &card_title("playlists", 1)));
    click(cx, app.window, "collection-playlists-offline-chip");
    until_label(cx, app.window, &card_title("playlists", 1), "alpha").await;

    // Músicas sem nada baixado: ligado mostra o vazio explicativo com
    // "0 offline" (nunca a página de sem-rede); desligado traz as linhas.
    open_section(cx, &app, "tracks").await;
    until_visible(cx, app.window, "liked-row-0").await;
    click(cx, app.window, "collection-tracks-offline-chip");
    until_label(
        cx,
        app.window,
        "collection-tracks-offline-count",
        "0 offline",
    )
    .await;
    until_visible(cx, app.window, "collection-tracks-offline-empty").await;
    assert_eq!(
        label(cx, app.window, "collection-tracks-offline-empty-body").as_deref(),
        Some("0 offline")
    );
    assert!(!visible(cx, app.window, "collection-offline"));
    until_gone(cx, app.window, "liked-row-0").await;
    click(cx, app.window, "collection-tracks-offline-chip");
    until_visible(cx, app.window, "liked-row-0").await;
    // Fora da Coleção, a tabela partilhada volta a mostrar tudo (o chip
    // não vaza para Curtidas); voltando, o chip está desligado.
    click(cx, app.window, "collection-tracks-offline-chip");
    until_gone(cx, app.window, "liked-row-0").await;
    click(cx, app.window, "playlist-row-liked");
    until_visible(cx, app.window, "liked-row-0").await;
    open_section(cx, &app, "tracks").await;
    until_visible(cx, app.window, "liked-row-0").await;

    // Nas seções sem nada baixável (a playlist espelhada se provou acima):
    // o vazio próprio, não o de sem-rede.
    for (section, first) in [
        ("videos", "Around the World"),
        ("artists", "Yara"),
        ("mixes", "My Mix 1"),
    ] {
        open_section(cx, &app, section).await;
        until_label(cx, app.window, &card_title(section, 0), first).await;
        click(
            cx,
            app.window,
            &format!("collection-{section}-offline-chip"),
        );
        until_visible(
            cx,
            app.window,
            &format!("collection-{section}-offline-empty"),
        )
        .await;
        assert_eq!(
            label(
                cx,
                app.window,
                &format!("collection-{section}-offline-empty-body")
            )
            .as_deref(),
            Some("0 offline")
        );
        assert!(!visible(
            cx,
            app.window,
            &format!("collection-{section}-offline")
        ));
        click(
            cx,
            app.window,
            &format!("collection-{section}-offline-chip"),
        );
        until_label(cx, app.window, &card_title(section, 0), first).await;
    }
}

/// O chip "Offline" nos álbuns mostra o álbum com todas as faixas
/// baixadas, mesmo sem espelhamento: as faixas vêm da grade lida uma vez.
#[gpui_kit::test]
async fn collection_offline_chip_shows_album_with_all_tracks_downloaded(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    server.on(
        "GET",
        "/v1/albums/2/tracks",
        ScriptedResponse::json(200, &tracks_page(&[21, 22])),
    );
    let app = start(cx, server).await;
    let state = tempfile::tempdir().expect("diretório temporário");
    let root = state.path().to_path_buf();
    let session = app.session.clone();
    let downloads = cx.update(|cx| {
        crate::shared_library::install(session.clone(), Some(root), cx);
        let settings = cx.new(|_| Settings::default());
        crate::downloads::install(session, settings, cx)
    });
    wait(cx, "os downloads", |cx| {
        downloads.read_with(cx, |downloads, _| downloads.ready())
    })
    .await;
    // As faixas do "alpha" baixadas avulsas, sem espelhar o álbum.
    downloads.update(cx, |downloads, cx| downloads.seed_downloaded(&[21, 22], cx));
    let alpha = CollectionRef::new(CollectionKind::Album, "2");
    assert!(
        !downloads.read_with(cx, |downloads, _| downloads.keeps(&alpha)),
        "o álbum não é espelhado: vale só as faixas"
    );

    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
    until_label(
        cx,
        app.window,
        "collection-albums-offline-count",
        "0 offline",
    )
    .await;
    click(cx, app.window, "collection-albums-offline-chip");
    // As faixas chegam da grade: só o "alpha" está inteiro no disco (o
    // "Zeta" falha sem mock e cai para só-espelhado).
    until_label(
        cx,
        app.window,
        "collection-albums-offline-count",
        "1 offline",
    )
    .await;
    until_label(cx, app.window, &card_title("albums", 0), "alpha").await;
    assert!(!visible(cx, app.window, &card_title("albums", 1)));
    click(cx, app.window, "collection-albums-offline-chip");
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
}

/// O submenu "Collection" abre no hover e leva à seção.
#[gpui_kit::test]
async fn collection_flyout_opens_sections(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    assert!(!visible(cx, app.window, "collection-flyout"));

    hover(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout-mixes").await;
    for item in [
        "playlists",
        "albums",
        "tracks",
        "videos",
        "artists",
        "save-for-later",
    ] {
        assert!(visible(
            cx,
            app.window,
            &format!("collection-flyout-{item}")
        ));
    }
    for item in ["history", "downloads"] {
        assert!(
            !visible(cx, app.window, &format!("collection-flyout-{item}")),
            "fora do menu: {item}"
        );
    }
    click(cx, app.window, "collection-flyout-mixes");
    assert_eq!(route(cx, &app), Route::Collection);
    until_label(cx, app.window, "collection-title", "Mixes & Radio").await;
}

/// As playlists da seção (as da conta mais as seguidas).
fn section_playlists(server: &TestServer) {
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/playlistsAndFavoritePlaylists"),
        ScriptedResponse::json(
            200,
            &page_json(&[
                format!(
                    r#"{{"type":"USER_CREATED","playlist":{}}}"#,
                    playlist_json(ALPHA, "alpha")
                ),
                r#"{"type":"USER_FAVORITE","playlist":{"uuid":"dddddddd-1111-4222-8333-444444444444","title":"Daily Delta","numberOfTracks":9,"creator":{"id":0}}}"#.into(),
            ]),
        ),
    );
}

/// As faixas da seção (a página reaproveita as curtidas).
fn section_tracks(server: &TestServer) {
    let track = |id: u64, title: &str| {
        format!(
            r#"{{"item":{{"id":{id},"title":"{title}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}}}"#
        )
    };
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/tracks"),
        ScriptedResponse::json(200, &page_json(&[track(1, "One"), track(2, "Two")])),
    );
}

/// `collection_flyout_rows_navigate_to_their_sections`: cada linha do menu
/// de Coleção abre a `Route::Collection` na seção dela, com o título e o
/// conteúdo da seção na tela.
#[gpui_kit::test]
async fn collection_flyout_rows_navigate_to_their_sections(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    albums(&server);
    videos(&server);
    section_playlists(&server);
    section_tracks(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    for (slug, title) in [
        ("mixes", "Mixes & Radio"),
        ("playlists", "Playlists"),
        ("albums", "Albums"),
        ("tracks", "Songs"),
        ("videos", "Videos"),
        ("artists", "Profiles"),
    ] {
        hover(cx, app.window, "nav-collection");
        until_visible(cx, app.window, &format!("collection-flyout-{slug}")).await;
        click(cx, app.window, &format!("collection-flyout-{slug}"));
        assert_eq!(route(cx, &app), Route::Collection);
        until_label(cx, app.window, "collection-title", title).await;
        match slug {
            "mixes" => until_label(cx, app.window, &card_title(slug, 0), "My Mix 1").await,
            "playlists" => {
                until_label(cx, app.window, &card_title(slug, 0), "Charlie").await;
            }
            "albums" => until_label(cx, app.window, &card_title(slug, 0), "Zeta").await,
            "tracks" => until_visible(cx, app.window, "liked-row-0").await,
            "videos" => {
                until_label(cx, app.window, &card_title(slug, 0), "Around the World").await;
            }
            _ => until_label(cx, app.window, &card_title(slug, 0), "Yara").await,
        }
    }
}

/// `collection_label_click_opens_no_route`: o rótulo "Collection" é só a
/// âncora do submenu — o clique não navega (nem no painel nem no rail) e
/// sim fixa o submenu; o Enter na linha alterna; só as linhas do submenu
/// abrem a `Route::Collection`, na seção delas.
#[gpui_kit::test]
async fn collection_label_click_opens_no_route(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    assert_eq!(route(cx, &app), Route::Home);
    assert!(!visible(cx, app.window, "collection-flyout"));

    // O clique abre o submenu sem sair da página.
    click(cx, app.window, "nav-collection");
    assert_eq!(route(cx, &app), Route::Home, "o clique não navega");
    until_visible(cx, app.window, "collection-flyout-mixes").await;

    // Longe do ponteiro, o submenu do clique continua aberto (fixou).
    hover(cx, app.window, "nav-music");
    assert!(
        visible(cx, app.window, "collection-flyout"),
        "o clique fixou o submenu"
    );

    // O Enter na linha alterna: fecha e abre, sem navegar.
    press(cx, app.window, "enter");
    until_gone(cx, app.window, "collection-flyout").await;
    assert_eq!(route(cx, &app), Route::Home, "o Enter não navega");
    press(cx, app.window, "enter");
    until_visible(cx, app.window, "collection-flyout-mixes").await;

    // Só a linha do submenu navega, para a seção dela.
    click(cx, app.window, "collection-flyout-mixes");
    assert_eq!(route(cx, &app), Route::Collection);
    until_label(cx, app.window, "collection-title", "Mixes & Radio").await;

    // No rail vale o mesmo: o clique abre sem navegar.
    go(cx, &app, Route::Home);
    click(cx, app.window, "collapse-sidebar");
    until_visible(cx, app.window, "expand-sidebar").await;
    click(cx, app.window, "nav-collection");
    assert_eq!(route(cx, &app), Route::Home, "o clique no rail não navega");
    until_visible(cx, app.window, "collection-flyout-mixes").await;
    click(cx, app.window, "collection-flyout-mixes");
    assert_eq!(route(cx, &app), Route::Collection);
}

/// `collection_flyout_closes_on_outside_click`: com o submenu fixado pelo
/// clique, clicar numa linha fora dele (Feed) navega e o submenu some; o
/// Escape com o foco na âncora fecha sem navegar.
#[gpui_kit::test]
async fn collection_flyout_closes_on_outside_click(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;

    // Fixa pelo clique e sai pelo Feed: o submenu fecha junto da rota.
    click(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout-mixes").await;
    click(cx, app.window, "nav-feed");
    assert_eq!(route(cx, &app), Route::Feed);
    until_gone(cx, app.window, "collection-flyout").await;

    // De volta à Home, fixa de novo e fecha no Escape sem navegar.
    go(cx, &app, Route::Home);
    click(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout-mixes").await;
    press(cx, app.window, "escape");
    until_gone(cx, app.window, "collection-flyout").await;
    assert_eq!(route(cx, &app), Route::Home, "o Escape não navega");
}

/// `collection_flyout_is_opaque_and_matches_player_bar`: o submenu da
/// Coleção abre opaco, no fundo da barra do player — a cor efetivamente
/// pintada no quad do `collection-flyout` é o `player_bar_bg` (alfa 1.0
/// nos dois temas), não o `floating_surface` translúcido.
#[gpui_kit::test]
async fn collection_flyout_is_opaque_and_matches_player_bar(cx: &mut TestAppContext) {
    use crate::theme::tokens::color::{self, alpha};
    assert_eq!(alpha(color::dark::PLAYER_BAR_BG), 1.0);
    assert_eq!(alpha(color::light::PLAYER_BAR_BG), 1.0);
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    hover(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout").await;
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        cx.update(|cx| crate::theme::apply(theme, cx));
        cx.run_until_parked();
        let painted = cx
            .update_window(app.window, |_, window, cx| {
                window.render_frame(cx);
                let flyout = window.find("collection-flyout").bounds();
                let expected = cx.tidal().player_bar_bg;
                let scale = window.scale_factor();
                // A cor pintada de verdade: o quad com os bounds do
                // flyout (em pixels escalados) na cena do quadro.
                let color = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        (quad.bounds.origin.x.0 - f32::from(flyout.origin.x) * scale).abs() < 1.0
                            && (quad.bounds.origin.y.0 - f32::from(flyout.origin.y) * scale).abs()
                                < 1.0
                            && (quad.bounds.size.width.0 - f32::from(flyout.size.width) * scale)
                                .abs()
                                < 1.0
                            && (quad.bounds.size.height.0 - f32::from(flyout.size.height) * scale)
                                .abs()
                                < 1.0
                    })
                    .find_map(|quad| quad.background.as_solid());
                assert_eq!(
                    color,
                    Some(expected),
                    "o quad do submenu pinta o fundo da barra ({theme:?})"
                );
                color.expect("o submenu pintou um fundo sólido")
            })
            .unwrap();
        assert_eq!(painted.a, 1.0, "o submenu é opaco ({theme:?})");
    }
}

/// A navegação segue o TIDAL: Música, Feed, Explorar, Coleção; o Upload
/// sai com `hide_uploads_tab` (o padrão); sem busca nem curtidas na nav
/// (a busca mora na barra superior, as curtidas lideram a lista).
#[gpui_kit::test]
async fn sidebar_nav_follows_tidal_order(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    until_order(
        cx,
        app.window,
        &[
            "nav-music".into(),
            "nav-feed".into(),
            "nav-explore".into(),
            "nav-upload".into(),
            "nav-collection".into(),
        ],
    )
    .await;
    for missing in ["nav-search", "nav-liked-songs"] {
        assert!(!visible(cx, app.window, missing), "fora da nav: {missing}");
    }
    // O flyout tem as 7 linhas, e Salvar para mais tarde abre a página.
    hover(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout-save-for-later").await;
    click(cx, app.window, "collection-flyout-save-for-later");
    assert_eq!(route(cx, &app), Route::SaveForLater);
}

/// Sem `hide_uploads_tab`, a linha Upload já vem à mostra e abre a
/// página; ligado, ela some da barra.
#[gpui_kit::test]
async fn upload_row_shows_when_hide_uploads_is_off(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    assert!(
        visible(cx, app.window, "nav-upload"),
        "o padrão mostra o Upload"
    );
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-upload", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(route(cx, &app), Route::Uploads);
    let mut saved = Settings::load(&app.dirs);
    saved.hide_uploads_tab = true;
    saved.save(&app.dirs).expect("grava a preferência");
    let (again, _) = open_window(cx, &app.session, &app.dirs);
    until_visible(cx, again, "nav-collection").await;
    assert!(!visible(cx, again, "nav-upload"), "esconder tira a linha");
}

/// O play do card é o botão redondo de 40 no canto da capa: toca sem abrir
/// a página; o resto da capa abre.
#[gpui_kit::test]
async fn collection_card_play_button_plays_without_opening(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "mixes").await;
    until_label(cx, app.window, &card_title("mixes", 0), "My Mix 1").await;

    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.hover("collection-mixes-card-0", cx);
        window.render_frame(cx);
        // A célula estica para encher a largura (mínimo 232): a largura
        // é (grade − vãos)/colunas e a altura acompanha (232 de capa +
        // 111 de texto na mínima).
        let grid = window.find("collection-mixes").bounds();
        let grid_width = f32::from(grid.size.width);
        let columns = ((grid_width + 16.0) / (232.0 + 16.0)).floor().max(1.0);
        let expected = (grid_width - 16.0 * (columns - 1.0)) / columns;
        let card = window.find("collection-mixes-card-0").bounds();
        let width = f32::from(card.size.width);
        assert!(
            (width - expected).abs() < 1.0,
            "a célula estica para encher a grade: {card:?} em {grid:?}"
        );
        assert!(
            (f32::from(card.size.height) - (width + 111.0)).abs() < 1.0,
            "a altura acompanha o esticado: {card:?}"
        );
        let play = window.find("collection-mixes-card-0-play").bounds();
        assert_eq!((play.size.width, play.size.height), (px(40.), px(40.)));
        assert_eq!(play.origin.x - card.origin.x, px(16.));
        assert!(
            (f32::from(play.origin.y) - f32::from(card.origin.y) - (width - 16.0 - 40.0)).abs()
                < 1.0,
            "o play segue no canto da capa: {play:?} no card {card:?}"
        );
        window.click("collection-mixes-card-0-play", cx);
    })
    .unwrap();
    cx.run_until_parked();
    until_sent(cx, &app, "GET", "/v1/mixes/m-1/items").await;
    assert_eq!(route(cx, &app), Route::Collection);
}

/// Recolher fecha o submenu; no rail ele encosta na linha, sem vão para o
/// ponteiro atravessar.
#[gpui_kit::test]
async fn collection_flyout_follows_the_rail(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    until_visible(cx, app.window, "nav-collection").await;
    hover(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout").await;

    press(cx, app.window, "ctrl-b");
    until_visible(cx, app.window, "expand-sidebar").await;
    assert!(!visible(cx, app.window, "collection-flyout"));

    hover(cx, app.window, "nav-collection");
    until_visible(cx, app.window, "collection-flyout").await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let row = window.find("nav-collection").bounds();
        let flyout = window.find("collection-flyout").bounds();
        assert!(flyout.origin.x <= row.right(), "{row:?} {flyout:?}");
    })
    .unwrap();
}

// ---- Menus de item (álbum, artista, playlist, mix) nos cards ----

/// Os rótulos do menu aberto, na ordem.
fn menu_labels(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        if window.try_find("popup-menu").is_none() {
            return Vec::new();
        }
        let menu = window.within("popup-menu");
        (0..40)
            .filter_map(|index| menu.try_find(index))
            .filter_map(|item| item.label().map(str::to_string))
            .collect()
    })
    .unwrap()
}

/// O `playbackinfo` e o áudio de uma faixa para os downloads a baixarem
/// de verdade (o chip Offline só conta a coleção pronta, sem jobs na fila).
fn serve_track_audio(server: &TestServer, id: u64) {
    use base64::Engine as _;
    let bts = format!(
        r#"{{"mimeType":"audio/flac","codecs":"flac","encryptionType":"NONE","urls":["{}/audio/{}?token=segredo"]}}"#,
        server.base_url(),
        id
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"LOSSLESS","manifestMimeType":"application/vnd.tidal.bts","manifest":"{}"}}"#,
                base64::engine::general_purpose::STANDARD.encode(bts)
            ),
        ),
    );
    server.on(
        "GET",
        &format!("/audio/{id}"),
        ScriptedResponse {
            status: 200,
            headers: Vec::new(),
            body: format!("audio da faixa {id}").into_bytes(),
            delay: None,
        },
    );
}

fn tracks_page(ids: &[u64]) -> String {
    let items: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r#"{{"id":{id},"title":"Faixa {id}","duration":100,"allowStreaming":true,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}"#
            )
        })
        .collect();
    page_json(&items)
}

fn queued(cx: &mut TestAppContext, app: &App) -> Vec<u64> {
    app.shell.read_with(cx, |shell, cx| {
        shell
            .player
            .read(cx)
            .queue_view()
            .queued
            .iter()
            .map(|track| track.id)
            .collect()
    })
}

fn written() -> ScriptedResponse {
    ScriptedResponse::json(200, "{}")
}

/// O clique direito no card de um álbum abre o menu do álbum, na ordem do
/// inventário (§14), com o rótulo da coleção e o link.
#[gpui_kit::test]
async fn card_right_click_opens_item_menu(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
    assert!(menu_labels(cx, app.window).is_empty());

    right_click(cx, app.window, "collection-albums-card-0");
    wait(cx, "o menu do álbum", |cx| {
        !menu_labels(cx, app.window).is_empty()
    })
    .await;
    assert_eq!(
        menu_labels(cx, app.window),
        [
            "Play now",
            "Play next",
            "Add to queue",
            "Add to playlist",
            "Add to My Collection",
            "Save for Later",
            "Go to artist",
            "Share",
            "Download",
            "Credits",
        ]
    );
}

/// "Download" no card de um álbum passa a mantê-lo; reaberto, o menu
/// oferece "Remove download", que o larga.
#[gpui_kit::test]
async fn album_card_menu_keeps_and_releases_the_download(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    server.on(
        "GET",
        "/v1/albums/1/tracks",
        ScriptedResponse::json(200, &tracks_page(&[11, 12])),
    );
    let app = start(cx, server).await;
    let state = tempfile::tempdir().expect("diretório temporário");
    let root = state.path().to_path_buf();
    let session = app.session.clone();
    let downloads = cx.update(|cx| {
        crate::shared_library::install(session.clone(), Some(root), cx);
        let settings = cx.new(|_| Settings::default());
        crate::downloads::install(session, settings, cx)
    });
    wait(cx, "os downloads", |cx| {
        downloads.read_with(cx, |downloads, _| downloads.ready())
    })
    .await;
    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
    let album = CollectionRef::new(CollectionKind::Album, "1");

    right_click(cx, app.window, "collection-albums-card-0");
    pick(cx, app.window, "Download").await;
    until_toast(cx, &app, "Download started").await;
    assert!(downloads.read_with(cx, |downloads, _| downloads.keeps(&album)));

    right_click(cx, app.window, "collection-albums-card-0");
    pick(cx, app.window, "Remove download").await;
    until_toast(cx, &app, "Download removed").await;
    assert!(!downloads.read_with(cx, |downloads, _| downloads.keeps(&album)));
}

/// "Add to queue" e "Play next" de um card de álbum enfileiram as faixas
/// do álbum, na ordem do álbum (o "Play next" no começo da fila manual).
#[gpui_kit::test]
async fn album_card_menu_plays_next_and_queues(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    for (album, ids) in [(1, [11, 12]), (2, [21, 22])] {
        server.on(
            "GET",
            &format!("/v1/albums/{album}/tracks"),
            ScriptedResponse::json(200, &tracks_page(&ids)),
        );
    }
    let app = start(cx, server).await;
    open_section(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;

    right_click(cx, app.window, "collection-albums-card-0");
    pick(cx, app.window, "Add to queue").await;
    wait(cx, "o álbum na fila", |cx| queued(cx, &app) == [11, 12]).await;
    until_toast(cx, &app, "2 tracks from Zeta added to queue").await;

    right_click(cx, app.window, "collection-albums-card-1");
    pick(cx, app.window, "Play next").await;
    wait(cx, "o álbum à frente da fila", |cx| {
        queued(cx, &app) == [21, 22, 11, 12]
    })
    .await;
}

/// O menu do artista: rádio, Block/Unblock (o estado volta no rótulo),
/// Follow/Unfollow e o link.
#[gpui_kit::test]
async fn artist_menu_block_toggles(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    server.on(
        "POST",
        &format!("/v1/users/{ADA}/blocks/artists"),
        written(),
    );
    server.on(
        "DELETE",
        &format!("/v1/users/{ADA}/blocks/artists/1"),
        written(),
    );
    let app = start(cx, server).await;
    open_section(cx, &app, "artists").await;
    until_visible(cx, app.window, "collection-artists-card-0").await;

    right_click(cx, app.window, "collection-artists-card-0");
    wait(cx, "o menu do artista", |cx| {
        !menu_labels(cx, app.window).is_empty()
    })
    .await;
    assert_eq!(
        menu_labels(cx, app.window),
        [
            "Bio",
            "Go to artist radio",
            "Block",
            "Credits",
            "Follow",
            "Save for Later",
            "Share"
        ]
    );
    pick(cx, app.window, "Block").await;
    until_sent(cx, &app, "POST", &format!("/v1/users/{ADA}/blocks/artists")).await;

    right_click(cx, app.window, "collection-artists-card-0");
    wait(cx, "o menu com Unblock", |cx| {
        menu_index(cx, app.window, "Unblock").is_some()
    })
    .await;
    assert!(menu_index(cx, app.window, "Block").is_none());
    pick(cx, app.window, "Unblock").await;
    until_sent(
        cx,
        &app,
        "DELETE",
        &format!("/v1/users/{ADA}/blocks/artists/1"),
    )
    .await;
}

/// Uma playlist da conta: o menu dela, com Edit/Delete e sem Follow.
#[gpui_kit::test]
async fn playlist_menu_owned_has_edit_and_delete(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    open_section(cx, &app, "playlists").await;
    until_visible(cx, app.window, &card_title("playlists", 0)).await;

    right_click(cx, app.window, "collection-playlists-card-0");
    wait(cx, "o menu da playlist", |cx| {
        menu_index(cx, app.window, "Delete playlist").is_some()
    })
    .await;
    let labels = menu_labels(cx, app.window);
    for wanted in [
        "Play now",
        "Shuffle",
        "Play next",
        "Add to playlist",
        "Move to folder",
        "Edit playlist",
        "Delete playlist",
        "Share",
        "Download",
    ] {
        assert!(
            labels.iter().any(|label| label == wanted),
            "{wanted}: {labels:?}"
        );
    }
    for hidden in ["Follow", "Unfollow"] {
        assert!(!labels.iter().any(|label| label == hidden), "{hidden}");
    }
}

const FOREIGN: &str = "dddddddd-1111-4222-8333-444444444444";

/// Uma playlist de outra conta (pelo More da página): Follow no lugar de
/// Edit/Delete; seguir escreve na coleção.
#[gpui_kit::test]
async fn playlist_menu_foreign_has_follow(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        &format!("/v1/playlists/{FOREIGN}"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"uuid":"{FOREIGN}","title":"Alheia","numberOfTracks":0,"duration":0,"creator":{{"id":99,"name":"Grace"}}}}"#
            ),
        ),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{FOREIGN}/items"),
        ScriptedResponse::json(200, &page_json(&[])),
    );
    server.on(
        "PUT",
        "/v2/my-collection/playlists/folders/add-favorites",
        written(),
    );
    let app = start(cx, server).await;
    go(cx, &app, Route::Playlist(model::PlaylistId(FOREIGN.into())));
    until_visible(cx, app.window, "playlist-more").await;
    click(cx, app.window, "playlist-more");
    wait(cx, "o menu da playlist", |cx| {
        menu_index(cx, app.window, "Follow").is_some()
    })
    .await;
    let labels = menu_labels(cx, app.window);
    assert_eq!(labels[0], "Refresh");
    for hidden in [
        "Edit playlist",
        "Delete playlist",
        "Make public",
        "Make private",
    ] {
        assert!(!labels.iter().any(|label| label == hidden), "{hidden}");
    }
    for wanted in [
        "Play now",
        "Shuffle",
        "Play next",
        "Add to playlist",
        "Share",
        "Download",
    ] {
        assert!(
            labels.iter().any(|label| label == wanted),
            "{wanted}: {labels:?}"
        );
    }
    pick(cx, app.window, "Follow").await;
    until_sent(
        cx,
        &app,
        "PUT",
        "/v2/my-collection/playlists/folders/add-favorites",
    )
    .await;
}

/// Um mix fora da coleção: o menu o adiciona.
#[gpui_kit::test]
async fn mix_menu_adds_to_collection(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    server.on("PUT", "/v2/favorites/mixes/add", written());
    let app = start(cx, server).await;
    open_section(cx, &app, "mixes").await;
    until_label(cx, app.window, &card_title("mixes", 0), "My Mix 1").await;

    right_click(cx, app.window, "collection-mixes-card-0");
    wait(cx, "o menu do mix", |cx| {
        !menu_labels(cx, app.window).is_empty()
    })
    .await;
    assert_eq!(
        menu_labels(cx, app.window),
        [
            "Play next",
            "Add to playlist",
            "Add to My Collection",
            "Share",
            "Download"
        ]
    );
    pick(cx, app.window, "Add to My Collection").await;
    until_sent(cx, &app, "PUT", "/v2/favorites/mixes/add").await;
}

/// *Bio* e *Credits* do menu do artista abrem a página dele.
#[gpui_kit::test]
async fn artist_menu_bio_and_credits_open_the_artist(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    let app = start(cx, server).await;
    for item in ["Credits", "Bio"] {
        open_section(cx, &app, "artists").await;
        until_visible(cx, app.window, "collection-artists-card-0").await;
        right_click(cx, app.window, "collection-artists-card-0");
        pick(cx, app.window, item).await;
        wait(cx, item, |cx| matches!(route(cx, &app), Route::Artist(_))).await;
    }
}

// ------------------------------------------------- arrastar na sidebar --

fn drag(cx: &mut TestAppContext, window: AnyWindowHandle, from: &str, to: &str) {
    let (from, to) = (from.to_string(), to.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.drag_to(from, to, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Arrastar uma linha sobre outra a reposiciona; a ordem é da conta e volta
/// depois de reabrir o app.
#[gpui_kit::test]
async fn drag_reorders_sidebar_playlists(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    drag(cx, app.window, &row(BRAVO), &row(CHARLIE));
    sidebar_order(cx, app.window, &[BRAVO, CHARLIE, ALPHA]).await;
    assert_eq!(saved(&app, ADA)["sidebar_sort"], "custom");
    assert_eq!(
        saved(&app, ADA)["playlist_order"],
        serde_json::json!([BRAVO, CHARLIE, ALPHA])
    );
    // Para baixo, a arrastada fica depois do alvo.
    drag(cx, app.window, &row(BRAVO), &row(ALPHA));
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    click(cx, app.window, "sidebar-sort");
    wait(cx, "a ordem própria no menu", |cx| {
        menu_index(cx, app.window, "Local custom order").is_some()
    })
    .await;
    pick(cx, app.window, "Name").await;
    sidebar_order(cx, app.window, &[ALPHA, BRAVO, CHARLIE]).await;
    sort_sidebar(cx, &app, "Local custom order").await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    switch_to(cx, &app, GRACE).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;
    assert!(saved(&app, GRACE)["playlist_order"].is_null());

    let (again, _shell) = open_window(cx, &app.session, &app.dirs);
    sidebar_order(cx, again, &[CHARLIE, ALPHA, BRAVO]).await;
}

/// Uma faixa arrastada de uma tabela para a linha de uma playlist entra nela.
#[gpui_kit::test]
async fn drop_track_onto_playlist_adds_it(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/tracks"),
        ScriptedResponse::json(
            200,
            &page_json(&[r#"{"item":{"id":31,"title":"Liked One","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}]}}"#.into()]),
        ),
    );
    let items = format!("/v1/playlists/{ALPHA}/items");
    server.on(
        "GET",
        &items,
        ScriptedResponse::json(200, &page_json(&[])).with_header("ETag", "v-1"),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{ALPHA}"),
        ScriptedResponse::json(200, &playlist_json(ALPHA, "alpha")).with_header("ETag", "v-1"),
    );
    server.on("POST", &items, ScriptedResponse::json(200, "{}"));
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;
    go(cx, &app, Route::LikedSongs);
    until_visible(cx, app.window, "liked-row-0").await;

    drag(cx, app.window, "liked-row-0", &row(ALPHA));
    let post = until_sent(cx, &app, "POST", &items).await;
    let form = String::from_utf8_lossy(&post.body).into_owned();
    assert!(form.contains("trackIds=31"), "{form}");
}

/// Uma playlist solta sobre a linha de uma pasta vai para dentro dela; sobre
/// uma linha solta, sai da pasta.
#[gpui_kit::test]
async fn drop_playlist_onto_folder_moves_it(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    one_folder(&server);
    server.on(
        "PUT",
        &format!("{FOLDERS}/move"),
        ScriptedResponse::json(200, "{}"),
    );
    let app = start(cx, server).await;
    until_label(cx, app.window, "folder-row-f-1-subtitle", "1 item").await;

    drag(cx, app.window, &row(BRAVO), FOLDER_ROW);
    until_label(cx, app.window, "folder-row-f-1-subtitle", "2 items").await;
    let put = until_sent(cx, &app, "PUT", &format!("{FOLDERS}/move")).await;
    assert!(put.path.contains("folderId=f-1"), "{}", put.path);
    assert!(put.path.contains(BRAVO), "{}", put.path);

    drag(cx, app.window, &row(BRAVO), &row(CHARLIE));
    until_label(cx, app.window, "folder-row-f-1-subtitle", "1 item").await;
    wait(cx, "a volta para a raiz", |_| {
        sent(&app.server, "PUT", &format!("{FOLDERS}/move"))
            .iter()
            .any(|put| put.path.contains("folderId=root"))
    })
    .await;
}

// --------------------------------------- cada seção da Coleção com dados --

/// Abre a seção sem rede (aviso), volta a rede e espera os cards: o que
/// falhou offline é relido sozinho.
async fn section_after_reconnect(cx: &mut TestAppContext, app: &App, section: &str) {
    app.session
        .update(cx, |session, cx| session.set_offline_mode(true, cx));
    open_section(cx, app, section).await;
    if section != "playlists" {
        until_visible(cx, app.window, &format!("collection-{section}-offline")).await;
    }
    app.session
        .update(cx, |session, cx| session.set_offline_mode(false, cx));
}

#[gpui_kit::test]
async fn mixes_section_lists_mixes(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    let app = start(cx, server).await;
    section_after_reconnect(cx, &app, "mixes").await;
    until_label(cx, app.window, &card_title("mixes", 0), "My Mix 1").await;
    until_label(cx, app.window, &card_title("mixes", 1), "Get Lucky Radio").await;
}

/// As da conta e as seguidas, juntas.
#[gpui_kit::test]
async fn playlists_section_lists_playlists(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/playlistsAndFavoritePlaylists"),
        ScriptedResponse::json(
            200,
            &page_json(&[
                format!(
                    r#"{{"type":"USER_CREATED","playlist":{}}}"#,
                    playlist_json(ALPHA, "alpha")
                ),
                r#"{"type":"USER_FAVORITE","playlist":{"uuid":"dddddddd-1111-4222-8333-444444444444","title":"Daily Delta","numberOfTracks":9,"creator":{"id":0}}}"#.into(),
            ]),
        ),
    );
    let app = start(cx, server).await;
    section_after_reconnect(cx, &app, "playlists").await;
    for (index, title) in ["Charlie", "alpha", "Bravo", "Daily Delta"]
        .iter()
        .enumerate()
    {
        until_label(cx, app.window, &card_title("playlists", index), title).await;
    }
    assert!(!visible(cx, app.window, &card_title("playlists", 4)));
}

#[gpui_kit::test]
async fn albums_section_lists_albums(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    let app = start(cx, server).await;
    section_after_reconnect(cx, &app, "albums").await;
    until_label(cx, app.window, &card_title("albums", 0), "Zeta").await;
    until_label(cx, app.window, &card_title("albums", 1), "alpha").await;
}

#[gpui_kit::test]
async fn artists_section_lists_artists(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    albums(&server);
    let app = start(cx, server).await;
    section_after_reconnect(cx, &app, "artists").await;
    until_label(cx, app.window, &card_title("artists", 0), "Yara").await;
    until_label(cx, app.window, &card_title("artists", 1), "Abel").await;
}

#[gpui_kit::test]
async fn videos_section_shows_empty_grid(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/videos"),
        ScriptedResponse::json(200, &page_json(&[])),
    );
    let app = start(cx, server).await;
    open_section(cx, &app, "videos").await;
    until_label(
        cx,
        app.window,
        "collection-videos-empty-title",
        "No saved videos",
    )
    .await;
    assert!(visible(cx, app.window, "collection-filter"));
    assert!(visible(cx, app.window, "collection-options"));
}

/// O clique direito na playlist tem o menu completo: Tocar,
/// Aleatório, Tocar em seguida, Adicionar à playlist e Compartilhar,
/// além da pasta (mover) e de fixar.
#[gpui_kit::test]
async fn playlist_row_menu_has_playback_share_folder_and_pin(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    sidebar_order(cx, app.window, &[CHARLIE, ALPHA, BRAVO]).await;

    right_click(cx, app.window, &row(ALPHA));
    wait(cx, "o menu da playlist", |cx| {
        menu_index(cx, app.window, "Pin to top").is_some()
    })
    .await;
    let labels = menu_labels(cx, app.window);
    for wanted in [
        "Play now",
        "Shuffle",
        "Play next",
        "Add to playlist",
        "Share",
        "Move to folder",
        "Pin to top",
    ] {
        assert!(
            labels.iter().any(|label| label == wanted),
            "{wanted}: {labels:?}"
        );
    }
}

/// E2+E6: as curtidas e a seção Músicas da Coleção são a mesma tabela: o
/// filtro digitado num lado reflete no outro.
#[gpui_kit::test]
async fn liked_songs_and_collection_tracks_share_one_table(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    let app = start(cx, server).await;
    let collection_view = app
        .shell
        .read_with(cx, |shell, _| shell.collection_view().clone());
    let liked_view = app
        .shell
        .read_with(cx, |shell, _| shell.liked_songs_view().clone());
    let collection_tracks = collection_view.read_with(cx, |view, _| view.tracks_table().clone());
    let liked_table = liked_view.read_with(cx, |view, _| view.songs_table().clone());
    assert_eq!(
        collection_tracks, liked_table,
        "uma só tabela de músicas nas duas telas"
    );
    collection_tracks.update(cx, |table, cx| table.set_filter("veridis", cx));
    liked_table.read_with(cx, |table, _| {
        assert!(
            table.view_active(),
            "o filtro da coleção reflete nas curtidas"
        );
    });
    liked_table.update(cx, |table, cx| table.set_filter("", cx));
    collection_tracks.read_with(cx, |table, _| {
        assert!(!table.view_active(), "limpar nas curtidas limpa na coleção");
    });
}

/// E2: a seção de músicas lê "Songs" no pill e o filtro casa título,
/// artista e álbum (a mesma lista das curtidas).
#[gpui_kit::test]
async fn collection_songs_section_filters_by_title_artist_album(cx: &mut TestAppContext) {
    let server = local_server();
    accounts(&server);
    mixes(&server);
    albums(&server);
    section_playlists(&server);
    let track = |id: u64, title: &str, artist: &str, album: &str| {
        format!(
            r#"{{"item":{{"id":{id},"title":"{title}","duration":200,"artists":[{{"id":8847,"name":"{artist}"}}],"album":{{"id":1,"title":"{album}"}}}}}}"#
        )
    };
    server.on(
        "GET",
        &format!("/v1/users/{ADA}/favorites/tracks"),
        ScriptedResponse::json(
            200,
            &page_json(&[
                track(1, "One More Time", "Daft Punk", "Discovery"),
                track(2, "Veridis Quo", "Daft Punk", "Discovery"),
                track(3, "Blue Monday", "New Order", "Singles"),
            ]),
        ),
    );
    let app = start(cx, server).await;
    go(cx, &app, Route::Collection);
    // A seção trocou "Tracks" por "Songs" ("Músicas" em pt-BR): o pill e o
    // título pintam o mesmo `CollectionSection::Tracks.label()`.
    until_visible(cx, app.window, "collection-section-tracks").await;
    until_label(cx, app.window, "collection-title", "Songs").await;
    until_visible(cx, app.window, "liked-row-2").await;
    let table = app
        .shell
        .read_with(cx, |shell, _| shell.collection_view().clone())
        .read_with(cx, |view, _| view.tracks_table().clone());
    // O filtro casa o artista.
    table.update(cx, |table, cx| table.set_filter("new order", cx));
    until_visible(cx, app.window, "liked-row-0").await;
    assert!(
        !visible(cx, app.window, "liked-row-1"),
        "só a do New Order fica"
    );
    // O filtro casa o álbum.
    table.update(cx, |table, cx| table.set_filter("discovery", cx));
    until_visible(cx, app.window, "liked-row-1").await;
    assert!(
        !visible(cx, app.window, "liked-row-2"),
        "só as do Discovery ficam"
    );
    // O filtro casa o título; limpar volta tudo.
    table.update(cx, |table, cx| table.set_filter("veridis", cx));
    until_visible(cx, app.window, "liked-row-0").await;
    assert!(
        !visible(cx, app.window, "liked-row-1"),
        "só a Veridis Quo fica"
    );
    table.update(cx, |table, cx| table.set_filter("", cx));
    until_visible(cx, app.window, "liked-row-2").await;
}
