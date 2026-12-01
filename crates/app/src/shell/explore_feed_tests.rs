//! O Explore, o Feed e o badge de não lidos, de ponta a ponta numa janela
//! real. A rede é só contra o servidor HTTP local do `tidal`.

use desktop_platform::paths::AppDirs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Role, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use tidalgpui_model as model;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::account_cache::{AccountCache, FeedSnapshot};
use crate::router::Route;
use crate::session::Session;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::Shell;

const ACCOUNT: &str = "12345678";
const ACTIVITIES: &str = "/v2/feed/activities";
const SEEN: &str = "/v2/feed/activities/seen";

/// O servidor com a conta e a Home vazia.
fn account_server() -> TestServer {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(200, r#"{"page":{"cursor":null},"items":[]}"#),
    );
    server
}

/// Três atividades (um single, um álbum e um mix), desta semana, da
/// passada e de 2001; as duas primeiras sem ver quando `unseen`.
fn activities(unseen: bool) -> String {
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date();
    let last_week = today
        .checked_sub(jiff::Span::new().days(7))
        .expect("semana passada");
    let (seen, count) = if unseen { (false, 2) } else { (true, 0) };
    format!(
        r#"{{"activities":[
            {{"followableActivity":{{"occurredAt":"{today}T00:00:00.000Z",
                "album":{{"id":501,"title":"Mad","type":"SINGLE","explicit":true,
                    "artists":[{{"id":9,"name":"Pip Millett"}}]}}}},"seen":{seen}}},
            {{"followableActivity":{{"occurredAt":"{last_week}T00:00:00.000Z",
                "album":{{"id":502,"title":"Longo","type":"ALBUM",
                    "artists":[{{"id":9,"name":"Pip Millett"}}]}}}},"seen":{seen}}},
            {{"followableActivity":{{"occurredAt":"2001-01-01T00:00:00.000Z",
                "historyMix":{{"id":"mix-0001","title":"January 2001","subTitle":"Pip Millett and more"}}}},"seen":true}}
        ],"stats":{{"totalNotSeenActivities":{count}}}}}"#
    )
}

fn open(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
    dirs: &AppDirs,
) -> (AnyWindowHandle, Entity<Shell>) {
    let player = test_player(cx, session);
    open_shell_with(
        cx,
        session.clone(),
        player,
        Settings::default(),
        dirs.clone(),
        (1300., 900.),
    )
}

/// Outra janela sobre os mesmos diretórios (o app aberto de novo).
fn reopen(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
    dirs: &AppDirs,
) -> (AnyWindowHandle, Entity<Shell>) {
    let player = test_player(cx, session);
    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
    let (session, dirs) = (session.clone(), dirs.clone());
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(1300.), px(900.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
    })
}

fn shows(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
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
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

/// Se o elemento `id` está desligado.
fn disabled(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<bool> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.disabled())
    })
    .unwrap()
}

/// Espera (tempo real) a condição.
async fn wait(
    cx: &mut TestAppContext,
    what: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    for _ in 0..800 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("não chegou: {what}");
}

async fn until_shows(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    wait(cx, id, |cx| shows(cx, window, id)).await;
}

async fn until_gone(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    wait(cx, &format!("sumir {id}"), |cx| !shows(cx, window, id)).await;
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

fn current(cx: &mut TestAppContext, shell: &Entity<Shell>) -> Route {
    shell.read_with(cx, |shell, cx| shell.router().read(cx).current().clone())
}

fn go(cx: &mut TestAppContext, shell: &Entity<Shell>, route: Route) {
    shell.update(cx, |shell, cx| {
        shell
            .router()
            .clone()
            .update(cx, |router, cx| router.open(route, cx));
    });
    cx.run_until_parked();
}

fn feed_reads(server: &TestServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path.starts_with(ACTIVITIES))
        .count()
}

fn puts(server: &TestServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.method == "PUT" && request.path.starts_with(SEEN))
        .count()
}

fn explore_json() -> String {
    let tracks: Vec<String> = (1..=6)
        .map(|id| format!(r#"{{"id":{id},"title":"Faixa {id}","duration":200}}"#))
        .collect();
    format!(
        r#"{{"title":"Explore","rows":[
            {{"modules":[{{"type":"PAGE_LINKS_CLOUD","title":"Genres","pagedList":{{"items":[
                {{"title":"Hip-Hop","apiPath":"pages/genre_hip_hop"}},
                {{"title":"Pop","apiPath":"pages/genre_pop"}}]}}}}]}},
            {{"modules":[{{"type":"PAGE_LINKS","title":"","pagedList":{{"items":[
                {{"title":"New","icon":"new","apiPath":"pages/new"}},
                {{"title":"Top","apiPath":"pages/top"}}]}}}}]}},
            {{"modules":[{{"type":"ALBUM_LIST","title":"New albums",
                "showMore":{{"apiPath":"pages/data/new-albums"}},
                "pagedList":{{"items":[{{"id":501,"title":"Mad"}}]}}}}]}},
            {{"modules":[{{"type":"TRACK_LIST","title":"Top tracks",
                "showMore":{{"apiPath":"pages/data/top-tracks"}},
                "pagedList":{{"items":[{}]}}}}]}}
        ]}}"#,
        tracks.join(",")
    )
}

/// A sidebar abre o Explore, que desenha as pílulas, os links com ícone, a
/// fileira de cards e a tabela de cinco faixas; uma pílula abre a página
/// dela.
#[gpui_kit::test]
async fn explore_renders_sections(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(200, &explore_json()),
    );
    server.on(
        "GET",
        "/v1/pages/genre_hip_hop",
        ScriptedResponse::json(
            200,
            r#"{"rows":[{"modules":[{"type":"ALBUM_LIST","title":"Hip-Hop albums",
                "pagedList":{"items":[{"id":601,"title":"Gênero"}]}}]}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);

    until_shows(cx, window, "nav-explore").await;
    click(cx, window, "nav-explore");
    assert_eq!(current(cx, &shell), Route::Explore);
    until_shows(cx, window, "explore-pill-0-0").await;

    assert!(shows(cx, window, "explore-page"));
    assert_eq!(
        label(cx, window, "explore-title").as_deref(),
        Some("Explore")
    );
    assert_eq!(
        label(cx, window, "explore-pill-0-1").as_deref(),
        Some("Pop")
    );
    assert_eq!(
        label(cx, window, "explore-link-1-0").as_deref(),
        Some("New")
    );
    assert!(shows(cx, window, "explore-link-1-1"));
    assert!(shows(cx, window, "explore-shelf-2-new-albums"));
    assert!(shows(cx, window, "card-new-albums-0"));
    assert!(shows(cx, window, "explore-tracks-header-3"));
    assert!(shows(cx, window, "explore-tracks-0-row-4"));
    assert!(
        !shows(cx, window, "explore-tracks-0-row-5"),
        "cinco linhas antes do View all"
    );

    click(cx, window, "explore-pill-0-0");
    assert_eq!(
        current(cx, &shell),
        Route::Shelf {
            title: "Hip-Hop".into(),
            path: "pages/genre_hip_hop".into(),
        }
    );
    until_shows(cx, window, "card-hip-hop-albums-0").await;
}

/// A fileira de pílulas que passa da coluna ganha a seta de avançar; ela
/// pagina a fileira e a de voltar aparece.
#[gpui_kit::test]
async fn explore_pills_page_when_they_overflow(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let pills: Vec<String> = (0..30)
        .map(|at| format!(r#"{{"title":"Genre {at}","apiPath":"pages/genre_{at}"}}"#))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"PAGE_LINKS_CLOUD","title":"Genres",
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                pills.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    until_shows(cx, window, "explore-pills-0-next").await;
    until_shows(cx, window, "explore-pills-0-previous").await;
    assert_eq!(
        disabled(cx, window, "explore-pills-0-previous"),
        Some(true),
        "sem para onde voltar"
    );
    click(cx, window, "explore-pills-0-next");
    assert_eq!(
        current(cx, &shell),
        Route::Explore,
        "a pílula sob a seta não abre"
    );
    until_shows(cx, window, "explore-pills-0-previous").await;
    assert_eq!(
        label(cx, window, "explore-pills-0-previous").as_deref(),
        Some("Previous")
    );
}

/// A borda esquerda do elemento `id`.
fn left(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        f32::from(window.find(id).bounds().left())
    })
    .unwrap()
}

/// A fileira de cards que passa da coluna pagina pelas setas, sem barra de
/// rolagem, e a roda vertical sobre ela não a move de lado (simulada com um
/// `ScrollEvent` de delta só vertical despachado na janela).
#[gpui_kit::test]
async fn shelf_arrows_page_without_wheel_steal(cx: &mut TestAppContext) {
    use gpui_kit::{InputEvent, ScrollDelta, ScrollEvent};
    cx.executor().allow_parking();
    let server = account_server();
    let albums: Vec<String> = (0..30)
        .map(|at| format!(r#"{{"id":{},"title":"Album {at}"}}"#, 700 + at))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"ALBUM_LIST","title":"Wide",
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                albums.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    let row = "explore-shelf-cards-0-wide";
    let previous = format!("{row}-previous");
    until_shows(cx, window, &format!("{row}-next")).await;
    until_shows(cx, window, &previous).await;
    assert_eq!(
        disabled(cx, window, &previous),
        Some(true),
        "sem para onde voltar"
    );
    let start = left(cx, window, "card-wide-0");
    let at = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(row.to_string()).bounds().center()
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        let event = ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
            ..Default::default()
        };
        window.dispatch_event(event.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        left(cx, window, "card-wide-0"),
        start,
        "a roda vertical não rola a fileira de lado"
    );

    click(cx, window, &format!("{row}-next"));
    until_shows(cx, window, &format!("{row}-previous")).await;
    assert!(left(cx, window, "card-wide-0") < start, "a seta pagina");
}

/// O badge conta o que a conta não viu, abrir o Feed o zera (e avisa o
/// TIDAL), e o "visto" fica guardado.
#[gpui_kit::test]
async fn feed_badge_clears_on_open(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    // A consulta do badge e a primeira leitura da página; depois o TIDAL
    // já sabe que a conta viu.
    for unseen in [true, true, false] {
        server.on(
            "GET",
            ACTIVITIES,
            ScriptedResponse::json(200, &activities(unseen)),
        );
    }
    server.on("PUT", SEEN, ScriptedResponse::json(200, "{}"));
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);

    until_shows(cx, window, "nav-feed-count").await;
    assert_eq!(label(cx, window, "nav-feed-count").as_deref(), Some("2"));
    assert_eq!(puts(&server), 0, "fora do Feed nada foi visto");

    click(cx, window, "nav-feed");
    assert_eq!(current(cx, &shell), Route::Feed);
    until_gone(cx, window, "nav-feed-count").await;
    until_shows(cx, window, "feed-row-0").await;
    wait(cx, "o PUT", |_| puts(&server) == 1).await;

    // As marcas ficam durante a visita.
    assert!(shows(cx, window, "feed-row-0-unseen"));
    assert!(shows(cx, window, "feed-row-1-unseen"));
    assert!(!shows(cx, window, "feed-row-2-unseen"));
    assert!(shows(cx, window, "feed-row-0-explicit"));
    assert_eq!(label(cx, window, "feed-title").as_deref(), Some("Feed"));
    for (id, expected) in [
        ("feed-group-0", "This week"),
        ("feed-group-1", "Last week"),
        ("feed-group-3", "Older"),
        ("feed-row-0", "Mad, Single by Pip Millett"),
        ("feed-row-1", "Longo, Album · Pip Millett"),
        ("feed-row-2", "January 2001, Pip Millett and more"),
    ] {
        assert_eq!(label(cx, window, id).as_deref(), Some(expected), "{id}");
    }
    wait(cx, "o visto no disco", |_| {
        AccountCache::new(&dirs, ACCOUNT)
            .load_feed()
            .is_some_and(|saved| saved.feed.unseen == 0 && !saved.owes_seen)
    })
    .await;

    go(cx, &shell, Route::Home);
    assert!(!shows(cx, window, "nav-feed-count"));
    go(cx, &shell, Route::Feed);
    until_gone(cx, window, "feed-row-0-unseen").await;
    assert_eq!(puts(&server), 1, "nada novo: um PUT só");

    click(cx, window, "feed-row-1");
    assert_eq!(current(cx, &shell), Route::Album(model::AlbumId(502)));
}

/// Sem rede, o Feed mostra o que foi lido por último, já como lido; sem
/// nada guardado, o aviso de offline.
#[gpui_kit::test]
async fn feed_offline_shows_last_read(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    server.on(
        "GET",
        ACTIVITIES,
        ScriptedResponse::json(200, &activities(true)),
    );
    server.on("PUT", SEEN, ScriptedResponse::json(200, "{}"));
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Feed);
    until_shows(cx, window, "feed-row-2").await;
    wait(cx, "o Feed no disco", |_| {
        AccountCache::new(&dirs, ACCOUNT)
            .load_feed()
            .is_some_and(|saved| saved.feed.entries.len() == 3 && saved.feed.unseen == 0)
    })
    .await;

    let server = account_server();
    let session = signed_in_session(cx, &server).await;
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    let (window, shell) = reopen(cx, &session, &dirs);
    go(cx, &shell, Route::Feed);
    until_shows(cx, window, "feed-row-2").await;
    assert_eq!(
        label(cx, window, "feed-row-0").as_deref(),
        Some("Mad, Single by Pip Millett")
    );
    assert!(!shows(cx, window, "feed-row-0-unseen"), "já foi lido");
    assert!(!shows(cx, window, "nav-feed-count"));
    assert!(!shows(cx, window, "feed-offline"));
    assert_eq!(feed_reads(&server), 0, "offline não pede nada");

    let (_empty, empty_dirs) = test_dirs();
    let (window, shell) = reopen(cx, &session, &empty_dirs);
    go(cx, &shell, Route::Feed);
    until_shows(cx, window, "feed-offline").await;
    assert!(!shows(cx, window, "feed-row-0"));
}

/// O badge guardado aparece sem rede; abrir o Feed o zera e o aviso ao
/// TIDAL fica devendo até a rede voltar.
#[gpui_kit::test]
async fn feed_seen_offline_is_told_when_back_online(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    server.on("PUT", SEEN, ScriptedResponse::json(200, "{}"));
    let (_dir, dirs) = test_dirs();
    // O que um processo anterior deixou: as linhas lidas e dois por ver.
    let saved = FeedSnapshot {
        feed: model::Feed {
            entries: vec![model::FeedEntry {
                item: model::FeedItem::Mix(model::Mix {
                    id: model::MixId("mix-0001".into()),
                    title: "Guardado".into(),
                    subtitle: None,
                    image_url: None,
                    mix_type: None,
                    title_color: None,
                }),
                date: "2001-01-01".into(),
                seen: false,
            }],
            unseen: 2,
        },
        loaded: true,
        owes_seen: false,
    };
    crate::runtime::runtime().block_on(AccountCache::new(&dirs, ACCOUNT).save_feed(&saved));

    let session = signed_in_session(cx, &server).await;
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    let (window, shell) = open(cx, &session, &dirs);
    until_shows(cx, window, "nav-feed-count").await;
    go(cx, &shell, Route::Feed);
    until_gone(cx, window, "nav-feed-count").await;
    until_shows(cx, window, "feed-row-0").await;
    wait(cx, "a dívida no disco", |_| {
        AccountCache::new(&dirs, ACCOUNT)
            .load_feed()
            .is_some_and(|saved| saved.owes_seen && saved.feed.unseen == 0)
    })
    .await;
    assert_eq!(puts(&server), 0);

    session.update(cx, |session, cx| session.set_offline_mode(false, cx));
    wait(cx, "o PUT devido", |_| puts(&server) == 1).await;
    wait(cx, "a dívida paga", |_| {
        AccountCache::new(&dirs, ACCOUNT)
            .load_feed()
            .is_some_and(|saved| !saved.owes_seen)
    })
    .await;
}

/// `card_columns`: quantas colunas cabem e a largura de cada card (T20).
#[test]
fn card_columns_sizes_five_widths() {
    use super::pages::cards::card_columns;
    for (width, columns, card) in [
        (1500.0, 8, 173.5),
        (1085.0, 5, 204.2),
        (1000.0, 5, 187.2),
        (330.0, 1, 330.0),
        (200.0, 1, 200.0),
    ] {
        let (got_columns, got_card) = card_columns(width);
        assert_eq!(got_columns, columns, "colunas a {width}");
        assert!((got_card - card).abs() < 0.05, "card a {width}: {got_card}");
    }
}

/// Três cards numa janela larga mostram as setas desligadas e escondem o
/// "Ver tudo" (só quando a fileira passa da coluna).
#[gpui_kit::test]
async fn shelf_fits_disables_arrows_and_hides_view_all(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let albums: Vec<String> = (0..3)
        .map(|at| format!(r#"{{"id":{},"title":"Album {at}"}}"#, 700 + at))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"ALBUM_LIST","title":"Trio",
                    "showMore":{{"apiPath":"pages/data/trio"}},
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                albums.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    until_shows(cx, window, "card-trio-0").await;
    // A fileira cabe: as setas aparecem desligadas e o "Ver tudo" some,
    // mesmo com `more`.
    cx.run_until_parked();
    for id in [
        "explore-shelf-cards-0-trio-next",
        "explore-shelf-cards-0-trio-previous",
    ] {
        until_shows(cx, window, id).await;
        assert_eq!(
            disabled(cx, window, id),
            Some(true),
            "{id} sem passar da coluna"
        );
    }
    assert!(
        !shows(cx, window, "view-all-0-trio"),
        "sem 'Ver tudo' sem passar da coluna"
    );
    assert!(shows(cx, window, "explore-shelf-0-trio"));
    assert!(shows(cx, window, "card-trio-2"));
}

/// A tecla para a janela (`tab` anda o foco, `enter` ativa).
fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// O papel de acessibilidade do elemento `id`.
fn role_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<Role> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.role())
    })
    .unwrap()
}

/// Se o elemento `id` está com o foco (`None` sem vínculo de foco).
fn is_focused(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<bool> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.focused())
    })
    .unwrap()
}

/// Tab até a seta `id` ter o foco (ela é um botão: Tab alcança).
fn focus_until(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    for _ in 0..80 {
        if is_focused(cx, window, id) == Some(true) {
            return;
        }
        press(cx, window, "tab");
    }
    panic!("Tab não alcançou {id}");
}

/// A largura que o card `id` mede na tela.
fn card_width(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        f32::from(window.find(id).bounds().size.width)
    })
    .unwrap()
}

/// A borda direita do elemento `id` na tela.
fn right(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find(id).bounds();
        f32::from(bounds.right())
    })
    .unwrap()
}

/// O topo do elemento `id` na tela.
fn top(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        f32::from(window.find(id).bounds().top())
    })
    .unwrap()
}

/// Os cards da fileira medem o que `card_columns` manda para a largura
/// medida da fileira — e enchem as colunas dela (T20 ligado no layout).
#[gpui_kit::test]
async fn shelf_cards_fit_measured_columns(cx: &mut TestAppContext) {
    use super::pages::cards::card_columns;
    cx.executor().allow_parking();
    let server = account_server();
    let albums: Vec<String> = (0..8)
        .map(|at| format!(r#"{{"id":{},"title":"Album {at}"}}"#, 700 + at))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"ALBUM_LIST","title":"Wide",
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                albums.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    let row = "explore-shelf-cards-0-wide";
    until_shows(cx, window, "card-wide-0").await;
    // A largura ajustada converge depois do primeiro layout medido.
    wait(cx, "a largura ajustada", |cx| {
        let measured = right(cx, window, row) - left(cx, window, row);
        (card_width(cx, window, "card-wide-0") - card_columns(measured).1).abs() < 1.0
    })
    .await;

    let row_width = right(cx, window, row) - left(cx, window, row);
    let (columns, card) = card_columns(row_width);
    for at in 0..8 {
        let got = card_width(cx, window, &format!("card-wide-{at}"));
        assert!(
            (got - card).abs() < 1.0,
            "card {at} mede {got}, esperado {card} (fileira de {row_width})"
        );
    }
    let edge = right(cx, window, row);
    let fitting = (0..8)
        .filter(|at| right(cx, window, &format!("card-wide-{at}")) <= edge + 1.0)
        .count();
    assert_eq!(
        fitting, columns,
        "{fitting} cards inteiros na fileira de {row_width}, esperado {columns}"
    );
}

/// As setas da fileira são botões: têm papel e nome, Tab alcança e Enter
/// pagina (a roda continua sem roubar).
#[gpui_kit::test]
async fn shelf_arrows_are_keyboard_buttons(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let albums: Vec<String> = (0..30)
        .map(|at| format!(r#"{{"id":{},"title":"Album {at}"}}"#, 700 + at))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"ALBUM_LIST","title":"Wide",
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                albums.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    let row = "explore-shelf-cards-0-wide";
    let (next, previous) = (format!("{row}-next"), format!("{row}-previous"));
    until_shows(cx, window, &next).await;
    assert_eq!(role_of(cx, window, &next), Some(Role::Button));
    assert_eq!(label(cx, window, &next).as_deref(), Some("Next"));

    focus_until(cx, window, &next);
    let start = left(cx, window, "card-wide-0");
    press(cx, window, "enter");
    until_shows(cx, window, &previous).await;
    assert!(
        left(cx, window, "card-wide-0") < start,
        "o Enter na seta pagina a fileira"
    );
    assert_eq!(role_of(cx, window, &previous), Some(Role::Button));
    assert_eq!(label(cx, window, &previous).as_deref(), Some("Previous"));
}

/// As setas das pílulas são botões: têm papel e nome, Tab alcança e Enter
/// pagina sem abrir a pílula debaixo.
#[gpui_kit::test]
async fn pill_arrows_are_keyboard_buttons(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let pills: Vec<String> = (0..30)
        .map(|at| format!(r#"{{"title":"Genre {at}","apiPath":"pages/genre_{at}"}}"#))
        .collect();
    server.on(
        "GET",
        "/v1/pages/explore",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"PAGE_LINKS_CLOUD","title":"Genres",
                    "pagedList":{{"items":[{}]}}}}]}}]}}"#,
                pills.join(",")
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);
    go(cx, &shell, Route::Explore);

    let (next, previous) = (
        "explore-pills-0-next".to_string(),
        "explore-pills-0-previous".to_string(),
    );
    until_shows(cx, window, &next).await;
    assert_eq!(role_of(cx, window, &next), Some(Role::Button));
    assert_eq!(label(cx, window, &next).as_deref(), Some("Next"));

    focus_until(cx, window, &next);
    press(cx, window, "enter");
    until_shows(cx, window, &previous).await;
    assert_eq!(label(cx, window, &previous).as_deref(), Some("Previous"));
    assert_eq!(
        current(cx, &shell),
        Route::Explore,
        "o Enter na seta não abre a pílula"
    );
}

/// `compact_columns`: 3→2→1 colunas — 1085 px dão 3 por coluna, 500 px
/// dão 1 (T25).
#[test]
fn compact_columns_follow_the_width() {
    use super::pages::cards::compact_columns;
    assert_eq!(compact_columns(1085.0), 3, "3 colunas a 1085");
    assert_eq!(compact_columns(700.0), 2, "2 colunas a 700");
    assert_eq!(compact_columns(500.0), 1, "1 coluna a 500");
}

/// Uma faixa mínima do feed v2 para a grade compacta (álbum com capa e
/// artista, como o TIDAL manda).
fn compact_track(id: u64) -> String {
    format!(
        r#"{{"type":"TRACK","data":{{"id":{id},"title":"Song {id}","duration":200,
            "artists":[{{"id":9,"name":"Singer"}}],
            "album":{{"id":7,"title":"Album 7","cover":"bbbbbbbb-0000-4000-8000-000000000007"}}}}}}"#
    )
}

/// O feed da Home com a grade compacta de 9 faixas e o "Ver todos".
fn compact_feed_json() -> String {
    let tracks: Vec<String> = (1..=9).map(compact_track).collect();
    format!(
        r#"{{"page":{{"cursor":null}},"items":[{{"type":"COMPACT_GRID_CARD",
            "title":"Recently played","moduleId":"recent","viewAll":"home/pages/recent",
            "items":[{}]}}]}}"#,
        tracks.join(",")
    )
}

/// A Home com o feed dado (a conta e o feed vazio, como `account_server`).
fn home_server(feed: &str) -> TestServer {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(200, feed),
    );
    server
}

/// A grade compacta da Home: 9 faixas em 3 colunas preenchidas por coluna
/// — a posição desce e a coluna anda (T25).
#[gpui_kit::test]
async fn home_compact_grid_fills_down_each_column(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = home_server(&compact_feed_json());
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open(cx, &session, &dirs);

    until_shows(cx, window, "home-compact-song-0-8").await;
    // A largura medida converge para 3 colunas: a posição 3 abre a coluna
    // do lado, na altura da 0.
    wait(cx, "as 3 colunas", |cx| {
        left(cx, window, "home-compact-song-0-3") - left(cx, window, "home-compact-song-0-0")
            > 100.0
            && (top(cx, window, "home-compact-song-0-3") - top(cx, window, "home-compact-song-0-0"))
                .abs()
                < 1.0
    })
    .await;
    // Coluna 0: 0, 1 e 2 empilhadas na mesma esquerda; fileira 0: 0, 3 e 6
    // lado a lado no mesmo topo.
    for (below, above) in [
        ("home-compact-song-0-1", "home-compact-song-0-0"),
        ("home-compact-song-0-2", "home-compact-song-0-1"),
    ] {
        assert!(
            (left(cx, window, below) - left(cx, window, above)).abs() < 1.0,
            "{below} e {above} na mesma coluna"
        );
        assert!(
            top(cx, window, below) - top(cx, window, above) > 70.0,
            "{below} abaixo de {above}"
        );
    }
    for id in [
        "home-compact-song-0-0",
        "home-compact-song-0-3",
        "home-compact-song-0-6",
    ] {
        assert!(
            (top(cx, window, id) - top(cx, window, "home-compact-song-0-0")).abs() < 1.0,
            "{id} na fileira 0"
        );
    }
    assert!(
        left(cx, window, "home-compact-song-0-6") - left(cx, window, "home-compact-song-0-3")
            > 100.0,
        "3 colunas lado a lado"
    );
    // Cada faixa tem o `…` e a seção tem o cabeçalho e o "Ver todos".
    assert!(shows(cx, window, "home-shelf-0-recently-played"));
    assert!(shows(cx, window, "home-compact-song-0-0-menu-button"));
    assert!(shows(cx, window, "view-all-0-recently-played"));
}

/// O feed da Home com dois "Porque…": um com a capa do disco ouvido, um
/// sem (a fixture do outro teste não traz capa).
fn because_feed_json() -> String {
    format!(
        r#"{{"page":{{"cursor":null}},"items":[
            {{"type":"HORIZONTAL_LIST_WITH_CONTEXT","title":"Because you liked",
              "moduleId":"because",
              "header":{{"type":"ALBUM","data":{{"id":1000002,"title":"Sample Record",
                "cover":"aaaa1111-2222-3333-4444-555566667770"}}}},
              "items":[{}]}},
            {{"type":"HORIZONTAL_LIST_WITH_CONTEXT","title":"Because you listened",
              "moduleId":"because2",
              "header":{{"type":"ALBUM","data":{{"id":1000004,"title":"Bare Record"}}}},
              "items":[{}]}}]}}"#,
        compact_track(1),
        compact_track(2),
    )
}

/// O "Porque você ouviu/gostou" com capa: kicker + título do disco + capa;
/// sem capa, só o texto (T26).
#[gpui_kit::test]
async fn home_because_header_shows_kicker_title_and_cover(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = home_server(&because_feed_json());
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open(cx, &session, &dirs);

    until_shows(cx, window, "home-shelf-0-because-you-liked-title").await;
    assert_eq!(
        label(cx, window, "home-shelf-0-because-you-liked-kicker").as_deref(),
        Some("Because you liked"),
        "o título do módulo vira o kicker"
    );
    assert_eq!(
        label(cx, window, "home-shelf-0-because-you-liked-title").as_deref(),
        Some("Sample Record"),
        "o disco ouvido vira o título"
    );
    assert!(
        shows(cx, window, "home-shelf-0-because-you-liked-cover"),
        "a capa do disco ouvido"
    );
    // Sem capa: o título sai, a capa não.
    until_shows(cx, window, "home-shelf-1-because-you-listened-title").await;
    assert_eq!(
        label(cx, window, "home-shelf-1-because-you-listened-title").as_deref(),
        Some("Bare Record")
    );
    assert!(
        !shows(cx, window, "home-shelf-1-because-you-listened-cover"),
        "sem capa, só o texto"
    );
}

/// `promo_columns`: 1300 px dão 4 colunas de ~300, 700 px dão 2 e 500 px
/// dá 1 (T28: colunas fluidas de ~300, como o TidalFast).
#[test]
fn promo_columns_follow_the_width() {
    use super::pages::cards::{promo_columns, promo_image_height};
    assert_eq!(promo_columns(1300.0), 4, "4 colunas a 1300");
    assert_eq!(promo_columns(700.0), 2, "2 colunas a 700");
    assert_eq!(promo_columns(500.0), 1, "1 coluna a 500");
    assert_eq!(promo_columns(100.0), 1, "1 coluna no estreito");
    // A imagem do destaque é sempre 550:400, em 3 larguras.
    assert_eq!(promo_image_height(550.0), 400.0);
    assert_eq!(promo_image_height(350.9), 255.0);
    assert_eq!(promo_image_height(287.2), 209.0);
}

/// Os 5 atalhos do feed mais o tile "Minhas músicas", que abre as
/// curtidas (T27).
fn shortcuts_feed_json() -> String {
    let tiles: Vec<String> = (1..=5)
        .map(|n| {
            format!(
                r#"{{"type":"PLAYLIST","data":{{"uuid":"bbbbbbbb-0000-4000-8000-0000000000{n:02}","title":"Pick {n}","squareImage":"cccc1111-2222-3333-4444-5555666677{n:02}"}}}}"#
            )
        })
        .collect();
    format!(
        r#"{{"page":{{"cursor":null}},"items":[{{"type":"SHORTCUT_LIST","title":"Shortcuts","items":[{}]}}]}}"#,
        tiles.join(",")
    )
}

/// Os atalhos da Home: 6 tiles e o último abre `Route::LikedSongs` (T27).
#[gpui_kit::test]
async fn home_shortcuts_end_with_liked_tile(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = home_server(&shortcuts_feed_json());
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open(cx, &session, &dirs);

    for n in 0..6 {
        until_shows(cx, window, &format!("shortcut-tile-{n}")).await;
    }
    assert!(
        !shows(cx, window, "shortcut-tile-6"),
        "6 tiles: os 5 atalhos + Minhas músicas"
    );
    click(cx, window, "shortcut-tile-5");
    assert_eq!(
        current(cx, &shell),
        Route::LikedSongs,
        "o último tile abre as curtidas"
    );
}

/// Um módulo de destaques do feed v2 (kicker, título, texto, imagem
/// 550:400 e o destino).
fn magazine_feed_json() -> String {
    r#"{"page":{"cursor":null},"items":[{"type":"HORIZONTAL_LIST","title":"Featured",
        "items":[
            {"type":"MAGAZINE","data":{"header":"Fresh picks","shortHeader":"Fresh",
                "shortSubHeader":"New sounds this week",
                "imageId":"11111111-2222-3333-4444-555555555555",
                "artifactId":"pages/featured","type":"PAGE"}},
            {"type":"MAGAZINE","data":{"header":"Read this",
                "shortHeader":"Inside the new record","shortSubHeader":"",
                "imageId":"11111111-2222-3333-4444-555555555556",
                "artifactId":"https://tidal.com/magazine","type":"EXTURL"}}]}]}"#
        .into()
}

/// Os destaques da Home: kicker, título (≤2) e texto (≤2) sob a imagem
/// 550:400 (T28).
#[gpui_kit::test]
async fn home_promo_cards_keep_550_by_400(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = home_server(&magazine_feed_json());
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open(cx, &session, &dirs);

    until_shows(cx, window, "home-promo-0-0").await;
    assert_eq!(
        label(cx, window, "home-promo-0-0-kicker").as_deref(),
        Some("FRESH PICKS"),
        "o kicker em maiúsculas, como o TIDAL"
    );
    assert_eq!(
        label(cx, window, "home-promo-0-0-title").as_deref(),
        Some("Fresh"),
        "o título curto"
    );
    assert_eq!(
        label(cx, window, "home-promo-0-0-text").as_deref(),
        Some("New sounds this week"),
        "a linha de texto"
    );
    // A imagem mede 550:400 na largura do card.
    let (card_w, _) = size_of(cx, window, "home-promo-0-0");
    let (image_w, image_h) = size_of(cx, window, "home-promo-0-0-image");
    assert!(
        (image_w - card_w).abs() < 1.0,
        "a imagem enche o card: {image_w} contra {card_w}"
    );
    let ratio = image_h / card_w;
    assert!(
        (ratio - 400.0 / 550.0).abs() < 0.02,
        "proporção 550:400, deu {ratio}"
    );
    // Sem texto: título e kicker saem, a linha de texto não.
    until_shows(cx, window, "home-promo-0-1").await;
    assert_eq!(
        label(cx, window, "home-promo-0-1-kicker").as_deref(),
        Some("READ THIS")
    );
    assert!(
        !shows(cx, window, "home-promo-0-1-text"),
        "sem texto, sem a linha"
    );
}

/// A largura e a altura do elemento `id` na tela.
fn size_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> (f32, f32) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find(id).bounds();
        (f32::from(bounds.size.width), f32::from(bounds.size.height))
    })
    .unwrap()
}
