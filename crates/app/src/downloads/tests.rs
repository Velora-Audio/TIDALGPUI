//! A fila de downloads de ponta a ponta: a entidade real, a biblioteca e o
//! baixador de verdade, contra o servidor HTTP local do `tidal`. As esperas
//! longas (recuo, sincronização) andam no relógio do executor de teste.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::{AppContext, Entity, TestAppContext};
use tidalgpui_engine::{Fetch, FetchError};
use tidalgpui_library::{CollectionKind, CollectionRef, JobError, JobState, PauseReason};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, ArtistRef, AudioQuality, TrackId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::auth::TidalGrant;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};
use tidalgpui_tidal::tokens::{PersistGrant, Tokens};

use super::{Downloads, SYNC_EVERY};
use crate::player::TidalFetcher;
use crate::session::tests::{USER_JSON, local_server, new_session, until};
use crate::session::{AuthState, Session, VAULT_KEY};
use crate::settings::Settings;
use crate::shared_library;

const PLAYLIST: &str = "aaaaaaaa-1111-4222-8333-444444444444";
const WAIT: Duration = Duration::from_secs(8);

fn grant_json() -> String {
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
        + 3600;
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#
    )
}

fn server() -> TestServer {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server
}

fn info_path(id: u64) -> String {
    format!("/v1/tracks/{id}/playbackinfopostpaywall")
}

fn audio_path(id: u64) -> String {
    format!("/audio/{id}")
}

/// O `playbackinfo` de um BTS que aponta para o servidor local.
fn info(server: &TestServer, id: u64, quality: &str, codec: &str) -> ScriptedResponse {
    let bts = format!(
        r#"{{"mimeType":"audio/flac","codecs":"{codec}","encryptionType":"NONE","urls":["{}{}?token=segredo"]}}"#,
        server.base_url(),
        audio_path(id)
    );
    ScriptedResponse::json(
        200,
        &format!(
            r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"{quality}","manifestMimeType":"application/vnd.tidal.bts","manifest":"{}"}}"#,
            STANDARD.encode(bts)
        ),
    )
}

fn audio(id: u64) -> ScriptedResponse {
    ScriptedResponse {
        status: 200,
        headers: Vec::new(),
        body: format!("audio da faixa {id}").into_bytes(),
        delay: None,
    }
}

fn status(code: u16) -> ScriptedResponse {
    ScriptedResponse::json(code, r#"{"status":0,"userMessage":"não"}"#)
}

/// A faixa baixa sem tropeço, em `Lossless`.
fn serve(server: &TestServer, id: u64) {
    server.on("GET", &info_path(id), info(server, id, "LOSSLESS", "flac"));
    server.on("GET", &audio_path(id), audio(id));
}

fn hits(server: &TestServer, path: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path.split('?').next() == Some(path))
        .count()
}

fn track(id: u64) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: format!("Faixa {id}"),
        version: None,
        duration_secs: 200,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Artista".into(),
            picture: None,
        }],
        album: None,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

fn entries(ids: &[u64]) -> String {
    let items: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r#"{{"type":"track","item":{{"id":{id},"title":"Faixa {id}","duration":200,"allowStreaming":true,"streamReady":true,"artists":[{{"id":1,"name":"Artista"}}]}}}}"#
            )
        })
        .collect();
    items.join(",")
}

/// Uma página de `playlists/{uuid}/items`.
fn page(ids: &[u64], offset: u32, limit: u32, total: u32) -> ScriptedResponse {
    ScriptedResponse::json(
        200,
        &format!(
            r#"{{"limit":{limit},"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
            entries(ids)
        ),
    )
}

/// Uma página de `playlists/{uuid}/items` sem `totalNumberOfItems`.
fn page_without_total(ids: &[u64], offset: u32, limit: u32) -> ScriptedResponse {
    without_total(&entries(ids), offset, limit)
}

fn without_total(items: &str, offset: u32, limit: u32) -> ScriptedResponse {
    ScriptedResponse::json(
        200,
        &format!(r#"{{"limit":{limit},"offset":{offset},"items":[{items}]}}"#),
    )
}

/// Um vídeo numa lista: entra na janela, mas não é faixa.
fn video(id: u64) -> String {
    format!(r#"{{"type":"video","item":{{"id":{id},"title":"Clipe {id}","duration":200}}}}"#)
}

fn whole(ids: &[u64]) -> ScriptedResponse {
    page(ids, 0, 100, ids.len() as u32)
}

fn playlist_path() -> String {
    format!("/v1/playlists/{PLAYLIST}/items")
}

fn playlist() -> CollectionRef {
    CollectionRef::new(CollectionKind::Playlist, PLAYLIST)
}

struct Rig {
    state: tempfile::TempDir,
    session: Entity<Session>,
    settings: Entity<Settings>,
    downloads: Entity<Downloads>,
    /// O que o disco diz ter livre.
    free: Arc<AtomicU64>,
}

impl Rig {
    async fn new(cx: &mut TestAppContext, server: &TestServer) -> Rig {
        cx.executor().allow_parking();
        let store = Arc::new(MemoryStore::default());
        store.save(VAULT_KEY, &grant_json()).expect("grant");
        let session = new_session(cx, store, crate::session::tests::endpoints(server));
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        let state = tempfile::tempdir().expect("diretório temporário");
        let root = state.path().to_path_buf();
        cx.update(|cx| shared_library::install(session.clone(), Some(root), cx));
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        let free = Arc::new(AtomicU64::new(u64::MAX));
        let downloads = Self::downloads(cx, &session, &settings, &free).await;
        Rig {
            state,
            session,
            settings,
            downloads,
            free,
        }
    }

    async fn downloads(
        cx: &mut TestAppContext,
        session: &Entity<Session>,
        settings: &Entity<Settings>,
        free: &Arc<AtomicU64>,
    ) -> Entity<Downloads> {
        let free = free.clone();
        let downloads = cx.update(|cx| {
            let downloads = super::install(session.clone(), settings.clone(), cx);
            downloads.update(cx, |downloads, _| {
                downloads.set_free_space(Arc::new(move |_| Some(free.load(Ordering::SeqCst))));
            });
            downloads
        });
        until(cx, WAIT, || {
            cx.read_entity(&downloads, |downloads, _| downloads.ready())
        })
        .await;
        downloads
    }

    /// O app fecha e abre de novo sobre o mesmo disco.
    async fn restart(&mut self, cx: &mut TestAppContext) {
        self.until(cx, Downloads::saved).await;
        self.downloads
            .update(cx, |downloads, cx| downloads.shut_down(cx));
        self.downloads = Self::downloads(cx, &self.session, &self.settings, &self.free).await;
    }

    fn change_settings(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut Settings)) {
        self.settings.update(cx, |settings, cx| {
            change(settings);
            cx.notify();
        });
    }

    fn act(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Downloads, &mut gpui_kit::Context<Downloads>),
    ) {
        self.downloads.update(cx, act);
    }

    fn download(&self, cx: &mut TestAppContext, ids: &[u64]) {
        let tracks: Vec<model::Track> = ids.iter().copied().map(track).collect();
        self.act(cx, |downloads, cx| downloads.download_tracks(tracks, cx));
    }

    fn read<T>(&self, cx: &TestAppContext, read: impl FnOnce(&Downloads) -> T) -> T {
        cx.read_entity(&self.downloads, |downloads, _| read(downloads))
    }

    fn job(&self, cx: &TestAppContext, id: u64) -> Option<(JobState, u32, Option<JobError>)> {
        self.read(cx, |downloads| {
            downloads
                .queue()
                .iter()
                .find(|job| job.track_id == id.to_string())
                .map(|job| (job.state, job.attempts, job.error))
        })
    }

    fn active(&self, cx: &TestAppContext) -> usize {
        self.read(cx, |downloads| {
            downloads
                .queue()
                .iter()
                .filter(|job| job.state == JobState::Active)
                .count()
        })
    }

    fn downloaded(&self, cx: &TestAppContext) -> Vec<u64> {
        let mut ids = self.read(cx, Downloads::downloaded);
        ids.sort_unstable();
        ids
    }

    async fn until(&self, cx: &TestAppContext, mut ready: impl FnMut(&Downloads) -> bool) {
        until(cx, WAIT, || self.read(cx, &mut ready)).await;
    }

    /// Espera nada mais estar no ar (nem rede, nem disco).
    async fn settled(&self, cx: &TestAppContext) {
        self.until(cx, Downloads::idle).await;
    }

    /// Os arquivos da conta em disco.
    fn files(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, into: &mut Vec<PathBuf>) {
            for item in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if item.path().is_dir() {
                    walk(&item.path(), into);
                } else {
                    into.push(item.path());
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.state.path().join("offline"), &mut files);
        files.sort();
        files
    }
}

#[gpui_kit::test]
async fn the_queue_keeps_to_its_limit_and_moves_on(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2, 4, 5] {
        server.on("GET", &info_path(id), info(&server, id, "LOSSLESS", "flac"));
        server.on(
            "GET",
            &audio_path(id),
            audio(id).with_delay(Duration::from_millis(150)),
        );
    }
    // A 3 o TIDAL não dá: fica falha e a fila segue.
    server.on("GET", &info_path(3), status(404));
    let rig = Rig::new(cx, &server).await;

    rig.download(cx, &[1, 2, 3, 4, 5]);
    assert_eq!(rig.active(cx), 2, "duas de cada vez por padrão");
    assert_eq!(rig.read(cx, |d| d.queue().len()), 5);

    let mut most = 0;
    rig.until(cx, |downloads| {
        let active = downloads
            .queue()
            .iter()
            .filter(|job| job.state == JobState::Active)
            .count();
        most = most.max(active);
        downloads.idle()
    })
    .await;
    assert_eq!(most, 2);
    assert_eq!(rig.downloaded(cx), [1, 2, 4, 5]);
    assert_eq!(
        rig.job(cx, 3),
        Some((JobState::Failed, 0, Some(JobError::Unavailable)))
    );
    assert_eq!(rig.read(cx, |d| d.queue().len()), 1);
    assert_eq!(rig.files().len(), 4, "{:?}", rig.files());

    // O limite vem das configurações (1 a 6) e vale na hora.
    rig.change_settings(cx, |settings| settings.download_concurrency = 40);
    for id in 11..=18 {
        server.on(
            "GET",
            &info_path(id),
            info(&server, id, "LOSSLESS", "flac").with_delay(Duration::from_millis(300)),
        );
        server.on("GET", &audio_path(id), audio(id));
    }
    rig.download(cx, &[11, 12, 13, 14, 15, 16, 17, 18]);
    assert_eq!(rig.active(cx), 6);
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx).len(), 12);
}

#[gpui_kit::test]
async fn a_stopped_jobs_late_answer_changes_nothing(cx: &mut TestAppContext) {
    let server = server();
    // A 1 responde tarde com limite de requisições do stream; a 2, tarde e
    // com o áudio inteiro.
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    server.on(
        "GET",
        &audio_path(1),
        status(429).with_delay(Duration::from_millis(300)),
    );
    server.on("GET", &audio_path(1), audio(1));
    server.on("GET", &info_path(2), info(&server, 2, "LOSSLESS", "flac"));
    server.on(
        "GET",
        &audio_path(2),
        audio(2).with_delay(Duration::from_millis(300)),
    );
    let rig = Rig::new(cx, &server).await;

    rig.download(cx, &[1, 2]);
    until(cx, WAIT, || {
        hits(&server, &audio_path(1)) == 1 && hits(&server, &audio_path(2)) == 1
    })
    .await;
    rig.act(cx, |downloads, cx| {
        downloads.pause(1, cx);
        downloads.cancel(2, cx);
    });
    rig.settled(cx).await;

    assert_eq!(rig.job(cx, 1), Some((JobState::Paused, 0, None)));
    assert_eq!(rig.job(cx, 2), None);
    assert_eq!(
        rig.read(cx, Downloads::cooldown),
        None,
        "o 429 velho não vale"
    );
    assert!(rig.downloaded(cx).is_empty());
    assert!(rig.files().is_empty(), "{:?}", rig.files());

    // Parada e retomada antes da resposta velha chegar: só a tentativa nova
    // conta.
    server.on(
        "GET",
        &info_path(3),
        info(&server, 3, "LOSSLESS", "flac").with_delay(Duration::from_millis(300)),
    );
    server.on("GET", &info_path(3), info(&server, 3, "LOSSLESS", "flac"));
    server.on("GET", &audio_path(3), audio(3));
    rig.download(cx, &[3]);
    until(cx, WAIT, || hits(&server, &info_path(3)) == 1).await;
    rig.act(cx, |downloads, cx| {
        downloads.pause(3, cx);
        downloads.resume(3, cx);
    });
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [3]);
    assert_eq!(hits(&server, &info_path(3)), 2);
    assert_eq!(rig.files().len(), 1, "{:?}", rig.files());
}

#[gpui_kit::test]
async fn signing_out_stops_the_queue_and_hides_the_account(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    server.on("GET", &info_path(2), info(&server, 2, "LOSSLESS", "flac"));
    server.on(
        "GET",
        &audio_path(2),
        audio(2).with_delay(Duration::from_millis(300)),
    );
    serve(&server, 3);
    let rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_concurrency = 1);
    rig.download(cx, &[1]);
    rig.settled(cx).await;
    rig.download(cx, &[2, 3]);
    until(cx, WAIT, || hits(&server, &audio_path(2)) == 1).await;

    assert_eq!(rig.files().len(), 2, "a pronta e a que está no ar");
    rig.session.update(cx, |session, cx| session.sign_out(cx));
    cx.run_until_parked();
    rig.read(cx, |downloads| {
        assert!(!downloads.ready());
        assert!(downloads.queue().is_empty());
        assert!(downloads.downloaded().is_empty());
        assert!(!downloads.requested(1));
    });
    rig.download(cx, &[3]);
    until(cx, WAIT, || rig.files().len() == 1).await;
    assert_eq!(hits(&server, &info_path(3)), 0);
}

#[gpui_kit::test]
async fn the_queue_survives_a_restart(cx: &mut TestAppContext) {
    let server = server();
    server.on("GET", &info_path(1), status(404));
    for id in [2, 3, 4] {
        server.on(
            "GET",
            &info_path(id),
            info(&server, id, "LOSSLESS", "flac").with_delay(Duration::from_millis(300)),
        );
        server.on("GET", &audio_path(id), audio(id));
    }
    let mut rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_concurrency = 1);

    rig.download(cx, &[1, 2, 3, 4]);
    rig.act(cx, |downloads, cx| downloads.pause(4, cx));
    rig.until(cx, |downloads| {
        downloads
            .queue()
            .iter()
            .any(|job| job.track_id == "2" && job.state == JobState::Active)
    })
    .await;
    rig.restart(cx).await;

    let queue = rig.read(cx, |downloads| {
        downloads
            .queue()
            .iter()
            .map(|job| (job.track_id.clone(), job.state, job.meta.title.clone()))
            .collect::<Vec<_>>()
    });
    let states: Vec<(&str, JobState)> = queue
        .iter()
        .map(|(id, state, _)| (id.as_str(), *state))
        .collect();
    assert_eq!(states[0], ("1", JobState::Failed));
    // A que estava no ar volta a esperar (e parte de novo sozinha).
    assert_eq!(states[1].0, "2");
    assert!(matches!(states[1].1, JobState::Waiting | JobState::Active));
    assert_eq!(states[2], ("3", JobState::Waiting));
    assert_eq!(states[3], ("4", JobState::Paused));
    assert_eq!(queue[3].2, "Faixa 4");
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [2, 3]);

    // A pausa da fila inteira também fica.
    rig.act(cx, |downloads, cx| downloads.pause_all(cx));
    rig.restart(cx).await;
    assert_eq!(rig.read(cx, Downloads::paused), Some(PauseReason::User));
    assert_eq!(rig.active(cx), 0);
    rig.act(cx, |downloads, cx| downloads.resume_all(cx));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [2, 3, 4]);
}

#[gpui_kit::test]
async fn a_full_disk_pauses_every_download(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2, 3] {
        server.on(
            "GET",
            &info_path(id),
            info(&server, id, "LOSSLESS", "flac").with_delay(Duration::from_millis(300)),
        );
        server.on("GET", &audio_path(id), audio(id));
    }
    let mut rig = Rig::new(cx, &server).await;
    rig.free.store(super::RESERVE - 1, Ordering::SeqCst);

    rig.download(cx, &[1, 2, 3]);
    assert_eq!(rig.read(cx, Downloads::paused), Some(PauseReason::DiskFull));
    assert_eq!(rig.active(cx), 0);
    cx.executor().timer(Duration::from_millis(100)).await;
    assert_eq!(hits(&server, &info_path(1)), 0);
    rig.restart(cx).await;
    assert_eq!(rig.read(cx, Downloads::paused), Some(PauseReason::DiskFull));

    // O disco enche no meio: o que ia no ar para e volta a esperar.
    rig.free.store(u64::MAX, Ordering::SeqCst);
    rig.act(cx, |downloads, cx| downloads.resume_all(cx));
    assert_eq!(rig.active(cx), 2);
    rig.free.store(0, Ordering::SeqCst);
    rig.download(cx, &[3]);
    rig.change_settings(cx, |settings| settings.download_concurrency = 3);
    rig.until(cx, |downloads| {
        downloads.paused() == Some(PauseReason::DiskFull)
    })
    .await;
    rig.settled(cx).await;
    for id in [1, 2, 3] {
        assert_eq!(rig.job(cx, id).map(|job| job.0), Some(JobState::Waiting));
    }
    assert!(rig.downloaded(cx).is_empty());
    assert!(rig.files().is_empty(), "{:?}", rig.files());

    rig.free.store(u64::MAX, Ordering::SeqCst);
    rig.act(cx, |downloads, cx| downloads.resume_all(cx));
    rig.settled(cx).await;
    assert_eq!(rig.read(cx, Downloads::paused), None);
    assert_eq!(rig.downloaded(cx), [1, 2, 3]);
}

#[gpui_kit::test]
async fn rate_limits_double_the_cooldown_up_to_five_minutes(cx: &mut TestAppContext) {
    let server = server();
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    for _ in 0..6 {
        server.on("GET", &audio_path(1), status(429));
    }
    server.on("GET", &audio_path(1), audio(1));
    serve(&server, 2);
    let rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_concurrency = 1);

    rig.download(cx, &[1, 2]);
    for (tries, secs) in [20, 40, 80, 160, 300, 300].into_iter().enumerate() {
        rig.until(cx, |downloads| {
            downloads.cooldown() == Some(Duration::from_secs(secs)) && downloads.quiet()
        })
        .await;
        assert_eq!(hits(&server, &audio_path(1)), tries + 1);
        assert_eq!(rig.active(cx), 0, "o recuo segura a fila inteira");
        assert_eq!(hits(&server, &info_path(2)), 0);
        assert_eq!(
            rig.job(cx, 1),
            Some((JobState::Waiting, 0, Some(JobError::RateLimited)))
        );
        cx.executor()
            .advance_clock(Duration::from_secs(secs) + Duration::from_millis(10));
    }
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2]);

    // Passou: o próximo recuo começa da metade do último (150 → 300).
    // Duas que passaram: 300 / 2 / 2 = 75 → o seguinte é 150.
    server.on("GET", &info_path(3), info(&server, 3, "LOSSLESS", "flac"));
    server.on("GET", &audio_path(3), status(429));
    server.on("GET", &audio_path(3), audio(3));
    rig.download(cx, &[3]);
    rig.until(cx, |downloads| {
        downloads.cooldown() == Some(Duration::from_secs(150))
    })
    .await;
}

#[gpui_kit::test]
async fn a_failed_download_tries_twice_more_then_waits_for_retry(cx: &mut TestAppContext) {
    let server = server();
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    for _ in 0..12 {
        server.on("GET", &audio_path(1), status(503));
    }
    server.on("GET", &audio_path(1), audio(1));
    let rig = Rig::new(cx, &server).await;

    rig.download(cx, &[1]);
    for attempt in [1u32, 2] {
        rig.until(cx, |downloads| {
            downloads
                .queue()
                .iter()
                .any(|job| job.attempts == attempt && job.state == JobState::Waiting)
                && downloads.quiet()
        })
        .await;
        cx.executor()
            .advance_clock(Duration::from_secs(5 * u64::from(attempt)) + Duration::from_millis(10));
    }
    rig.settled(cx).await;
    assert_eq!(
        rig.job(cx, 1),
        Some((JobState::Failed, 2, Some(JobError::Network)))
    );
    rig.act(cx, |downloads, cx| downloads.retry_failed(cx));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1]);
}

/// `offline_ready_waits_for_the_queue`: a coleção pedida é mantida na
/// hora (`keeps`), mas só fica pronta offline quando a fila dela
/// esvazia — com o job pendente, o chip conta 0.
#[gpui_kit::test]
async fn offline_ready_waits_for_the_queue(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2] {
        serve(&server, id);
    }
    server.on(
        "GET",
        &playlist_path(),
        page(&[1], 0, 1, 2).with_delay(Duration::from_millis(800)),
    );
    server.on("GET", &playlist_path(), page(&[2], 1, 1, 2));
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    // Mantida na hora, mas com o pedido na fila: ainda não pronta.
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
    rig.until(cx, |downloads| !downloads.queue().is_empty())
        .await;
    assert!(!rig.read(cx, |downloads| downloads.offline_ready(&playlist())));
    // Baixadas as faixas e a fila esvaziada: pronta.
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;
    assert!(rig.read(cx, |downloads| downloads.offline_ready(&playlist())));
}

#[gpui_kit::test]
async fn a_kept_playlist_follows_its_changes(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2, 3, 4] {
        serve(&server, id);
    }
    // Duas páginas na primeira leitura; na seguinte a 1 saiu e a 3 e a 4
    // entraram.
    server.on("GET", &playlist_path(), page(&[1], 0, 1, 2));
    server.on("GET", &playlist_path(), page(&[2], 1, 1, 2));
    server.on("GET", &playlist_path(), whole(&[2, 3, 4]));
    let mut rig = Rig::new(cx, &server).await;
    // A 4 também é mantida sozinha.
    rig.download(cx, &[4]);
    rig.settled(cx).await;

    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
    rig.until(cx, |downloads| downloads.downloaded().len() == 3)
        .await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2, 4]);
    assert_eq!(hits(&server, &info_path(4)), 1);

    cx.executor()
        .advance_clock(SYNC_EVERY + Duration::from_secs(1));
    rig.until(cx, |downloads| {
        let mut ids = downloads.downloaded();
        ids.sort_unstable();
        ids == [2, 3, 4] && downloads.idle()
    })
    .await;
    assert_eq!(rig.files().len(), 3, "{:?}", rig.files());
    assert_eq!(hits(&server, &info_path(2)), 1, "a que ficou não volta");

    // Sobrevive ao reinício, e largar a coleção só tira o que era só dela.
    rig.restart(cx).await;
    rig.settled(cx).await;
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
    rig.act(cx, |downloads, cx| {
        downloads.remove_collection(playlist(), cx)
    });
    assert!(!rig.read(cx, |downloads| downloads.keeps(&playlist())));
    rig.until(cx, |downloads| downloads.downloaded() == [4])
        .await;
    rig.settled(cx).await;
    assert_eq!(rig.files().len(), 1, "{:?}", rig.files());
}

/// (limitada) Na conexão limitada o fundo não baixa: a coleção mantida é
/// lida, mas nada entra na fila e nenhum áudio é buscado; o pedido da mão
/// do usuário segue valendo — e a volta ao ilimitado recupera na próxima
/// sincronização, sem reiniciar.
#[gpui_kit::test]
async fn metered_connection_skips_background_but_keeps_manual(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2, 3] {
        serve(&server, id);
    }
    server.on("GET", &playlist_path(), whole(&[1, 2]));
    let rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_metered = true);

    // A coleção mantida é lida, mas o fundo não pede nada.
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    until(cx, WAIT, || hits(&server, &playlist_path()) >= 1).await;
    rig.settled(cx).await;
    assert!(rig.read(cx, |downloads| downloads.queue().is_empty()));
    assert!(rig.downloaded(cx).is_empty());
    assert_eq!(hits(&server, &info_path(1)), 0, "o fundo não busca");
    assert_eq!(hits(&server, &audio_path(1)), 0, "o fundo não baixa");

    // A sincronização periódica também não pede.
    cx.executor()
        .advance_clock(SYNC_EVERY + Duration::from_secs(1));
    rig.settled(cx).await;
    assert!(rig.read(cx, |downloads| downloads.queue().is_empty()));
    assert_eq!(hits(&server, &info_path(1)), 0, "o fundo segue sem buscar");
    assert_eq!(hits(&server, &audio_path(2)), 0, "o fundo segue sem baixar");

    // O pedido manual da mão do usuário baixa na hora.
    rig.download(cx, &[3]);
    rig.until(cx, |downloads| downloads.downloaded() == [3])
        .await;
    assert_eq!(hits(&server, &audio_path(3)), 1);

    // De volta ao ilimitado, a próxima sincronização recupera o fundo.
    rig.change_settings(cx, |settings| settings.download_metered = false);
    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    rig.until(cx, |downloads| {
        let mut ids = downloads.downloaded();
        ids.sort_unstable();
        ids == [1, 2, 3]
    })
    .await;
}

#[gpui_kit::test]
async fn a_removed_track_leaves_the_queue_before_it_is_fetched(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2] {
        server.on(
            "GET",
            &info_path(id),
            info(&server, id, "LOSSLESS", "flac").with_delay(Duration::from_millis(300)),
        );
        server.on("GET", &audio_path(id), audio(id));
    }
    server.on("GET", &playlist_path(), whole(&[1, 2]));
    server.on("GET", &playlist_path(), whole(&[1]));
    let rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_concurrency = 1);
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.queue().len() == 2)
        .await;
    // A 2 sai da playlist antes de baixar: sai da fila também.
    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    rig.until(cx, |downloads| downloads.downloaded() == [1])
        .await;
    rig.settled(cx).await;
    assert!(rig.read(cx, |downloads| downloads.queue().is_empty()));
    assert_eq!(hits(&server, &info_path(2)), 0);

    // "Remove download" de uma faixa a apaga, mantida por quem for.
    rig.act(cx, |downloads, cx| downloads.remove_tracks(vec![1], cx));
    assert!(!rig.read(cx, |downloads| downloads.requested(1)));
    rig.until(cx, |downloads| downloads.downloaded().is_empty())
        .await;
    rig.settled(cx).await;
    assert!(rig.files().is_empty(), "{:?}", rig.files());
}

#[gpui_kit::test]
async fn an_empty_answer_does_not_release_a_kept_collection(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    server.on("GET", &playlist_path(), whole(&[1, 2]));
    // Vazia; depois uma que falha inteira; depois uma cortada na 2ª página.
    server.on("GET", &playlist_path(), whole(&[]));
    server.on("GET", &playlist_path(), status(404));
    server.on("GET", &playlist_path(), page(&[1], 0, 1, 2));
    server.on("GET", &playlist_path(), status(404));
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;

    for reads in [2, 3, 5] {
        rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
        until(cx, WAIT, || hits(&server, &playlist_path()) == reads).await;
        rig.settled(cx).await;
        assert_eq!(rig.downloaded(cx), [1, 2], "leitura {reads}");
        assert_eq!(rig.files().len(), 2);
        assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
    }

    // A primeira leitura de uma coleção nova que falha não deixa casca.
    server.on("GET", "/v1/albums/7/tracks", status(404));
    let album = CollectionRef::new(CollectionKind::Album, AlbumId(7).0.to_string());
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(album.clone(), "Nada".into(), cx)
    });
    until(cx, WAIT, || hits(&server, "/v1/albums/7/tracks") == 1).await;
    rig.settled(cx).await;
    assert!(!rig.read(cx, |downloads| downloads.keeps(&album)));
}

#[gpui_kit::test]
async fn an_unknown_total_reads_every_page_before_releasing(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    // Sem total: a 2 mantida está na 2ª página e só aparece se a leitura
    // seguir até a página vazia.
    for _ in 0..2 {
        server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
        server.on("GET", &playlist_path(), page_without_total(&[2], 1, 1));
        server.on("GET", &playlist_path(), page_without_total(&[], 2, 1));
    }
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2]);

    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    until(cx, WAIT, || hits(&server, &playlist_path()) == 6).await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2], "nada da 2ª página foi solto");
    assert_eq!(rig.files().len(), 2, "{:?}", rig.files());
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
}

#[gpui_kit::test]
async fn a_page_with_videos_is_not_mistaken_for_the_last(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    // Janela de 2: a 1ª página traz uma faixa e um vídeo (1 faixa, 2 itens
    // brutos). Não é a última, então a 2 ainda tem de vir.
    let first = format!("{},{}", entries(&[1]), video(9));
    for _ in 0..2 {
        server.on("GET", &playlist_path(), without_total(&first, 0, 2));
        server.on("GET", &playlist_path(), without_total(&entries(&[2]), 2, 2));
    }
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2]);

    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    until(cx, WAIT, || hits(&server, &playlist_path()) == 4).await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2], "a 2 não foi solta");
    assert_eq!(rig.files().len(), 2, "{:?}", rig.files());
}

#[gpui_kit::test]
async fn a_server_ignoring_offset_stops_without_releasing(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
    server.on("GET", &playlist_path(), page_without_total(&[2], 1, 1));
    server.on("GET", &playlist_path(), page_without_total(&[], 2, 1));
    // Na sincronização o TIDAL ignora o offset e repete a primeira página.
    server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
    server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;

    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    until(cx, WAIT, || hits(&server, &playlist_path()) == 5).await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2]);
    assert_eq!(rig.files().len(), 2, "{:?}", rig.files());
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
}

/// A guarda de uma leitura sem total: o teto de itens brutos e a página que
/// repete a primeira faixa da anterior são erros, não fim de lista.
#[test]
fn an_unknown_total_read_is_bounded() {
    use crate::player::{WHOLE_CEILING, unbounded_read_check};
    let one = |id: u64| model::Page {
        items: vec![track(id)],
        offset: 0,
        limit: 1,
        total: 0,
        scanned: 1,
    };
    assert!(unbounded_read_check(WHOLE_CEILING - 1, &one(1), None).is_ok());
    assert!(unbounded_read_check(WHOLE_CEILING, &one(1), None).is_err());
    assert!(unbounded_read_check(0, &one(1), Some(1)).is_err());
    assert!(unbounded_read_check(0, &one(1), Some(2)).is_ok());
}

#[gpui_kit::test]
async fn a_failed_later_page_releases_nothing(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
    server.on("GET", &playlist_path(), page_without_total(&[2], 1, 1));
    server.on("GET", &playlist_path(), page_without_total(&[], 2, 1));
    // Na sincronização a 1ª página vem e a 2ª falha.
    server.on("GET", &playlist_path(), page_without_total(&[1], 0, 1));
    server.on("GET", &playlist_path(), status(404));
    let rig = Rig::new(cx, &server).await;
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Road trip".into(), cx)
    });
    rig.until(cx, |downloads| downloads.downloaded().len() == 2)
        .await;
    rig.settled(cx).await;

    rig.act(cx, |downloads, cx| downloads.sync_kept(cx));
    until(cx, WAIT, || hits(&server, &playlist_path()) == 5).await;
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2]);
    assert_eq!(rig.files().len(), 2, "{:?}", rig.files());
    assert!(rig.read(cx, |downloads| downloads.keeps(&playlist())));
}

#[gpui_kit::test]
async fn a_better_copy_is_never_downgraded(cx: &mut TestAppContext) {
    let server = server();
    // As respostas da 1, na ordem: duas sem perdas, depois com perdas.
    serve(&server, 1);
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    server.on("GET", &info_path(1), info(&server, 1, "HIGH", "mp4a.40.2"));
    server.on("GET", &info_path(2), info(&server, 2, "HIGH", "mp4a.40.2"));
    server.on("GET", &audio_path(2), audio(2));
    server.on("GET", &info_path(3), info(&server, 3, "HIGH", "mp4a.40.2"));
    server.on("GET", &info_path(3), info(&server, 3, "LOSSLESS", "flac"));
    server.on("GET", &audio_path(3), audio(3));
    let rig = Rig::new(cx, &server).await;
    rig.download(cx, &[1]);
    rig.settled(cx).await;
    let files = rig.files();
    let original = std::fs::read(&files[0]).unwrap();

    // Pedir menos: nada é pedido ao TIDAL.
    rig.change_settings(cx, |settings| {
        settings.download_quality = Some(AudioQuality::High)
    });
    rig.download(cx, &[1]);
    rig.settled(cx).await;
    assert_eq!(hits(&server, &info_path(1)), 1);

    // Pedir mais e o TIDAL responder com o que já se tem: nada é baixado.
    rig.change_settings(cx, |settings| {
        settings.download_quality = Some(AudioQuality::HiResLossless)
    });
    rig.download(cx, &[1]);
    rig.settled(cx).await;
    assert_eq!(hits(&server, &info_path(1)), 2);
    assert_eq!(hits(&server, &audio_path(1)), 1);

    // Pedir mais e vir pior (com perdas): a cópia boa fica.
    rig.download(cx, &[1]);
    rig.settled(cx).await;
    assert_eq!(hits(&server, &audio_path(1)), 1);
    assert_eq!(
        rig.read(cx, |downloads| downloads.quality_of(1)),
        Some(AudioQuality::Lossless)
    );
    assert_eq!(rig.files(), files);
    assert_eq!(std::fs::read(&files[0]).unwrap(), original);

    // Sem cópia, uma resposta com perdas a um pedido sem perdas não é
    // guardada.
    rig.download(cx, &[2]);
    rig.settled(cx).await;
    assert_eq!(
        rig.job(cx, 2),
        Some((JobState::Failed, 0, Some(JobError::Lossy)))
    );
    assert_eq!(hits(&server, &audio_path(2)), 0);

    // Uma cópia com perdas é substituída por uma sem perdas.
    rig.change_settings(cx, |settings| {
        settings.download_quality = Some(AudioQuality::High)
    });
    rig.download(cx, &[3]);
    rig.settled(cx).await;
    rig.change_settings(cx, |settings| settings.download_quality = None);
    rig.download(cx, &[3]);
    rig.settled(cx).await;
    assert_eq!(
        rig.read(cx, |downloads| downloads.quality_of(3)),
        Some(AudioQuality::Lossless)
    );
}

#[gpui_kit::test]
async fn a_collection_that_does_not_fit_is_not_kept(cx: &mut TestAppContext) {
    let server = server();
    serve(&server, 1);
    serve(&server, 2);
    server.on("GET", &playlist_path(), whole(&[1, 2]));
    let rig = Rig::new(cx, &server).await;
    // Cabe a reserva e uma faixa, não as duas (35 MB cada).
    rig.free
        .store(super::RESERVE + (40 << 20), Ordering::SeqCst);
    rig.act(cx, |downloads, cx| {
        downloads.download_collection(playlist(), "Big".into(), cx)
    });
    until(cx, WAIT, || hits(&server, &playlist_path()) == 1).await;
    rig.settled(cx).await;
    assert!(!rig.read(cx, |downloads| downloads.keeps(&playlist())));
    assert!(rig.read(cx, |downloads| downloads.queue().is_empty()));
    assert_eq!(rig.read(cx, Downloads::paused), None);
    assert_eq!(hits(&server, &info_path(1)), 0);
}

/// O fetch dos downloads é o de streaming com `Range`, e a recusa do stream
/// chega tipada ao baixador.
#[test]
fn the_download_fetcher_asks_for_ranges_and_types_refusals() {
    let server = local_server();
    server.on_range("GET", "/audio", b"0123456789".to_vec());
    server.on("GET", "/gone", status(403));
    server.on("GET", "/busy", status(429));
    let persist: PersistGrant = Arc::new(|_| {});
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let endpoints = crate::session::tests::endpoints(&server);
    let grant: TidalGrant = serde_json::from_value(
        serde_json::from_str::<serde_json::Value>(&grant_json()).unwrap()["grant"].clone(),
    )
    .unwrap();
    let tokens = Tokens::new(grant, http.clone(), endpoints.clone(), persist);
    let fetch = TidalFetcher::fixed(Arc::new(TidalApi::new(http, endpoints, tokens)));
    let url = |path: &str| format!("{}{path}?token=x", server.base_url());

    let mut got = Vec::new();
    let mut totals = Vec::new();
    let done = fetch
        .get_range(&url("/audio"), 4, &mut |data, total| {
            got.extend_from_slice(data);
            totals.push(total);
            true
        })
        .expect("a cauda");
    // O total vem com os pedaços: é dele a porcentagem da fila.
    assert!(totals.iter().all(|total| *total == Some(10)), "{totals:?}");
    assert!(done.resumed && done.complete);
    assert_eq!(done.total, Some(10));
    assert_eq!(got, b"456789");
    assert_eq!(server.requests()[0].header("range"), Some("bytes=4-"));

    let mut ignore = |_: &[u8], _: Option<u64>| true;
    assert_eq!(
        fetch.get_range(&url("/gone"), 0, &mut ignore),
        Err(FetchError::Expired)
    );
    assert_eq!(
        fetch.get_range(&url("/busy"), 0, &mut ignore),
        Err(FetchError::RateLimited(None))
    );
}

/// O 429 com `Retry-After` recua a fila pelo recuo do servidor, não pela
/// escada fixa — e sem enxurrada: três faixas levam 429 com
/// `Retry-After: 30`, nenhuma retenta antes de ~30 s, e com o recuo
/// cumprido cada uma retenta UMA vez e baixa.
#[gpui_kit::test]
async fn rate_limit_obedece_retry_after_sem_enxurrada(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2, 3] {
        server.on("GET", &info_path(id), info(&server, id, "LOSSLESS", "flac"));
        // O primeiro áudio de cada faixa é 429 com `Retry-After: 30`; o
        // seguinte baixa de verdade.
        server.on(
            "GET",
            &audio_path(id),
            status(429).with_header("Retry-After", "30"),
        );
        server.on("GET", &audio_path(id), audio(id));
    }
    let rig = Rig::new(cx, &server).await;
    rig.change_settings(cx, |settings| settings.download_concurrency = 3);
    rig.download(cx, &[1, 2, 3]);

    // A fila falha com rate-limit e arma o recuo do servidor, não a
    // escada fixa de 20 s (os 429 simultâneos escalam no mesmo episódio).
    rig.until(cx, |downloads| {
        downloads
            .cooldown()
            .is_some_and(|cool| cool >= Duration::from_secs(30))
            && downloads.quiet()
    })
    .await;
    for id in [1, 2, 3] {
        assert_eq!(
            rig.job(cx, id),
            Some((JobState::Waiting, 0, Some(JobError::RateLimited))),
            "a faixa {id} espera o recuo do servidor"
        );
    }
    let sent: usize = [1, 2, 3]
        .iter()
        .map(|id| hits(&server, &audio_path(*id)))
        .sum();
    // Antes de ~30 s nada reenvia...
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(
        [1, 2, 3]
            .iter()
            .map(|id| hits(&server, &audio_path(*id)))
            .sum::<usize>(),
        sent,
        "nenhum reenvio antes do Retry-After"
    );
    // ...e com o recuo cumprido a fila retenta e baixa tudo, com
    // exatamente uma retentativa por faixa.
    let cool = rig.read(cx, |downloads| downloads.cooldown().expect("recuo armado"));
    cx.executor().advance_clock(cool + Duration::from_secs(1));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1, 2, 3]);
    for id in [1, 2, 3] {
        assert_eq!(
            hits(&server, &audio_path(id)),
            2,
            "uma retentativa no áudio, sem enxurrada"
        );
        assert_eq!(
            hits(&server, &info_path(id)),
            2,
            "o manifesto volta uma vez só"
        );
    }
}

/// Um `Retry-After` menor que o recuo vigente não o encolhe: 429 com 30 s
/// e depois com 2 s mantém o recuo em ao menos ~30 s (com escala).
#[gpui_kit::test]
async fn retry_after_nao_encolhe_recuo(cx: &mut TestAppContext) {
    use super::{COOL_FIRST, COOL_LONGEST};
    let server = server();
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    server.on(
        "GET",
        &audio_path(1),
        status(429).with_header("Retry-After", "30"),
    );
    server.on(
        "GET",
        &audio_path(1),
        status(429).with_header("Retry-After", "2"),
    );
    server.on("GET", &audio_path(1), audio(1));
    let rig = Rig::new(cx, &server).await;
    rig.download(cx, &[1]);

    rig.until(cx, |downloads| {
        downloads.cooldown() == Some(Duration::from_secs(30)) && downloads.quiet()
    })
    .await;
    // O recuo cumpre e a retentativa leva o segundo 429 (menor): o recuo
    // escala em vez de encolher para 2 s.
    cx.executor().advance_clock(Duration::from_secs(30));
    rig.until(cx, |downloads| {
        downloads
            .cooldown()
            .is_some_and(|cool| cool >= Duration::from_secs(30))
            && hits(&server, &audio_path(1)) == 2
    })
    .await;
    let cool = rig.read(cx, |downloads| {
        downloads.cooldown().expect("recuo armado no segundo 429")
    });
    assert!(
        cool >= Duration::from_secs(30) && cool <= COOL_LONGEST,
        "o segundo 429 (2 s) não encolheu o recuo de 30 s: {cool:?}"
    );
    assert!(cool >= COOL_FIRST);
    // Com o recuo cumprido, baixa de verdade.
    cx.executor().advance_clock(cool + Duration::from_secs(1));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1]);
}

/// `Retry-After: 0` tem piso: o recuo nunca cai abaixo do primeiro degrau.
#[gpui_kit::test]
async fn retry_after_zero_tem_piso(cx: &mut TestAppContext) {
    use super::COOL_FIRST;
    let server = server();
    server.on("GET", &info_path(1), info(&server, 1, "LOSSLESS", "flac"));
    server.on(
        "GET",
        &audio_path(1),
        status(429).with_header("Retry-After", "0"),
    );
    server.on("GET", &audio_path(1), audio(1));
    let rig = Rig::new(cx, &server).await;
    rig.download(cx, &[1]);

    rig.until(cx, |downloads| {
        downloads.cooldown().is_some_and(|cool| cool >= COOL_FIRST) && downloads.quiet()
    })
    .await;
    let cool = rig.read(cx, |downloads| {
        downloads.cooldown().expect("recuo armado no 429")
    });
    assert!(
        cool >= COOL_FIRST,
        "Retry-After: 0 respeita o piso de {COOL_FIRST:?}: {cool:?}"
    );
    cx.executor().advance_clock(cool + Duration::from_secs(1));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1]);
}

/// Um aviso por episódio de 429: três 429 seguidos (com expiração entre
/// eles) disparam um aviso só; o sucesso abre episódio novo.
#[gpui_kit::test]
async fn um_warn_por_episodio(cx: &mut TestAppContext) {
    let server = server();
    for id in [1, 2] {
        server.on("GET", &info_path(id), info(&server, id, "LOSSLESS", "flac"));
    }
    // Três 429 em série para a faixa 1, depois o áudio de verdade; a
    // faixa 2 baixa de primeira (o sucesso dela não zera o episódio).
    for _ in 0..3 {
        server.on(
            "GET",
            &audio_path(1),
            status(429).with_header("Retry-After", "30"),
        );
    }
    server.on("GET", &audio_path(1), audio(1));
    server.on("GET", &audio_path(2), audio(2));
    let rig = Rig::new(cx, &server).await;
    rig.download(cx, &[1]);

    // Primeiro 429: um aviso; os seguintes (mesmo episódio) calam.
    rig.until(cx, |downloads| {
        downloads.cooldown().is_some() && downloads.quiet() && hits(&server, &audio_path(1)) == 1
    })
    .await;
    assert_eq!(rig.read(cx, |downloads| downloads.warns_429()), 1);
    for esperado in [2, 3] {
        let cool = rig.read(cx, |downloads| downloads.cooldown().expect("recuo armado"));
        cx.executor().advance_clock(cool);
        rig.until(cx, |downloads| {
            downloads.cooldown().is_some()
                && downloads.quiet()
                && hits(&server, &audio_path(1)) == esperado
        })
        .await;
        assert_eq!(
            rig.read(cx, |downloads| downloads.warns_429()),
            1,
            "só o primeiro 429 do episódio avisa"
        );
    }
    // O episódio termina no sucesso: a faixa baixa e nenhum aviso a mais sai.
    let cool = rig.read(cx, |downloads| downloads.cooldown().expect("recuo armado"));
    cx.executor().advance_clock(cool + Duration::from_secs(1));
    rig.settled(cx).await;
    assert_eq!(rig.downloaded(cx), [1]);
    assert_eq!(rig.read(cx, |downloads| downloads.warns_429()), 1);
}
