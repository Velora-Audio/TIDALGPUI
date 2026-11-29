//! O My Activity de ponta a ponta numa janela real: os números deste
//! computador (a biblioteca da conta) e os artistas do mês no TIDAL. A rede
//! é só contra o servidor HTTP local do `tidal`.

use desktop_platform::paths::AppDirs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use tidalgpui_library::{LibraryHandle, ListenSource, NewListen};
use tidalgpui_model as model;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::router::Route;
use crate::session::Session;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shared_library;
use crate::shell::Shell;

const TIMELINE: &str = "/v2/my-activity/timeline";
const TOP_ARTISTS: &str = "/v2/my-activity/top-artists";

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

fn today() -> Date {
    Timestamp::now()
        .to_zoned_datetime(TimeZone::system())
        .date()
}

/// O mês de hoje e o anterior.
fn months() -> ((i16, i8), (i16, i8)) {
    let today = today();
    let before = today.first_of_month().yesterday().expect("mês passado");
    (
        (today.year(), today.month()),
        (before.year(), before.month()),
    )
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn month_name(month: i8) -> &'static str {
    MONTH_NAMES[month as usize - 1]
}

/// A linha do tempo (este mês e o anterior), o mês corrente (dois líderes)
/// e o anterior (um só), nesta ordem de pedido.
fn script_tidal(server: &TestServer) {
    let ((year, month), (last_year, last_month)) = months();
    server.on(
        "GET",
        TIMELINE,
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"timeline":[{{"year":{year},"month":{month}}},
                    {{"year":{last_year},"month":{last_month}}}]}}"#
            ),
        ),
    );
    server.on(
        "GET",
        TOP_ARTISTS,
        ScriptedResponse::json(
            200,
            r#"{"activity":{"totalNrOfDaysLeft":17},
                "artists":[
                    {"artist":{"id":1,"name":"Bonobo"},"nrOfStreams":84},
                    {"artist":{"id":2,"name":"Khruangbin"},"nrOfStreams":69}],
                "disclaimers":[{"text":"We try hard.","url":"https://tidal.com/activity"}]}"#,
        ),
    );
    server.on(
        "GET",
        TOP_ARTISTS,
        ScriptedResponse::json(
            200,
            r#"{"artists":[{"artist":{"id":3,"name":"Tycho"},"nrOfStreams":1}]}"#,
        ),
    );
}

/// A janela, com a biblioteca da conta aberta.
async fn open(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
    dirs: &AppDirs,
) -> (AnyWindowHandle, Entity<Shell>, LibraryHandle) {
    let state = dirs.state.clone();
    let shared = cx.update(|cx| shared_library::install(session.clone(), Some(state), cx));
    wait(cx, "a biblioteca", |cx| {
        shared.read_with(cx, |shared, _| shared.handle().is_some())
    })
    .await;
    let library = shared
        .read_with(cx, |shared, _| shared.handle())
        .expect("biblioteca aberta");
    let player = test_player(cx, session);
    let (window, shell) = open_shell_with(
        cx,
        session.clone(),
        player,
        Settings::default(),
        dirs.clone(),
        // Alta: os cards e as linhas ficam à vista para o clique.
        (1300., 2400.),
    );
    (window, shell, library)
}

/// Uma escuta de uma faixa de 200 s.
fn listen(track: &str, artist: (&str, &str), seconds: u64, started_ms: i64) -> NewListen {
    NewListen {
        track_id: track.into(),
        title: format!("Song {track}"),
        artists: vec![(artist.0.into(), artist.1.into())],
        album_id: "90".into(),
        album_title: "The Album".into(),
        quality: None,
        duration_ms: 200_000,
        listened_ms: seconds * 1000,
        completed: seconds >= 200,
        started_ms,
        ended_ms: started_ms + (seconds * 1000) as i64,
        source: ListenSource::Local,
        context: String::new(),
    }
}

/// O meio-dia (local) de `days_ago` dias atrás.
fn noon(days_ago: i64) -> i64 {
    today()
        .checked_sub(Span::new().days(days_ago))
        .expect("data")
        .at(12, 0, 0, 0)
        .to_zoned_datetime(TimeZone::system())
        .expect("meio-dia")
        .timestamp()
        .as_millisecond()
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

async fn until_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, expected: &str) {
    wait(cx, &format!("{id} = {expected}"), |cx| {
        label(cx, window, id).as_deref() == Some(expected)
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

fn activity_requests(server: &TestServer) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.path.starts_with("/v2/my-activity/"))
        .map(|request| request.path)
        .collect()
}

/// O menu da conta abre o My Activity: os cards do TIDAL (este mês e o
/// anterior) e, deste computador, os totais, as horas e os tops do mês.
#[gpui_kit::test]
async fn activity_page_shows_tops(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    script_tidal(&server);
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell, library) = open(cx, &session, &dirs).await;
    let now = Timestamp::now().as_millisecond();
    for (offset, track, artist, seconds) in [
        (0, "1", ("10", "Artist A"), 200),
        (1, "1", ("10", "Artist A"), 200),
        (2, "1", ("10", "Artist A"), 200),
        (3, "2", ("11", "Artist B"), 200),
        (4, "3", ("11", "Artist B"), 20),
    ] {
        library
            .record_listen(listen(track, artist, seconds, now + offset))
            .await
            .expect("escuta");
    }
    // De outro mês: fora dos totais e dos tops.
    library
        .record_listen(listen("9", ("12", "Artist C"), 200, noon(70)))
        .await
        .expect("escuta antiga");

    click(cx, window, "account-avatar");
    until_shows(cx, window, "account-my-activity").await;
    click(cx, window, "account-my-activity");
    assert_eq!(current(cx, &shell), Route::MyActivity);

    until_label(
        cx,
        window,
        "activity-local-time",
        "0 h 13 min, Listening time this month",
    )
    .await;
    assert_eq!(
        label(cx, window, "activity-title").as_deref(),
        Some("My Activity")
    );
    assert_eq!(
        label(cx, window, "activity-local-streams").as_deref(),
        Some("4, Streams this month")
    );
    for (id, expected) in [
        ("activity-track-0", "1. Song 1, Artist A, 3 streams"),
        ("activity-track-1", "2. Song 2, Artist B, 1 stream"),
        ("activity-track-2", "3. Song 3, Artist B, 0 streams"),
    ] {
        assert_eq!(label(cx, window, id).as_deref(), Some(expected), "{id}");
    }
    assert!(!shows(cx, window, "activity-track-3"), "só o mês");
    assert!(shows(cx, window, "activity-local-artists-card-0"));
    assert!(shows(cx, window, "activity-local-artists-card-1"));
    assert!(!shows(cx, window, "activity-local-artists-card-2"));
    let hour = Timestamp::from_millisecond(now)
        .expect("agora")
        .to_zoned_datetime(TimeZone::system())
        .hour();
    assert_eq!(
        label(cx, window, &format!("activity-hour-{hour}")).as_deref(),
        Some(format!("{hour:02}:00, 13 min").as_str())
    );
    let other = (hour + 1) % 24;
    assert_eq!(
        label(cx, window, &format!("activity-hour-{other}")).as_deref(),
        Some(format!("{other:02}:00, 0 min").as_str())
    );

    until_label(
        cx,
        window,
        "activity-top-sentence",
        "Bonobo and Khruangbin are currently your top streamed artists with 84 streams and 69 streams.",
    )
    .await;
    assert_eq!(
        label(cx, window, "activity-top-days").as_deref(),
        Some("17 days left")
    );
    let (_, (_, last_month)) = months();
    until_label(
        cx,
        window,
        "activity-previous-sentence",
        &format!(
            "Tycho was your top artist in {} with 1 stream.",
            month_name(last_month)
        ),
    )
    .await;
    assert!(shows(cx, window, "activity-updated"));
    assert!(shows(cx, window, "activity-supports"));
    assert!(!shows(cx, window, "activity-error"));
    assert_eq!(
        activity_requests(&server).len(),
        3,
        "a linha do tempo e os dois meses"
    );

    click(cx, window, "activity-local-artists-card-0");
    assert_eq!(current(cx, &shell), Route::Artist(model::ArtistId(10)));
}

/// Dias seguidos com um stream contam na sequência: a atual vai até hoje, a
/// maior é de todo o tempo; um play curto não tapa o buraco.
#[gpui_kit::test]
async fn streak_counts_consecutive_days(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell, library) = open(cx, &session, &dirs).await;
    // Hoje e os dois dias antes; um buraco; quatro dias seguidos.
    for (index, days_ago) in [0, 0, 1, 2, 5, 6, 7, 8].into_iter().enumerate() {
        library
            .record_listen(listen(
                &index.to_string(),
                ("10", "A"),
                60,
                noon(days_ago) + index as i64,
            ))
            .await
            .expect("escuta");
    }
    library
        .record_listen(listen("99", ("10", "A"), 5, noon(3)))
        .await
        .expect("play curto");

    go(cx, &shell, Route::MyActivity);
    until_label(
        cx,
        window,
        "activity-streak-current",
        "3 days, Current streak",
    )
    .await;
    assert_eq!(
        label(cx, window, "activity-streak-longest").as_deref(),
        Some("4 days, Longest streak")
    );

    // A visita seguinte relê: o que tocou nesse meio tempo entra.
    go(cx, &shell, Route::Home);
    library
        .record_listen(listen("100", ("10", "A"), 60, noon(3) + 1))
        .await
        .expect("o dia que faltava");
    library
        .record_listen(listen("101", ("10", "A"), 60, noon(4)))
        .await
        .expect("e o outro");
    go(cx, &shell, Route::MyActivity);
    until_label(
        cx,
        window,
        "activity-streak-current",
        "9 days, Current streak",
    )
    .await;
}

/// O card do mês anterior abre "Your Top Artists" nele; as abas trocam de
/// mês, o Share copia o resumo e a linha abre o artista.
#[gpui_kit::test]
async fn top_artists_page_follows_the_month(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    script_tidal(&server);
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell, _library) = open(cx, &session, &dirs).await;
    let (_, (last_year, last_month)) = months();
    let past_tab = format!("activity-tab-{last_year}-{last_month}");

    go(cx, &shell, Route::MyActivity);
    until_shows(cx, window, "activity-previous-sentence").await;
    click(cx, window, "activity-previous-card");
    assert_eq!(current(cx, &shell), Route::TopArtists);
    until_shows(cx, window, "activity-row-0").await;
    assert_eq!(
        label(cx, window, "top-artists-title").as_deref(),
        Some("Your Top Artists")
    );
    assert_eq!(
        label(cx, window, "activity-tab-current").as_deref(),
        Some("This Month")
    );
    assert_eq!(
        label(cx, window, &past_tab),
        Some(format!(
            "{} ’{:02}",
            month_name(last_month),
            last_year % 100
        ))
    );
    assert!(shows(cx, window, &format!("{past_tab}-underline")));
    assert!(!shows(cx, window, "activity-tab-current-underline"));
    assert_eq!(
        label(cx, window, "activity-hero").as_deref(),
        Some("Your most streamed artist: Tycho")
    );
    assert_eq!(
        label(cx, window, "activity-row-0").as_deref(),
        Some("1. Tycho, 1 stream")
    );
    assert_eq!(
        label(cx, window, "activity-disclaimer").as_deref(),
        Some("We do our best to calculate your listening activity.")
    );
    assert!(!shows(cx, window, "activity-learn-more"));

    click(cx, window, "activity-tab-current");
    until_label(cx, window, "activity-row-1", "2. Khruangbin, 69 streams").await;
    assert_eq!(
        label(cx, window, "activity-hero").as_deref(),
        Some("Bonobo and Khruangbin")
    );
    assert_eq!(
        label(cx, window, "activity-disclaimer").as_deref(),
        Some("We try hard.")
    );
    assert!(shows(cx, window, "activity-learn-more"));
    assert_eq!(
        activity_requests(&server).len(),
        3,
        "o que veio não se pede"
    );

    click(cx, window, "top-artists-share");
    let copied = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some(
            "Bonobo and Khruangbin are currently your top streamed artists with 84 streams and 69 streams."
        )
    );

    click(cx, window, "activity-row-1");
    assert_eq!(current(cx, &shell), Route::Artist(model::ArtistId(2)));
}

/// Sem rede, os números deste computador seguem; o que é do TIDAL diz que
/// falhou e volta quando a rede volta.
#[gpui_kit::test]
async fn activity_offline_keeps_local_numbers(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    script_tidal(&server);
    let session = signed_in_session(cx, &server).await;
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    let (_dir, dirs) = test_dirs();
    let (window, shell, library) = open(cx, &session, &dirs).await;

    go(cx, &shell, Route::MyActivity);
    until_shows(cx, window, "activity-local-empty").await;
    until_shows(cx, window, "activity-error").await;
    assert!(!shows(cx, window, "activity-top-card"));
    assert!(
        activity_requests(&server).is_empty(),
        "offline não pede nada"
    );

    go(cx, &shell, Route::Home);
    library
        .record_listen(listen(
            "1",
            ("10", "A"),
            200,
            Timestamp::now().as_millisecond(),
        ))
        .await
        .expect("escuta");
    go(cx, &shell, Route::MyActivity);
    until_label(
        cx,
        window,
        "activity-local-streams",
        "1, Streams this month",
    )
    .await;

    session.update(cx, |session, cx| session.set_offline_mode(false, cx));
    until_shows(cx, window, "activity-top-sentence").await;
    wait(cx, "sem erro", |cx| !shows(cx, window, "activity-error")).await;
}
