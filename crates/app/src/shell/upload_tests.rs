//! O upload de ponta a ponta numa janela real: a fila, a página Uploads e o
//! que o TIDAL recebe. A rede é só contra o servidor HTTP local do `tidal`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use desktop_platform::paths::AppDirs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_library::{NewUpload, UploadRemote, UploadState, UploadStore};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::router::Route;
use crate::session::Session;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shared_library;
use crate::shell::Shell;
use crate::theme::tracked_caps;
use crate::uploads::{self, Uploads};

const ARTISTS: &str = "/openapi/artists";
const ALBUMS: &str = "/openapi/albums";
const TRACKS: &str = "/openapi/tracks";
const SOURCES: &str = "/openapi/trackSourceFiles";
const ITEMS: &str = "/openapi/albums/500/relationships/items";
const PUT: &str = "/upload/song";

/// O servidor com a conta, o artista dela e o que responde ao criar.
fn upload_server() -> TestServer {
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
    server.on(
        "GET",
        ARTISTS,
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"77","type":"artists","attributes":{"name":"Me"}}]}"#,
        ),
    );
    for id in ["900", "901", "902"] {
        server.on("POST", TRACKS, created(id));
    }
    let link = format!(
        r#"{{"data":{{"id":"s1","type":"trackSourceFiles","attributes":{{"uploadLink":
            {{"href":"{}{PUT}?sig=segredo","meta":{{"method":"PUT"}}}}}}}}}}"#,
        server.base_url()
    );
    server.on("POST", SOURCES, ScriptedResponse::json(201, &link));
    for path in [
        "/openapi/tracks/900",
        "/openapi/tracks/901",
        "/openapi/albums/500",
    ] {
        server.on("DELETE", path, ScriptedResponse::json(204, ""));
    }
    server
}

fn created(id: &str) -> ScriptedResponse {
    ScriptedResponse::json(201, &format!(r#"{{"data":{{"id":"{id}"}}}}"#))
}

fn releases(entries: &[(&str, &str, u32)]) -> ScriptedResponse {
    let entries: Vec<String> = entries
        .iter()
        .map(|(id, title, tracks)| {
            format!(
                r#"{{"id":"{id}","type":"albums","attributes":{{"title":"{title}",
                    "accessType":"UNLISTED","numberOfItems":{tracks}}}}}"#
            )
        })
        .collect();
    ScriptedResponse::json(200, &format!(r#"{{"data":[{}]}}"#, entries.join(",")))
}

/// As faixas do lançamento 500: `(id, título, o arquivo chegou)`.
fn items(tracks: &[(&str, &str, bool)]) -> ScriptedResponse {
    let data: Vec<String> = tracks
        .iter()
        .map(|(id, ..)| format!(r#"{{"id":"{id}","type":"tracks"}}"#))
        .collect();
    let mut included = Vec::new();
    for (id, title, received) in tracks {
        let status = if *received { "OK" } else { "UPLOAD_REQUESTED" };
        included.push(format!(
            r#"{{"id":"{id}","type":"tracks","attributes":{{"title":"{title}"}},
                "relationships":{{"sourceFile":{{"data":{{"id":"s{id}","type":"trackSourceFiles"}}}}}}}}"#
        ));
        included.push(format!(
            r#"{{"id":"s{id}","type":"trackSourceFiles","attributes":{{"status":
                {{"technicalFileStatus":"{status}","moderationFileStatus":"OK"}}}}}}"#
        ));
    }
    ScriptedResponse::json(
        200,
        &format!(
            r#"{{"data":[{}],"included":[{}]}}"#,
            data.join(","),
            included.join(",")
        ),
    )
}

fn ok() -> ScriptedResponse {
    ScriptedResponse::json(200, "{}")
}

struct Run {
    session: Entity<Session>,
    uploads: Entity<Uploads>,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
}

async fn start(cx: &mut TestAppContext, server: &TestServer, dirs: &AppDirs) -> Run {
    cx.executor().allow_parking();
    let session = signed_in_session(cx, server).await;
    let state = dirs.state.clone();
    cx.update(|cx| shared_library::install(session.clone(), Some(state), cx));
    let uploads = cx.update(|cx| uploads::install(session.clone(), cx));
    let player = test_player(cx, &session);
    // Os uploads se abrem pela linha Upload: sem o "Hide Uploads tab".
    let settings = Settings {
        hide_uploads_tab: false,
        ..Settings::default()
    };
    let (window, shell) = open_shell_with(
        cx,
        session.clone(),
        player,
        settings,
        dirs.clone(),
        (1300., 900.),
    );
    let run = Run {
        session,
        uploads,
        window,
        shell,
    };
    wait(cx, "a fila aberta", |cx| {
        run.uploads.read_with(cx, |uploads, _| uploads.ready())
    })
    .await;
    run
}

/// Espera (tempo real) a condição.
async fn wait(
    cx: &mut TestAppContext,
    what: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    for _ in 0..1600 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("não chegou: {what}");
}

impl Run {
    fn shows(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = id.to_string();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .expect("janela")
    }

    fn label(&self, cx: &mut TestAppContext, id: &str) -> Option<String> {
        let id = id.to_string();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id)
                .and_then(|found| found.label().map(str::to_string))
        })
        .expect("janela")
    }

    async fn until_shows(&self, cx: &mut TestAppContext, id: &str) {
        wait(cx, id, |cx| self.shows(cx, id)).await;
    }

    async fn until_label(&self, cx: &mut TestAppContext, id: &str, text: &str) {
        wait(cx, &format!("{id} = {text}"), |cx| {
            self.label(cx, id).as_deref() == Some(text)
        })
        .await;
    }

    fn click(&self, cx: &mut TestAppContext, id: &str) {
        let id = id.to_string();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("janela");
        cx.run_until_parked();
    }

    fn open_page(&self, cx: &mut TestAppContext) {
        self.shell.update(cx, |shell, cx| {
            shell
                .router()
                .clone()
                .update(cx, |router, cx| router.open(Route::Uploads, cx));
        });
        cx.run_until_parked();
    }

    fn add(&self, cx: &mut TestAppContext, files: &[&PathBuf]) {
        let files: Vec<PathBuf> = files.iter().map(|file| (*file).clone()).collect();
        self.uploads
            .update(cx, |uploads, cx| uploads.add_files(files, cx));
        cx.run_until_parked();
    }

    /// A fila como está gravada no banco da conta.
    async fn saved(&self, cx: &mut TestAppContext) -> Vec<(String, UploadState)> {
        let library = cx.update(|cx| {
            shared_library::shared(cx)
                .and_then(|shared| shared.read(cx).handle())
                .expect("biblioteca aberta")
        });
        UploadStore::new(&library)
            .jobs()
            .await
            .expect("fila gravada")
            .into_iter()
            .map(|job| (job.title, job.state))
            .collect()
    }

    fn queued(&self, cx: &mut TestAppContext) -> usize {
        self.uploads
            .read_with(cx, |uploads, _| uploads.jobs().count())
    }
}

/// Um `Song.flac` num diretório temporário.
fn song(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let path = dir.path().join(format!("{name}.flac"));
    std::fs::write(&path, vec![7_u8; 200_000]).expect("arquivo");
    (dir, path)
}

/// `MÉTODO caminho` de cada escrita que o TIDAL recebeu, na ordem.
fn writes(server: &TestServer) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method != "GET")
        .filter_map(|request| {
            let path = request.path.split('?').next()?.to_string();
            (path.starts_with("/openapi") || path.starts_with("/upload"))
                .then(|| format!("{} {path}", request.method))
        })
        .collect()
}

fn sent(server: &TestServer, write: &str) -> usize {
    writes(server).iter().filter(|sent| *sent == write).count()
}

/// A sidebar abre a página: vazia ela convida a enviar; com um arquivo, a
/// linha mostra o avanço; terminado, a linha sai e o lançamento aparece na
/// lista do TIDAL.
#[gpui_kit::test]
async fn uploads_page_shows_progress(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("GET", ALBUMS, releases(&[]));
    server.on("GET", ALBUMS, releases(&[("500", "Song", 1)]));
    server.on("POST", ALBUMS, created("500"));
    server.on("PUT", PUT, ok().with_delay(Duration::from_millis(600)));
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;

    run.until_shows(cx, "nav-upload").await;
    run.click(cx, "nav-upload");
    run.until_shows(cx, "uploads-empty").await;
    assert_eq!(run.label(cx, "uploads-title").as_deref(), Some("Upload"));
    assert_eq!(
        run.label(cx, "uploads-empty").as_deref(),
        Some("Find new fans for your music")
    );
    assert!(run.shows(cx, "uploads-add"));

    run.add(cx, &[&file]);
    run.until_label(cx, "upload-row-1-status", "Uploading (100%)...")
        .await;
    assert_eq!(run.label(cx, "upload-row-1").as_deref(), Some("Song"));
    assert!(run.shows(cx, "upload-1-pause"));
    assert!(run.shows(cx, "upload-1-cancel"));
    assert!(!run.shows(cx, "uploads-empty"));

    run.until_shows(cx, "upload-card-500").await;
    wait(cx, "a linha sair", |cx| !run.shows(cx, "upload-row-1")).await;
    assert_eq!(
        run.label(cx, "upload-card-500-meta").as_deref(),
        Some(tracked_caps("· 1 track").as_str())
    );
    assert_eq!(
        writes(&server),
        [
            "POST /openapi/albums",
            "POST /openapi/tracks",
            "POST /openapi/trackSourceFiles",
            "PUT /upload/song",
        ]
    );
    // Listado pelo TIDAL, o trabalho concluído deixa o banco.
    assert!(run.saved(cx).await.is_empty());
}

/// O envio falha; Retry apaga a faixa que ficou pela metade e manda de
/// novo no MESMO lançamento: nada é criado duas vezes.
#[gpui_kit::test]
async fn upload_retries_without_duplicating(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    server.on("GET", ITEMS, items(&[("900", "Song", false)]));
    server.on("PUT", PUT, ScriptedResponse::json(500, "{}"));
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);

    run.add(cx, &[&file]);
    // O mesmo arquivo escolhido de novo não entra outra vez.
    run.add(cx, &[&file]);
    run.until_label(
        cx,
        "upload-row-1-status",
        "Error uploading file: TIDAL refused the upload.",
    )
    .await;
    assert_eq!(run.queued(cx), 1);
    assert_eq!(
        run.saved(cx).await,
        [("Song".to_string(), UploadState::Failed)]
    );

    run.click(cx, "upload-1-retry");
    wait(cx, "o envio terminar", |cx| !run.shows(cx, "upload-row-1")).await;
    assert_eq!(
        writes(&server),
        [
            "POST /openapi/albums",
            "POST /openapi/tracks",
            "POST /openapi/trackSourceFiles",
            "PUT /upload/song",
            "DELETE /openapi/tracks/900",
            "POST /openapi/tracks",
            "POST /openapi/trackSourceFiles",
            "PUT /upload/song",
        ]
    );
}

/// A resposta do `PUT` se perde, mas o TIDAL recebeu o arquivo: Retry só
/// confere e conclui.
#[gpui_kit::test]
async fn retry_does_not_resend_a_file_tidal_already_has(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    server.on("GET", ITEMS, items(&[("900", "Song", true)]));
    server.on("PUT", PUT, ScriptedResponse::json(500, "{}"));
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);
    run.add(cx, &[&file]);
    run.until_shows(cx, "upload-1-retry").await;

    run.click(cx, "upload-1-retry");
    wait(cx, "o envio terminar", |cx| !run.shows(cx, "upload-row-1")).await;
    assert_eq!(sent(&server, "POST /openapi/tracks"), 1);
    assert_eq!(sent(&server, "PUT /upload/song"), 1);
    assert_eq!(sent(&server, "DELETE /openapi/tracks/900"), 0);
}

/// A resposta de uma criação se perde: Retry adota o lançamento que o TIDAL
/// criou, e depois a faixa órfã dele é apagada antes de criar outra.
#[gpui_kit::test]
async fn retry_after_a_lost_answer_adopts_what_tidal_created(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, ScriptedResponse::json(500, "{}"));
    // Um single de mesmo nome já com faixa é de outra pessoa que não este
    // trabalho; o vazio é o que ficou para trás.
    server.on(
        "GET",
        ALBUMS,
        releases(&[("600", "Song", 1), ("500", "Song", 0)]),
    );
    server.on("GET", ITEMS, items(&[]));
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.add(cx, &[&file]);
    wait(cx, "a falha", |cx| {
        run.uploads.read_with(cx, |uploads, _| {
            uploads.jobs().any(|job| job.state == UploadState::Failed)
        })
    })
    .await;

    run.uploads.update(cx, |uploads, cx| uploads.retry(1, cx));
    wait(cx, "o envio terminar", |cx| {
        run.uploads.read_with(cx, |uploads, _| {
            uploads.jobs().all(|job| job.state == UploadState::Done)
        })
    })
    .await;
    assert_eq!(sent(&server, "POST /openapi/albums"), 1);
    assert_eq!(sent(&server, "POST /openapi/tracks"), 1);
    assert_eq!(sent(&server, "PUT /upload/song"), 1);
    let source = server
        .requests()
        .into_iter()
        .find(|request| request.method == "POST" && request.path.starts_with(TRACKS))
        .expect("faixa criada");
    assert!(source.body_text().contains(r#""id":"500""#));
}

/// Cancelar o que está subindo interrompe o envio, apaga o que foi criado no
/// TIDAL e não deixa nada na fila; o que ainda esperava sai sem pedir nada.
#[gpui_kit::test]
async fn cancelled_upload_leaves_nothing_queued(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    server.on("GET", ITEMS, items(&[("900", "Song", false)]));
    server.on("GET", ALBUMS, releases(&[]));
    server.on("PUT", PUT, ok().with_delay(Duration::from_secs(30)));
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let (_other_music, other) = song("Other");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);
    run.add(cx, &[&file, &other]);
    run.until_label(cx, "upload-row-2-status", "Waiting").await;
    run.until_label(cx, "upload-row-1-status", "Uploading (100%)...")
        .await;

    run.click(cx, "upload-2-cancel");
    assert!(!run.shows(cx, "upload-row-2"));
    run.click(cx, "upload-1-cancel");
    assert!(!run.shows(cx, "upload-row-1"));
    assert_eq!(run.queued(cx), 0);
    wait(cx, "as sobras apagadas", |_| {
        sent(&server, "DELETE /openapi/albums/500") == 1
    })
    .await;
    run.until_shows(cx, "uploads-empty").await;
    assert_eq!(sent(&server, "DELETE /openapi/tracks/900"), 1);
    // O segundo arquivo nunca chegou ao TIDAL.
    assert_eq!(sent(&server, "POST /openapi/albums"), 1);
    assert_eq!(sent(&server, "PUT /upload/song"), 1);
    for _ in 0..400 {
        cx.run_until_parked();
        if run.saved(cx).await.is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("a fila gravada não esvaziou: {:?}", run.saved(cx).await);
}

/// Pausar para o envio; retomar recomeça o arquivo sem criar nada a mais.
#[gpui_kit::test]
async fn pause_stops_the_send_and_resume_does_not_duplicate(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    server.on("GET", ITEMS, items(&[("900", "Song", false)]));
    server.on("PUT", PUT, ok().with_delay(Duration::from_secs(30)));
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);
    run.add(cx, &[&file]);
    run.until_label(cx, "upload-row-1-status", "Uploading (100%)...")
        .await;

    run.click(cx, "upload-1-pause");
    run.until_label(cx, "upload-row-1-status", "Paused").await;
    assert_eq!(
        run.saved(cx).await,
        [("Song".to_string(), UploadState::Paused)]
    );

    run.click(cx, "upload-1-resume");
    wait(cx, "o envio terminar", |cx| !run.shows(cx, "upload-row-1")).await;
    assert_eq!(sent(&server, "POST /openapi/albums"), 1);
    assert_eq!(sent(&server, "POST /openapi/tracks"), 2);
    assert_eq!(sent(&server, "DELETE /openapi/tracks/900"), 1);
}

/// A fila de um processo anterior: "Song" interrompida no meio do envio e
/// "Later" pausada, de um arquivo que já não existe.
async fn previous_process(dirs: &AppDirs, file: &Path) {
    let (state, path) = (dirs.state.clone(), file.to_string_lossy().into_owned());
    crate::runtime::spawn(async move {
        let library = crate::listen_library::open(&state, 12_345_678)
            .await
            .expect("biblioteca");
        let store = UploadStore::new(&library);
        let added = store
            .add(vec![
                NewUpload {
                    path,
                    title: "Song".into(),
                },
                NewUpload {
                    path: "/sumiu/Later.flac".into(),
                    title: "Later".into(),
                },
            ])
            .await
            .expect("fila anterior");
        store
            .checkpoint(
                added[0].id,
                UploadRemote {
                    release_requested: true,
                    release_id: Some("500".into()),
                    track_id: Some("899".into()),
                },
            )
            .await
            .expect("checkpoint");
        store.set_state(added[1].id, UploadState::Paused, None);
        store.jobs().await.expect("gravado");
    })
    .await
    .expect("processo anterior");
}

/// O que um processo anterior deixou volta: o interrompido continua de onde
/// parou no TIDAL e o pausado segue pausado.
#[gpui_kit::test]
async fn the_upload_queue_survives_a_restart(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = upload_server();
    server.on("GET", ITEMS, items(&[("899", "Song", false)]));
    server.on(
        "DELETE",
        "/openapi/tracks/899",
        ScriptedResponse::json(204, ""),
    );
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    previous_process(&dirs, &file).await;
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);

    wait(cx, "o interrompido terminar", |cx| {
        !run.shows(cx, "upload-row-1") && sent(&server, "PUT /upload/song") == 1
    })
    .await;
    assert_eq!(sent(&server, "POST /openapi/albums"), 0);
    assert_eq!(sent(&server, "DELETE /openapi/tracks/899"), 1);
    run.until_label(cx, "upload-row-2-status", "Paused").await;

    // O arquivo dele sumiu: a falha é dita, a fila fica.
    run.click(cx, "upload-2-resume");
    run.until_label(
        cx,
        "upload-row-2-status",
        "Error uploading file: The file could not be read.",
    )
    .await;
    assert_eq!(sent(&server, "POST /openapi/albums"), 0);
}

/// Sair da conta para o envio e esconde a fila, sem mexer no TIDAL; um
/// formato não aceito nem entra.
#[gpui_kit::test]
async fn signing_out_hides_the_queue_and_bad_formats_stay_out(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    server.on("PUT", PUT, ok().with_delay(Duration::from_secs(30)));
    let (_dir, dirs) = test_dirs();
    let (music, file) = song("Song");
    let notes = music.path().join("notes.txt");
    std::fs::write(&notes, "x").expect("arquivo");
    let run = start(cx, &server, &dirs).await;
    run.add(cx, &[&notes]);
    run.add(cx, &[&file]);
    wait(cx, "o envio", |_| sent(&server, "PUT /upload/song") == 1).await;
    assert_eq!(run.queued(cx), 1);

    run.session.update(cx, |session, cx| session.sign_out(cx));
    wait(cx, "a fila sumir", |cx| run.queued(cx) == 0).await;
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(writes(&server).len(), 4, "{:?}", writes(&server));
}

/// Um lançamento de mesmo nome que já tem faixas não é adotado, mesmo que a
/// lista não diga quantas: adotado, a retomada apagaria a faixa dele.
#[gpui_kit::test]
async fn adoption_skips_a_release_that_has_tracks(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, ScriptedResponse::json(500, "{}"));
    server.on("POST", ALBUMS, created("500"));
    server.on("GET", ALBUMS, releases(&[("600", "Song", 0)]));
    server.on(
        "GET",
        "/openapi/albums/600/relationships/items",
        items(&[("1", "Song", true)]),
    );
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);
    run.add(cx, &[&file]);
    run.until_shows(cx, "upload-1-retry").await;

    run.click(cx, "upload-1-retry");
    wait(cx, "o envio terminar", |cx| !run.shows(cx, "upload-row-1")).await;
    assert_eq!(sent(&server, "POST /openapi/albums"), 2);
    assert!(
        writes(&server)
            .iter()
            .all(|write| !write.starts_with("DELETE")),
        "{:?}",
        writes(&server)
    );
}

/// Cancelar um envio cuja criação ficou sem resposta não apaga o lançamento
/// de mesmo nome que outro envio está criando agora.
#[gpui_kit::test]
async fn cancelling_never_deletes_a_release_another_upload_is_making(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, ScriptedResponse::json(500, "{}"));
    server.on(
        "POST",
        ALBUMS,
        created("500").with_delay(Duration::from_millis(700)),
    );
    server.on("GET", ALBUMS, releases(&[("500", "Song", 0)]));
    server.on("GET", ITEMS, items(&[]));
    server.on("PUT", PUT, ok());
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let (_other_music, other) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.add(cx, &[&file, &other]);
    wait(cx, "o segundo criando", |_| {
        sent(&server, "POST /openapi/albums") == 2
    })
    .await;

    run.uploads.update(cx, |uploads, cx| uploads.cancel(1, cx));
    wait(cx, "o segundo terminar", |cx| {
        run.uploads.read_with(cx, |uploads, _| {
            uploads.jobs().all(|job| job.state == UploadState::Done)
        })
    })
    .await;
    for _ in 0..400 {
        cx.run_until_parked();
        if run.saved(cx).await.len() == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        run.saved(cx).await,
        [("Song".to_string(), UploadState::Done)]
    );
    assert_eq!(sent(&server, "DELETE /openapi/albums/500"), 0);
}

/// Sem gravar até onde se chegou, nada é criado no TIDAL: retomado, o
/// trabalho não saberia do que já existe.
#[gpui_kit::test]
async fn nothing_is_created_when_the_queue_cannot_be_saved(cx: &mut TestAppContext) {
    let server = upload_server();
    server.on("POST", ALBUMS, created("500"));
    let (_dir, dirs) = test_dirs();
    let (_music, file) = song("Song");
    let run = start(cx, &server, &dirs).await;
    run.open_page(cx);
    let library = cx.update(|cx| {
        shared_library::shared(cx)
            .and_then(|shared| shared.read(cx).handle())
            .expect("biblioteca aberta")
    });
    library
        .call(|connection| {
            connection.execute_batch(
                "CREATE TRIGGER cheio BEFORE UPDATE OF release_requested ON upload_jobs
                 BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
            )
        })
        .await
        .expect("gatilho");

    run.add(cx, &[&file]);
    run.until_label(
        cx,
        "upload-row-1-status",
        "Error uploading file: The upload queue couldn't be saved.",
    )
    .await;
    assert!(writes(&server).is_empty(), "{:?}", writes(&server));
}
