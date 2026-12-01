//! Testes do player: a ponte GPUI ↔ motor, sem dispositivo de áudio e
//! sem rede externa. A sessão fala com o servidor HTTP local do `tidal`
//! (como os testes de sessão da fase 1) e o stream sai do `FakeFetch` com o
//! fixture do engine, numa saída falsa com passinho — o motor toca em
//! tempo observável e o teste vê os frames escritos e a posição avançar.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::{App, AppContext, Entity, TestAppContext};
use tidalgpui_engine::{
    Command, EqSettings, Fetch, FetchError, ManifestSpec, Resolver, SuggestedQuality,
};
use tidalgpui_engine::{Start, Track as EngineTrack};
use tidalgpui_library::{CollectionKind, CollectionRef, CollectionSlot, Library, LibraryHandle};
use tidalgpui_model::{AlbumId, ArtistId, ArtistRef, AudioQuality, Track, TrackId, Video, VideoId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::auth::TidalGrant;
use tidalgpui_tidal::config::{Endpoints, Flow};
use tidalgpui_tidal::http::{HttpConfig, ProxyConfig, build_client};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};
use tidalgpui_tidal::tokens::{PersistGrant, Tokens};

use audio_out::fake::FakeStats;
use audio_out::{Output, OutputError, OutputFactory, OutputOptions, PcmBuffer, StreamParams};
use base64::Engine as _;

use super::{AdaptiveQuality, PlayContext, Player, PlayerState, StartAt};
use crate::blocks::{BlockTarget, ContentFilter};
use crate::queue_session;
use crate::session::tests::{USER_JSON, endpoints, local_server, until};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};
use crate::shared_library;
use crate::shell::toast::Toasts;

/// O id da faixa que os testes pedem.
const TRACK: u64 = 77_646_168;
/// O caminho da faixa no servidor de teste.
const TRACK_PATH: &str = "/v1/tracks/77646168";
/// O caminho do playbackinfo dela.
const PLAYBACK_PATH: &str = "/v1/tracks/77646168/playbackinfopostpaywall";
/// Quanto custa cada write na saída com passinho: o fixture de 6 s fica
/// ~1,3 s tocando, tempo de sobra para o tique de 250 ms avançar a
/// posição e para a resposta atrasada de uma geração velha chegar.
const WRITE_PACE: Duration = Duration::from_millis(20);

/// A faixa do catálogo que o teste pede (o `v1/tracks/{id}`).
fn track_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":369,"allowStreaming":true,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
    )
}

/// A resposta `playbackinfopostpaywall` com um manifesto BTS apontando a
/// URL de stream dada. O `manifest` vai como JSON puro — o dto aceita
/// (base64 ou o texto como está) — com as aspas escapadas no envelope.
fn bts_playbackinfo(track_id: u64, stream_url: &str) -> String {
    let manifest = format!(
        r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
    );
    let escaped = manifest.replace('"', "\\\"");
    format!(
        r#"{{"trackId":{track_id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
    )
}

/// O grant no cofre, com `expires_at` no futuro: o restore não refresca.
fn grant_json(expires_at: u64) -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires_at},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#
    )
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

/// A API de teste apontada ao servidor local, para os testes unitários do
/// fetch: grant válido por uma hora (sem refresh) e persistência nula —
/// o mesmo desenho dos testes do crate `tidal`.
fn test_api(server: &TestServer) -> Arc<TidalApi> {
    let http = build_client(&HttpConfig {
        proxy: ProxyConfig::Off,
        user_agent: "TidalGPUI-teste/0.1".into(),
    })
    .expect("cliente http");
    let base = server.base_url();
    let ep = Endpoints {
        auth: format!("{base}/oauth2"),
        v1: format!("{base}/v1"),
        ..Endpoints::default()
    };
    let grant = TidalGrant {
        flow: Flow::Device,
        client_id: "dev-client".into(),
        client_secret: "dev-secret".into(),
        access_token: "at-teste".into(),
        refresh_token: "rt-teste".into(),
        expires_at: now_secs() + 3600,
        user_id: 12_345_678,
        country_code: "BR".into(),
        client_unique_key: String::new(),
        scope: "r_usr".into(),
    };
    let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
    let tokens = Tokens::new(grant, http.clone(), ep.clone(), persist);
    Arc::new(TidalApi::new(http, ep, tokens))
}

/// O fake de `audio-out` com passinho: cada write custa `pace`,
/// simulando o consumo do dispositivo — sem ele o fake aceita a faixa
/// inteira em microssegundos e a fila acaba antes do teste olhar.
struct PacingOutput {
    inner: Box<dyn Output>,
    pace: Duration,
}

impl Output for PacingOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        self.inner.start(params)
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        thread::sleep(self.pace);
        self.inner.write(buf)
    }
    fn pause(&mut self) -> Result<(), OutputError> {
        self.inner.pause()
    }
    fn resume(&mut self) -> Result<(), OutputError> {
        self.inner.resume()
    }
    fn stop(&mut self) -> Result<(), OutputError> {
        self.inner.stop()
    }
    fn played_frames(&self) -> u64 {
        self.inner.played_frames()
    }
}

/// A fábrica do teste: entrega a ÚNICA saída com passinho que o motor
/// abre; o teste observa os frames pelo [`FakeStats`].
struct TestFactory {
    slot: Mutex<Option<Box<dyn Output>>>,
}

impl OutputFactory for TestFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        self.slot
            .lock()
            .expect("slot da saída de teste")
            .take()
            .ok_or_else(|| OutputError::Unavailable("a saída de teste já foi aberta".into()))
    }

    fn name(&self) -> &'static str {
        "teste"
    }
}

/// O par (fábrica, estatísticas) para o teste observar a reprodução.
fn pacing_factory() -> (TestFactory, FakeStats) {
    let (output, stats) = audio_out::fake::FakeOutput::shared();
    let paced = PacingOutput {
        inner: output,
        pace: WRITE_PACE,
    };
    (
        TestFactory {
            slot: Mutex::new(Some(Box::new(paced))),
        },
        stats,
    )
}

/// O fetch do teste: serve o fixture dado para qualquer URL pedida e
/// conta as buscas — zero chamadas prova que o motor não recebeu
/// `Play` nenhum.
struct FakeFetch {
    bytes: Vec<u8>,
    calls: AtomicUsize,
}

impl Fetch for FakeFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.bytes.clone())
    }
}

/// O fetch que recusa tudo (4xx): o motor pula a faixa.
struct RejectingFetch;

impl Fetch for RejectingFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Err(FetchError::Permanent("HTTP 404".into()))
    }
}

/// A sessão SignedIn no servidor local.
async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json(now_secs() + 3600))
        .expect("grant no cofre de teste");
    let session = cx.new(|cx| {
        Session::new(
            SessionDeps {
                store,
                settings: Settings {
                    proxy_mode: ProxyMode::Off,
                    ..Settings::default()
                },
                endpoints: endpoints(server),
                user_agent: "TidalGPUI-teste/0.1".into(),
            },
            cx,
        )
    });
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    session
}

/// Fechou mutado: reabrir restaura mutado (volume 0 + o de antes guardado),
/// em vez de cair no padrão de 50% do primeiro unmute.
#[gpui_kit::test]
async fn muted_session_restores_muted(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    // #given: o settings guardou o de antes do mudo.
    let session = cx.new(|cx| {
        Session::new(
            SessionDeps {
                store: Arc::new(MemoryStore::default()),
                settings: Settings::default(),
                endpoints: Endpoints::default(),
                user_agent: "TidalGPUI-teste/0.1".into(),
            },
            cx,
        )
    });
    let settings = Settings {
        volume_before_mute: Some(0.7),
        ..Settings::default()
    };
    let player = cx.new(|cx| {
        Player::from_settings(
            Arc::new(move |_device, _options, _report| {
                Box::new(pacing_factory().0) as Box<dyn OutputFactory>
            }),
            Arc::new(RejectingFetch),
            Arc::default(),
            session,
            &settings,
            None,
            None,
            cx,
        )
    });

    // #then: abre mutado, e o unmute volta aos 0.7 guardados.
    player.read_with(cx, |player, _| {
        assert_eq!(player.volume_level(), 0.0);
        assert_eq!(player.volume_before_mute(), Some(0.7));
    });
    player.update(cx, |player, cx| player.toggle_mute(cx));
    assert!((player.read_with(cx, |p, _| p.volume_level()) - 0.7).abs() < 1e-6);
}

/// O login tardio reaplica o EQ salvo da conta sem abrir a
/// página: o motor nasce flat (sem conta) e o `SignedIn` que chega
/// equaliza com o ajuste guardado.
#[gpui_kit::test]
async fn late_login_reapplies_saved_eq(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    // Sem grant no cofre: abre deslogado.
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let session = cx.new(|cx| {
        Session::new(
            SessionDeps {
                store: Arc::clone(&store),
                settings: Settings::default(),
                endpoints: endpoints(&server),
                user_agent: "TidalGPUI-teste/0.1".into(),
            },
            cx,
        )
    });
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedOut { .. })
    })
    .await;
    // O EQ salvo da conta que vai entrar.
    let saved = EqSettings::new().with_enabled(true).with_band(0, 4.0);
    assert!(saved.is_active(), "o ajuste de teste equaliza");
    let mut stored = Settings::default();
    stored
        .edit_eq("12345678", None, |eq| *eq = saved.clone())
        .expect("o eq de teste grava na memória");
    let settings = cx.new(|_| stored);
    // O player nasce sem conta (flat) e liga as configurações vivas.
    let player = cx.new(|cx| {
        Player::from_settings(
            Arc::new(move |_device, _options, _report| {
                Box::new(pacing_factory().0) as Box<dyn OutputFactory>
            }),
            Arc::new(RejectingFetch),
            Arc::default(),
            session.clone(),
            &Settings::default(),
            None,
            None,
            cx,
        )
    });
    player.update(cx, |player, cx| player.watch_eq_settings(settings, cx));
    player.read_with(cx, |player, _| {
        assert!(!player.eq_for_test().is_active(), "nasce sem conta: flat");
    });
    // O login tardio chega: o motor equaliza sem abrir página nenhuma.
    store
        .save(VAULT_KEY, &grant_json(now_secs() + 3600))
        .expect("grant no cofre de teste");
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        assert_eq!(player.eq_for_test(), &saved, "o salvo reaplicou");
    });
}

/// A sessão SignedIn no servidor local e o player sobre ela.
async fn signed_in_player(
    cx: &mut TestAppContext,
    server: &TestServer,
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
) -> Entity<Player> {
    let session = signed_in_session(cx, server).await;
    cx.new(|cx| Player::with_parts(factory, fetch, session, AudioQuality::Lossless, cx))
}

/// A biblioteca que o app abriu para a conta da sessão.
fn owned_library(cx: &App) -> Option<LibraryHandle> {
    shared_library::shared(cx).and_then(|library| library.read(cx).handle())
}

/// A biblioteca segue a conta: abre no login (no banco dela), recebe as
/// escutas da sessão e é solta no logout, depois de a listen em curso entrar.
#[gpui_kit::test]
async fn the_library_follows_the_signed_in_account(cx: &mut TestAppContext) {
    use crate::play_report::{ListenMeta, Playback, Report, ReportTrack};
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let dir = tempfile::tempdir().unwrap();
    let (factory, _stats) = pacing_factory();
    let state = dir.path().to_path_buf();
    cx.update(|cx| {
        shared_library::install(session.clone(), Some(state.clone()), cx);
    });
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            Arc::new(FakeFetch {
                bytes: Vec::new(),
                calls: AtomicUsize::new(0),
            }),
            session.clone(),
            AudioQuality::Lossless,
            Some(state),
            cx,
        )
    });

    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |_, cx| owned_library(cx).is_some())
    })
    .await;
    let library = player
        .read_with(cx, |_, cx| owned_library(cx))
        .expect("biblioteca aberta");
    assert_eq!(library.account_id(), "12345678");
    assert!(dir.path().join("library/bc614e.sqlite").exists());

    // Uma faixa começa a tocar; o logout encerra a listen e solta o banco.
    player.update(cx, |player, _| {
        for (sequence, playback) in [(1, Playback::Loading), (2, Playback::Playing)] {
            player.report_for_test(&Report {
                sequence,
                track: Some(ReportTrack {
                    id: 7,
                    uri: "tidal:track:7".into(),
                    duration_ms: 600_000,
                    quality: None,
                    meta: ListenMeta {
                        title: "Song".into(),
                        ..ListenMeta::default()
                    },
                }),
                playback,
                position_ms: 0,
                seek_sequence: 0,
                context_uri: "tidal:album:9".into(),
            });
        }
    });
    session.update(cx, |session, cx| session.sign_out(cx));
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |_, cx| owned_library(cx).is_none())
    })
    .await;

    // A listen do logout chegou ao banco da conta (o reporter é assíncrono).
    let mut listens = 0;
    for _ in 0..60 {
        let stats = library
            .stats_at(Default::default(), 0, tidalgpui_library::TimeZone::UTC)
            .await
            .unwrap();
        listens = stats.totals.listens;
        if listens == 1 {
            break;
        }
        cx.executor().timer(Duration::from_millis(50)).await;
    }
    assert_eq!(listens, 1);
}

#[gpui_kit::test]
async fn play_ids_starts_and_sets_playing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing {
            id,
            paused: false,
            duration_secs,
            actual_quality,
            ..
        } => {
            assert_eq!(*id, TrackId(TRACK));
            assert_eq!(*duration_secs, 369, "a duração vem do catálogo");
            assert_eq!(
                *actual_quality,
                AudioQuality::High,
                "a qualidade REAL que o TIDAL devolveu"
            );
        }
        other => panic!("estado: {other:?}"),
    });
    // O motor de fato tocou: a posição ouvida avança pelo tique de
    // 250 ms e os frames chegam à saída falsa.
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| match player.state() {
            PlayerState::Playing { position_secs, .. } => *position_secs > 0.0,
            _ => false,
        })
    })
    .await;
    assert!(stats.played_frames() > 0, "o motor escreveu na saída");
}

/// O manifesto da fase 1 segue para o motor SEM refetch: uma faixa
/// nova custa exatamente 1 `playbackinfo` (antes eram 2: fase 1 + resolve)
/// e nenhum catálogo extra no resolver (o filtro padrão permite tudo).
#[gpui_kit::test]
async fn fase1_manifesto_sem_refetch_no_motor(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // O motor resolveu sem rede: 1 playbackinfo (fase 1) e 1 catálogo.
    assert_eq!(
        hits(&server, "GET", PLAYBACK_PATH).len(),
        1,
        "um playbackinfo por faixa nova — sem GET 3 no resolver"
    );
    assert_eq!(
        hits(&server, "GET", TRACK_PATH).len(),
        1,
        "nenhum catálogo extra no resolver"
    );
    // O motor de fato tocou: espera a posição avançar antes de contar.
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| match player.state() {
            PlayerState::Playing { position_secs, .. } => *position_secs > 0.0,
            _ => false,
        })
    })
    .await;
    assert!(stats.played_frames() > 0, "o motor escreveu na saída");
}

/// Manifesto de uso único: expirado (ou uma faixa tocada de novo),
/// é buscado de novo em vez de reutilizar o velho — cada play resolve o
/// seu na rede.
#[gpui_kit::test]
async fn manifesto_expirado_e_buscado_de_novo(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    // A última resposta se repete: os dois plays resolvem na rede.
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    for _ in 0..2 {
        player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
        // Espera a resolução DESTE play chegar à rede (não o `Playing`
        // velho): o playbackinfo deste play é o que conta.
        let esperado = hits(&server, "GET", PLAYBACK_PATH).len() + 1;
        until(cx, Duration::from_secs(10), || {
            hits(&server, "GET", PLAYBACK_PATH).len() >= esperado
        })
        .await;
    }
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // Um playbackinfo por play: nada de manifesto velho reutilizado.
    assert_eq!(
        hits(&server, "GET", PLAYBACK_PATH).len(),
        2,
        "cada play busca o seu manifesto"
    );
}

/// Bancada de latência do clique ao primeiro som: com
/// os spans ligados, um `play_context` de 2 faixas emite um span por
/// etapa na ordem do caminho crítico, e a fase 2 (atrasada de propósito
/// no `TestServer`) fecha por último sem atrasar o som.
#[gpui_kit::test]
async fn latencia_spans_em_ordem_com_atraso_configuravel(cx: &mut TestAppContext) {
    use tidalgpui_engine::latency;
    cx.executor().allow_parking();
    // Ids únicos neste binário: os spans de outros testes em paralelo
    // carregam outros ids e o filtro por faixa os ignora.
    const CLICKED: u64 = 81_000_001;
    const OTHER: u64 = 81_000_002;
    // O atraso configurável da bancada: só as rotas da OUTRA faixa
    // atrasam — a fase 2 fica lenta sem tocar no caminho do som.
    const OTHER_DELAY: Duration = Duration::from_millis(250);
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{CLICKED}"),
        ScriptedResponse::json(200, &track_json(CLICKED)),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{CLICKED}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(CLICKED, "https://cdn-teste/lat.mp4?token=t1~x"),
        ),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{OTHER}"),
        ScriptedResponse::json(200, &track_json(OTHER)).with_delay(OTHER_DELAY),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{OTHER}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(OTHER, "https://cdn-teste/lat2.mp4?token=t1~y"),
        )
        .with_delay(OTHER_DELAY),
    );
    latency::set_forced(true);
    latency::clear();
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;
    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::List,
            None,
            &[TrackId(CLICKED), TrackId(OTHER)],
            StartAt::Beginning,
            cx,
        )
    });
    // O som: a clicada assume Playing sem esperar a fase 2.
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(CLICKED))
    })
    .await;
    // A fase 2 termina (o resto do contexto resolve com o atraso).
    let fim = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let pronto = latency::recorded_for(CLICKED)
            .iter()
            .any(|span| span.op == "phase2_total");
        if pronto {
            break;
        }
        assert!(
            std::time::Instant::now() < fim,
            "a fase 2 não terminou (sem `phase2_total`)"
        );
        cx.executor().timer(Duration::from_millis(20)).await;
    }
    let spans = latency::recorded_for(CLICKED);
    latency::set_forced(false);
    let ops: Vec<&str> = spans.iter().map(|span| span.op).collect();
    // Um span por etapa do caminho crítico, na ordem.
    let em_ordem = [
        "click",
        "f1_spawn",
        "f1_local_store",
        "f1_track_get",
        "f1_filter",
        "f1_playbackinfo",
        "f1_load_send",
        "engine_begin",
        "resolver_playbackinfo",
        "engine_resolve",
        "load_first_byte",
        "load_first_pcm",
        "output_open_start",
        "started",
    ];
    let mut at = 0;
    for wanted in em_ordem {
        let achou = ops[at..]
            .iter()
            .position(|op| *op == wanted)
            .unwrap_or_else(|| panic!("sem span `{wanted}` em ordem: {ops:?}"));
        at += achou + 1;
    }
    // O primeiro bloco e a UI chegam depois da resolução (a ordem deles
    // com o `started` atravessa threads e não é fixa — o que o teste
    // prova é que vêm depois do `engine_resolve`).
    let resolve_em = ops
        .iter()
        .position(|op| *op == "engine_resolve")
        .expect("o `engine_resolve` passou na ordem");
    let started_em = ops
        .iter()
        .position(|op| *op == "started")
        .expect("o `started` passou na ordem");
    for wanted in ["first_write", "started_ui"] {
        let em = ops
            .iter()
            .position(|op| *op == wanted)
            .unwrap_or_else(|| panic!("sem span `{wanted}`: {ops:?}"));
        assert!(em > resolve_em, "`{wanted}` antes do resolve: {ops:?}");
    }
    // A fase 2 fecha depois do som (o som não esperou por ela): o
    // `started` vem antes do `phase2_total`, que existe.
    let total_em = ops
        .iter()
        .position(|op| *op == "phase2_total")
        .unwrap_or_else(|| panic!("sem span `phase2_total`: {ops:?}"));
    assert!(started_em < total_em, "o som esperou a fase 2: {ops:?}");
    // Nenhum span carrega URL nem token: só nomes fixos + id numérico (o
    // tipo `Span` nem tem campo para segredo).
    for span in &spans {
        assert!(
            em_ordem.contains(&span.op)
                || ["first_write", "started_ui", "phase2_total"].contains(&span.op),
            "span fora do catálogo: {}",
            span.op
        );
    }
}

#[gpui_kit::test]
async fn event_skip_sets_notice(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    // O manifesto resolve (a faixa existe), mas o stream recusa na hora
    // (4xx do fetch): o motor pula e o aviso fica visível.
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/recusa.mp4?token=t1~x"),
        ),
    );
    let player = signed_in_player(
        cx,
        &server,
        Box::new(pacing_factory().0),
        Arc::new(RejectingFetch),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| {
        match player.state() {
            PlayerState::Notice(notice) => {
                assert!(!notice.is_empty());
                // O aviso nunca carrega a URL do stream (token na query).
                assert!(!notice.contains("http"), "URL vazou: {notice}");
                assert!(!notice.contains("t1~x"), "token vazou: {notice}");
            }
            other => panic!("estado: {other:?}"),
        }
    });
}

#[gpui_kit::test]
async fn generation_drops_stale_play(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A faixa 1 resolve LENTO (a resposta do playbackinfo demora): o play
    // 2 chega antes dela e vence.
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(200, &track_json(1)),
    );
    server.on(
        "GET",
        "/v1/tracks/1/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(1, "https://cdn-teste/a.mp4?token=t1~a"),
        )
        .with_delay(Duration::from_millis(500)),
    );
    server.on(
        "GET",
        "/v1/tracks/2",
        ScriptedResponse::json(200, &track_json(2)),
    );
    server.on(
        "GET",
        "/v1/tracks/2/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(2, "https://cdn-teste/b.mp4?token=t1~b"),
        ),
    );
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    player.update(cx, |player, cx| player.play_ids(&[TrackId(2)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // A resposta atrasada do play 1 chega e é descartada: a fila do play
    // 2 continua no comando e no estado.
    cx.executor().timer(Duration::from_millis(700)).await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing { id, .. } => {
            assert_eq!(*id, TrackId(2), "a fila do play mais novo vence");
        }
        other => panic!("estado: {other:?}"),
    });
}

/// O fixture do engine, pelos mesmos caminhos que os testes dele usam.
fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures")
        .join(name)
}

/// Os controles mandam os comandos no motor: a pausa chega como evento
/// (`Paused`/`Resumed`), o `Next`/`Prev` trocam a faixa e volume/seek
/// não abandonam a faixa em curso.
#[gpui_kit::test]
async fn controls_drive_the_engine(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    for id in [1, 2] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &track_json(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, &format!("https://cdn-teste/{id}.mp4?token=t1~{id}")),
            ),
        );
    }
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;

    // Pausa: o evento `Paused` chega (o dispositivo foi liberado).
    player.update(cx, |player, cx| player.pause(cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;
    // Retoma.
    player.update(cx, |player, cx| player.resume(cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: false, .. })
    })
    .await;
    // Próxima: a faixa 2 entra em curso.
    player.update(cx, |player, cx| player.next(cx));
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
    // Volta: a faixa 2 está no começo (poucos writes de 93 ms), então o
    // `Prev` recua para a 1 em vez de só recomeçar.
    player.update(cx, |player, cx| player.prev(cx));
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;
    // O toggle pausa; volume e seek mandam os comandos e a faixa segue.
    player.update(cx, |player, cx| player.toggle(cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;
    player.update(cx, |player, cx| player.volume(0.5, cx));
    player.update(cx, |player, cx| player.seek(1.0, cx));
    player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Playing { .. }),
            "volume e seek não abandonam a faixa em curso"
        );
    });
}

/// Trocar o dispositivo reinicia o motor SEM perder a fila: o motor velho
/// cai limpo (a saída dele para), o novo sobe com a fábrica do dispositivo
/// escolhido, a faixa volta PAUSADA na mesma posição com o volume de antes,
/// e o Play toca pela saída NOVA — a velha não escreve mais nada.
#[gpui_kit::test]
async fn device_change_restarts_engine_clean(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    for id in [1, 2] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &track_json(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, &format!("https://cdn-teste/{id}.mp4?token=t1~{id}")),
            ),
        );
    }
    let (old_factory, old_stats) = pacing_factory();
    let (new_factory, new_stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(old_factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    // O restart pede ao maker a fábrica do dispositivo novo (a de teste).
    let asked: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let new_factory = Mutex::new(Some(new_factory));
    let log = Arc::clone(&asked);
    player.update(cx, |player, _| {
        player.with_output_maker(Arc::new(move |device, _options, _report| {
            log.lock().unwrap().push(device.map(str::to_owned));
            Box::new(new_factory.lock().unwrap().take().expect("uma fábrica só"))
        }));
    });

    player.update(cx, |player, cx| {
        player.volume(0.5, cx);
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| player.position_secs() > 0.3)
    })
    .await;
    player.update(cx, |player, cx| player.pause(cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;
    let before = player.read_with(cx, |player, _| player.position_secs());
    let old_frames = old_stats.played_frames();
    assert!(old_frames > 0, "a saída velha tocou antes da troca");
    assert_eq!(old_stats.stops(), 0, "ainda não parou");

    player.update(cx, |player, cx| {
        player.set_output_device(Some("hw:1,0".to_string()), cx)
    });

    assert_eq!(
        *asked.lock().unwrap(),
        [Some("hw:1,0".to_string())],
        "o maker recebeu o dispositivo pedido"
    );
    assert!(old_stats.stops() >= 1, "o motor velho caiu e parou a saída");
    player.read_with(cx, |player, _| {
        assert_eq!(player.audio_device(), Some("hw:1,0"));
        assert!(player.output_state().requested_exclusive);
        assert!((player.volume_level() - 0.5).abs() < f32::EPSILON);
        match player.state() {
            PlayerState::Playing {
                id,
                paused: true,
                position_secs,
                ..
            } => {
                assert_eq!(*id, TrackId(1), "a mesma faixa");
                assert!(
                    (position_secs - before).abs() < 0.5,
                    "mesma posição: {position_secs} vs {before}"
                );
            }
            other => panic!("estado depois da troca: {other:?}"),
        }
    });
    // A fila volta com o contexto (a faixa 2 em *Next up*).
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            player.queue_view().next_up.iter().any(|t| t.id == 2)
        })
    })
    .await;

    // O Play toca pela saída NOVA; a velha não escreve mais.
    player.update(cx, |player, cx| player.resume(cx));
    until(cx, Duration::from_secs(5), || new_stats.played_frames() > 0).await;
    assert_eq!(old_stats.played_frames(), old_frames, "a velha ficou muda");
    player.read_with(cx, |player, _| {
        assert!(matches!(
            player.state(),
            PlayerState::Playing { id, paused: false, .. } if *id == TrackId(1)
        ));
    });
}

/// O buffer e a política de pausa das configurações chegam à fábrica de
/// saída do motor, na largada e no restart por troca de dispositivo; um
/// buffer fora da faixa é ajustado.
#[gpui_kit::test]
async fn buffer_size_applies_to_engine(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    for (saved, release_on_pause, buffer_ms) in [
        (Settings::default().audio_buffer_ms, true, 100),
        (200, false, 200),
        (5_000, true, 500),
        (1, true, 20),
    ] {
        let settings = Settings {
            audio_buffer_ms: saved,
            release_on_pause,
            ..Settings::default()
        };
        let asked: Arc<Mutex<Vec<OutputOptions>>> = Arc::default();
        let log = Arc::clone(&asked);
        let session = session.clone();
        let player = cx.new(|cx| {
            Player::from_settings(
                Arc::new(move |_device, options, _report| {
                    log.lock().unwrap().push(options);
                    Box::new(pacing_factory().0)
                }),
                Arc::new(RejectingFetch),
                Arc::default(),
                session,
                &settings,
                None,
                None,
                cx,
            )
        });
        player.update(cx, |player, cx| {
            player.set_output_device(Some("hw:1,0".to_string()), cx)
        });
        let expected = OutputOptions {
            buffer_ms,
            release_on_pause,
        };
        assert_eq!(*asked.lock().unwrap(), [expected; 2], "salvo: {saved} ms");
    }
}

/// Os Ajustes ao vivo: qualidade, crossfade e saída valem sem
/// recriar o player; repetir o mesmo valor não reinicia o motor.
#[gpui_kit::test]
async fn settings_rows_apply_live_to_player(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let asked: Arc<Mutex<Vec<OutputOptions>>> = Arc::default();
    let log = Arc::clone(&asked);
    let player = cx.new(|cx| {
        Player::from_settings(
            Arc::new(move |_device, options, _report| {
                log.lock().unwrap().push(options);
                Box::new(pacing_factory().0)
            }),
            Arc::new(RejectingFetch),
            Arc::default(),
            session,
            &Settings::default(),
            None,
            None,
            cx,
        )
    });

    // A qualidade: o teto adaptativo recomeça no pedido.
    player.update(cx, |player, cx| player.set_quality(AudioQuality::Low, cx));
    player.read_with(cx, |player, _| {
        assert_eq!(player.quality_for_test(), AudioQuality::Low)
    });
    // O crossfade: segurado no teto e mandado ao motor.
    player.update(cx, |player, cx| player.set_crossfade_secs(99.0, cx));
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.output_state().crossfade_secs,
            crate::settings::MAX_CROSSFADE_SECS
        )
    });
    player.update(cx, |player, cx| player.set_crossfade_secs(0.0, cx));
    player.read_with(cx, |player, _| {
        assert_eq!(player.output_state().crossfade_secs, 0.0)
    });

    // A saída: as opções novas reiniciam o motor com a fila preservada;
    // o mesmo valor não reinicia.
    let next = OutputOptions {
        buffer_ms: 200,
        release_on_pause: false,
    };
    player.update(cx, |player, cx| player.set_output_options(next, cx));
    assert_eq!(asked.lock().unwrap().len(), 2, "só um restart");
    assert_eq!(asked.lock().unwrap()[1], next);
    player.update(cx, |player, cx| player.set_output_options(next, cx));
    assert_eq!(asked.lock().unwrap().len(), 2, "o mesmo valor não reinicia");
}

/// Sair do app para o som antes: a saída é drenada (e a placa exclusiva
/// devolve o mixer) em vez de morrer com o processo.
#[gpui_kit::test]
async fn quit_quiets_the_output(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(200, &track_json(1)),
    );
    server.on(
        "GET",
        "/v1/tracks/1/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(1, "https://cdn-teste/1.mp4?token=t1~1"),
        ),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    until(cx, Duration::from_secs(5), || stats.played_frames() > 0).await;
    assert_eq!(stats.pauses(), 0);

    let flush = player.update(cx, |player, _| player.prepare_quit());
    assert_eq!(stats.pauses(), 1, "a saída já parou quando o quit segue");
    flush.await;
}

/// Política da fase (pular e continuar): a faixa que falha na resolução
/// (404 no catálogo) é pulada com aviso legível e o RESTO da fila toca.
#[gpui_kit::test]
async fn resolution_failure_skips_to_next(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A faixa 1 não existe (o catálogo recusa com 404)…
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(404, r#"{"status":404,"subStatus":404}"#),
    );
    // …e a faixa 2 resolve e toca o fixture.
    server.on(
        "GET",
        "/v1/tracks/2",
        ScriptedResponse::json(200, &track_json(2)),
    );
    server.on(
        "GET",
        "/v1/tracks/2/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(2, "https://cdn-teste/b.mp4?token=t1~b"),
        ),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    // A recusa da faixa 1 aparece como aviso, uma linha só, sem URL…
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => {
            assert_eq!(
                notice, "1 track couldn't be played: TIDAL couldn't find this",
                "{notice}"
            );
            assert!(!notice.contains("http"), "URL vazou: {notice}");
        }
        other => panic!("estado: {other:?}"),
    });
    // …e a faixa 2 toca: o `Started` dela substitui o aviso.
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
    // E os frames chegam à saída falsa (o `Started` vem antes do 1º write).
    until(cx, Duration::from_secs(3), || stats.played_frames() > 0).await;
}

/// Toda a fila falhou na resolução: o motor não recebe `Play` nenhum
/// (nenhuma busca no fetch) e o estado fica no aviso com a razão.
#[gpui_kit::test]
async fn all_failed_shows_notice(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    for id in [1, 2] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":404}"#),
        );
    }
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let fetch = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let player = signed_in_player(cx, &server, Box::new(factory), fetch.clone()).await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => {
            assert!(
                notice.contains("2 tracks couldn't be played"),
                "uma linha com a contagem: {notice}"
            );
            assert!(notice.contains("couldn't find this"), "a razão: {notice}");
            assert!(!notice.contains("http"), "URL vazou: {notice}");
        }
        other => panic!("estado: {other:?}"),
    });
    // Zero buscas: o motor nunca recebeu o `Play` (nunca fila vazia).
    assert_eq!(
        fetch.calls.load(Ordering::SeqCst),
        0,
        "o motor não recebe Play com a fila vazia"
    );
    // E nada muda depois: o estado segue no aviso, nada tocando.
    cx.executor().timer(Duration::from_millis(300)).await;
    player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Notice(_)),
            "sem `Play`, nada entra em curso: {:?}",
            player.state()
        );
    });
}

/// O 429 do stream limita com recuo (o motor segura a faixa com o teto
/// do expirado e honra o `Retry-After`), nunca definitivo; o 4xx segue
/// definitivo. Unitário sobre o mapeamento do fetcher, com servidor
/// local como nos testes do `tidal`.
#[test]
fn stream_429_is_transient_not_permanent() {
    let server = crate::runtime::runtime().block_on(TestServer::start());
    server.on(
        "GET",
        "/stream/a.mp4",
        ScriptedResponse::json(429, "{}").with_header("Retry-After", "7"),
    );
    server.on(
        "GET",
        "/stream/a.mp4",
        ScriptedResponse::json(429, "{}").with_header("Retry-After", "7"),
    );
    server.on(
        "GET",
        "/stream/a.mp4",
        ScriptedResponse::json(403, r#"{"status":403}"#),
    );
    let slot = Arc::new(Mutex::new(None));
    let fetcher = super::TidalFetcher {
        slot: Arc::clone(&slot),
    };
    *slot.lock().expect("slot da api") = Some(test_api(&server));
    let url = format!("{}/stream/a.mp4?token=t1~x", server.base_url());

    // O 429 segura a faixa com o recuo do servidor…
    assert_eq!(
        fetcher.get_bytes(&url),
        Err(FetchError::RateLimited(None)),
        "429 cru do stream limita com recuo"
    );
    // …o encanado viaja com o `Retry-After`, e o 4xx pula.
    assert_eq!(
        fetcher.get_range(&url, 0, &mut |_, _| true),
        Err(FetchError::RateLimited(Some(Duration::from_secs(7)))),
        "429 com Retry-After honra o pedido"
    );
    assert_eq!(
        fetcher.get_bytes(&url),
        Err(FetchError::Permanent("TIDAL answered with HTTP 403".into()))
    );
}

/// O 429 do playbackinfo vira `RateLimited` com o `Retry-After` do
/// servidor (o motor segura com o teto do expirado), nunca transitório
/// sem prazo.
#[gpui_kit::test]
async fn resolver_429_vira_rate_limited(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(200, &track_json(1)),
    );
    // O cliente re-tenta o 429 (3 tentativas, honrando o pedido): as três
    // respostas limitam para esgotar as tentativas e provar o erro final.
    for _ in 0..3 {
        server.on(
            "GET",
            "/v1/tracks/1/playbackinfopostpaywall",
            ScriptedResponse::json(429, "{}").with_header("Retry-After", "7"),
        );
    }
    let restoring = Arc::new(AtomicBool::new(false));
    let resolver = Arc::new(super::LibraryResolver {
        slot: Arc::new(Mutex::new(Some(test_api(&server)))),
        adaptive: Arc::new(Mutex::new(AdaptiveQuality::new(AudioQuality::Lossless))),
        restoring: Arc::clone(&restoring),
        local: Arc::new(Mutex::new(None)),
        content: Arc::new(Mutex::new(NO_EXPLICIT)),
        videos: Arc::new(Mutex::new(HashSet::new())),
        manifests: Arc::new(Mutex::new(HashMap::new())),
        audio_cache: None,
        pending: Arc::new(Mutex::new(HashMap::new())),
        video_quality: Arc::new(Mutex::new(super::VideoQuality::default())),
    });
    let saida = thread::spawn({
        let resolver = Arc::clone(&resolver);
        move || {
            resolver.resolve(&tidalgpui_engine::Track {
                id: 1,
                title: String::new(),
                artist: String::new(),
                duration_secs: 369,
                isrc: None,
                artist_ids: Vec::new(),
            })
        }
    })
    .join()
    .expect("thread do resolve");
    assert!(
        matches!(
            saida,
            Err(FetchError::RateLimited(Some(prazo))) if prazo == Duration::from_secs(7)
        ),
        "429 com Retry-After: 7 limita com o prazo do servidor: {saida:?}"
    );
}

/// O play novo que falha inteiro PÁRA a fila velha que tocava: o motor
/// recebe `Stop` (a saída registra a parada) e o estado fica no aviso do
/// novo pedido, nada em curso.
#[gpui_kit::test]
async fn all_failed_play_stops_the_old_queue(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A faixa 2 toca (catálogo + BTS + fixture)…
    server.on(
        "GET",
        "/v1/tracks/2",
        ScriptedResponse::json(200, &track_json(2)),
    );
    server.on(
        "GET",
        "/v1/tracks/2/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(2, "https://cdn-teste/b.mp4?token=t1~b"),
        ),
    );
    // …e a faixa 1, do play seguinte, não existe no catálogo.
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(404, r#"{"status":404,"subStatus":404}"#),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(2)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    // O play seguinte pede só a faixa que falha: a fila velha PARA…
    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    until(cx, Duration::from_secs(3), || stats.stops() >= 1).await;
    // …e o estado fica no aviso do novo pedido — nada em curso, e o
    // `Stopped` do motor não apaga o aviso que explica a parada.
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => {
            assert_eq!(
                notice, "1 track couldn't be played: TIDAL couldn't find this",
                "{notice}"
            );
        }
        other => panic!("estado: {other:?}"),
    });
    assert!(stats.stops() >= 1, "o motor recebeu o Stop do play novo");
}

/// O play report é ligado pela entidade Player: quando a faixa 1 termina
/// (o play da 2 começa), a listen dela cai na fila em disco
/// (`play-reports.json`) com o payload v2 (contexto `list:` → TRACK) e no
/// log local (`listens.jsonl`).
#[gpui_kit::test]
async fn play_report_queues_the_finished_listen(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    for id in [1u64, 2] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &track_json(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, &format!("https://cdn-teste/{id}.mp4?token=t1~{id}")),
            ),
        );
    }
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    player.update(cx, |player, _| {
        player.with_reporter(dir.path().to_path_buf(), true)
    });

    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // A posição anda um pouco (o trecho ouvido conta na listen).
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| match player.state() {
            PlayerState::Playing { position_secs, .. } => *position_secs > 0.0,
            _ => false,
        })
    })
    .await;
    // O play seguinte começa a faixa 2: a listen da 1 termina e é enfileirada.
    player.update(cx, |player, cx| player.play_ids(&[TrackId(2)], cx));
    let queue_path = dir.path().join("play-reports.json");
    until(cx, Duration::from_secs(5), || queue_path.exists()).await;

    let text = std::fs::read_to_string(&queue_path).expect("fila em disco");
    let file: serde_json::Value = serde_json::from_str(&text).expect("json");
    let events = file["events"].as_array().expect("events");
    assert_eq!(events.len(), 1, "uma listen terminada = um evento: {text}");
    assert_eq!(events[0]["name"], "playback_session");
    assert_eq!(events[0]["user_id"], 12_345_678, "evento por conta");
    let body = &events[0]["body"];
    assert_eq!(body["group"], "play_log");
    assert_eq!(body["version"], 2);
    let payload = &body["payload"];
    assert_eq!(payload["actualProductId"], "1");
    assert_eq!(payload["sourceType"], "TRACK", "contexto list: → TRACK");
    assert_eq!(payload["sourceId"], "1");
    assert_eq!(payload["actualQuality"], "HIGH");
    assert_eq!(payload["actions"][0]["actionType"], "PLAYBACK_START");
    assert_eq!(payload["actions"][1]["actionType"], "PLAYBACK_STOP");

    let listens = std::fs::read_to_string(dir.path().join("listens.jsonl")).expect("log local");
    assert_eq!(
        listens.lines().count(),
        1,
        "a listen também vai ao log local"
    );
}

// ===================== Qualidade adaptativa entre faixas =================

#[test]
fn suggestion_applies_to_next_track_only() {
    let mut quality = AdaptiveQuality::new(AudioQuality::Lossless);
    // O manifesto da faixa corrente foi resolvido com a qualidade pedida —
    // a sugestão chega no FIM dela e não pode tocar nesse manifesto.
    let current = quality.next();
    assert_eq!(current, AudioQuality::Lossless);
    quality.apply(SuggestedQuality::Down);
    // A PRÓXIMA resolução (a faixa seguinte) usa o degrau abaixo…
    assert_eq!(quality.next(), AudioQuality::High);
    // …e o que a corrente já resolveu continua igual.
    assert_eq!(current, AudioQuality::Lossless);
}

#[test]
fn suggestion_never_above_requested() {
    // Pedida High: a sugestão Up não inventa Lossless.
    let mut quality = AdaptiveQuality::new(AudioQuality::High);
    assert!(
        !quality.apply(SuggestedQuality::Up),
        "no teto não há mudança"
    );
    assert_eq!(quality.next(), AudioQuality::High);
    // Vindo de baixo, sobe no máximo até a pedida.
    assert!(quality.apply(SuggestedQuality::Down));
    assert_eq!(quality.next(), AudioQuality::Low);
    assert!(quality.apply(SuggestedQuality::Up));
    assert_eq!(quality.next(), AudioQuality::High);
    assert!(!quality.apply(SuggestedQuality::Up), "preso na pedida");
    assert_eq!(quality.next(), AudioQuality::High, "teto da pedida");
}

#[test]
fn suggestion_never_below_low() {
    let mut quality = AdaptiveQuality::new(AudioQuality::HiResLossless);
    for _ in 0..8 {
        quality.apply(SuggestedQuality::Down);
    }
    assert_eq!(quality.next(), AudioQuality::Low, "Low é o piso");
    // Keep não move nada.
    assert!(!quality.apply(SuggestedQuality::Keep));
    assert_eq!(quality.next(), AudioQuality::Low);
}

// ===================== Bloqueios (regra 13) e filtro (regra 14) ==========

/// O caminho das listas de bloqueio da conta das fixtures.
const BLOCK_ARTISTS: &str = "/v1/users/12345678/blocks/artists";
const BLOCK_TRACKS: &str = "/v1/users/12345678/blocks/tracks";

/// A página vazia de uma lista de bloqueio.
const EMPTY_BLOCKS: &str = r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#;

/// Serve as duas listas de bloqueio vazias (a leitura da sessão).
fn serve_block_lists(server: &TestServer, artists: &str, tracks: &str) {
    server.on("GET", BLOCK_ARTISTS, ScriptedResponse::json(200, artists));
    server.on("GET", BLOCK_TRACKS, ScriptedResponse::json(200, tracks));
}

fn serve_empty_block_lists(server: &TestServer) {
    serve_block_lists(server, EMPTY_BLOCKS, EMPTY_BLOCKS);
}

/// A página da lista de faixas com os ids dados (o `{item:{id}}`).
fn blocked_tracks_json(ids: &[u64]) -> String {
    let items = ids
        .iter()
        .map(|id| format!(r#"{{"item":{{"id":{id}}}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{items}]}}"#,
        ids.len()
    )
}

/// O catálogo da faixa com os rótulos de conteúdo (regra 14).
fn track_json_flags(id: u64, explicit: bool, ai: bool) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":369,"explicit":{explicit},"ai":{ai},"artists":[{{"id":8847,"name":"Artista"}}]}}"#
    )
}

/// A faixa do `model` que as tabelas entregam.
fn model_track(id: u64, explicit: bool, ai: bool) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Faixa {id}"),
        version: None,
        duration_secs: 369,
        track_number: 1,
        volume_number: 1,
        explicit,
        ai,
        artists: vec![ArtistRef {
            id: ArtistId(8847),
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

/// Prepara as duas faixas do cenário e o cenário do catálogo/playback.
fn serve_two_tracks(server: &TestServer, first: &str, second: &str) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on("GET", "/v1/tracks/1", ScriptedResponse::json(200, first));
    server.on(
        "GET",
        "/v1/tracks/1/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(1, "https://cdn-teste/1.mp4?token=t1~1"),
        ),
    );
    server.on("GET", "/v1/tracks/2", ScriptedResponse::json(200, second));
    server.on(
        "GET",
        "/v1/tracks/2/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(2, "https://cdn-teste/2.mp4?token=t1~2"),
        ),
    );
}

async fn test_player(
    cx: &mut TestAppContext,
    server: &TestServer,
    factory: Box<dyn OutputFactory>,
) -> Entity<Player> {
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    signed_in_player(
        cx,
        server,
        factory,
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await
}

/// (regra 13) Bloquear a faixa que toca a passa NA HORA (`Next`), antes de
/// o TIDAL responder; a recusa da escrita restaura o estado e o motor
/// recebe o conjunto antigo de novo (a faixa volta a tocar num contexto
/// sem nome).
#[gpui_kit::test]
async fn optimistic_block_skips_and_restore_on_refusal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    // O TIDAL recusa a escrita (400): nada de retry de 5xx no caminho.
    server.on(
        "POST",
        BLOCK_TRACKS,
        ScriptedResponse::json(400, r#"{"status":400,"subStatus":400}"#),
    );
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;

    player.update(cx, |player, cx| player.block_track(TrackId(1), cx));
    // Otimista: o conjunto já a bloqueia — e o `Next` a passa agora.
    player.read_with(cx, |player, _| {
        assert!(
            player.blocked().tracks.contains(&1),
            "o bloqueio vale antes da resposta: {:?}",
            player.blocked()
        );
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;

    // A recusa chega: o estado anterior volta (o rótulo do menu também).
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| !player.blocked().tracks.contains(&1))
    })
    .await;

    // O motor recebeu o conjunto restaurado: um contexto sem nome com a
    // faixa 1 de novo a toca (a fila não a passa mais).
    player.read_with(cx, |player, _| {
        assert!(!player.track_blocked(TrackId(1)), "o rótulo voltou");
    });
    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;

    let posts: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST" && request.path.starts_with(BLOCK_TRACKS))
        .collect();
    assert_eq!(posts.len(), 1, "uma escrita só: {posts:?}");
}

/// (regra 13) As listas lidas na entrada da sessão alimentam o `SetBlocked`:
/// um contexto sem nome começa na primeira faixa que não está bloqueada.
#[gpui_kit::test]
async fn blocked_never_autoplays(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_block_lists(&server, EMPTY_BLOCKS, &blocked_tracks_json(&[1]));
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    // A leitura da sessão chega e sincroniza o motor.
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| player.blocked().tracks.contains(&1))
    })
    .await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing { id, .. } => assert_eq!(*id, TrackId(2)),
        other => panic!("estado: {other:?}"),
    });
}

/// (regra 13) Um contexto sem faixa nomeada começa na primeira DESBLOQUEADA
/// — o bloqueio feito no app (otimista) já está no motor quando o load
/// chega.
#[gpui_kit::test]
async fn unnamed_start_skips_blocked(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    server.on("POST", BLOCK_TRACKS, ScriptedResponse::json(201, "{}"));
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| player.block_track(TrackId(1), cx));
    player.read_with(cx, |player, _| {
        assert!(player.blocked().tracks.contains(&1), "otimista")
    });

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
}

/// (regra 14) Com explícito desligado a linha fica cinza e a faixa não
/// entra no play nem no Add to queue; a permitida segue normal.
#[gpui_kit::test]
async fn explicit_filter_greys_and_skips(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    serve_two_tracks(
        &server,
        &track_json_flags(1, true, false),
        &track_json_flags(2, false, false),
    );
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    let explicit = model_track(1, true, false);
    let clean = model_track(2, false, false);
    player.update(cx, |player, cx| {
        player.set_content_filter(
            ContentFilter {
                explicit: false,
                ai: true,
            },
            cx,
        )
    });
    player.read_with(cx, |player, cx| {
        assert!(player.row_greyed(&explicit, cx), "a linha E fica cinza");
        assert!(!player.row_greyed(&clean, cx), "a limpa fica normal");
    });

    // Add to queue: só a permitida entra na fila manual.
    player.update(cx, |player, cx| {
        player.queue_track(&explicit, cx);
        player.queue_track(&clean, cx);
    });
    // O drop na barra passa pelo MESMO portão de conteúdo: o veredito
    // falso da faixa barrada não entra na fila manual.
    player.update(cx, |player, cx| {
        player.queue_engine_track(
            tidalgpui_engine::Track {
                id: 1,
                title: "Faixa 1".into(),
                artist: "Artista".into(),
                duration_secs: 369,
                isrc: None,
                artist_ids: vec![8847],
            },
            false,
            cx,
        );
    });
    let queued = player.read_with(cx, |player, _| player.snapshot().queued);
    assert_eq!(queued.len(), 1, "só a limpa entrou: {queued:?}");
    assert_eq!(queued[0].id, 2);

    // Play start: a explícita é recusada (o manifesto buscado em
    // paralelo é descartado) e a limpa toca.
    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;

    // Efeito imediato: com tudo permitido a explícita entra na fila manual;
    // desligar a tira dela na hora, e religar a devolve.
    player.update(cx, |player, cx| {
        player.pause(cx);
        player.set_content_filter(ContentFilter::default(), cx);
        player.queue_track(&explicit, cx);
    });
    let waiting = |cx: &mut TestAppContext| -> Vec<u64> {
        player.read_with(cx, |player, _| {
            let queued = player.whole_queue().queued;
            queued.iter().map(|track| track.id).collect()
        })
    };
    assert!(waiting(cx).contains(&1), "{:?}", waiting(cx));
    player.update(cx, |player, cx| player.set_content_filter(NO_EXPLICIT, cx));
    assert!(!waiting(cx).contains(&1), "barrada fora da fila");
    player.update(cx, |player, cx| {
        player.set_content_filter(ContentFilter::default(), cx)
    });
    assert!(waiting(cx).contains(&1), "religar devolve");
}

const NO_EXPLICIT: ContentFilter = ContentFilter {
    explicit: false,
    ai: true,
};

/// (regra 14) Desligar o filtro com um contexto já carregado: a faixa
/// barrada que toca passa na hora, e as barradas saem do *Next up* — com e
/// sem shuffle; religar as devolve.
#[gpui_kit::test]
async fn explicit_grey_and_skipped_everywhere(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    serve_two_tracks(
        &server,
        &track_json_flags(1, true, false),
        &track_json_flags(2, false, false),
    );
    serve_flagged(&server, 3, true);
    serve_flagged(&server, 4, false);
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2), TrackId(3), TrackId(4)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;
    player.update(cx, |player, cx| {
        player.pause(cx);
        player.set_content_filter(NO_EXPLICIT, cx);
    });
    // A barrada que tocava passa na hora (pausado, a seguinte nasce
    // pausada, como num Next).
    player.read_with(cx, |player, _| {
        let current = player.whole_queue().current.map(|track| track.id);
        assert_eq!(current, Some(2));
    });
    let next_up = |cx: &mut TestAppContext| -> Vec<u64> {
        player.read_with(cx, |player, _| {
            let next = player.whole_queue().next_up;
            next.iter().map(|track| track.id).collect()
        })
    };
    assert_eq!(next_up(cx), vec![4]);
    player.update(cx, |player, cx| player.set_shuffle(true, cx));
    assert!(!next_up(cx).contains(&3), "{:?}", next_up(cx));
    assert!(!next_up(cx).contains(&1), "{:?}", next_up(cx));
    player.update(cx, |player, cx| {
        player.set_shuffle(false, cx);
        player.set_content_filter(ContentFilter::default(), cx);
    });
    assert_eq!(next_up(cx), vec![3, 4]);
}

/// (regra 14) O filtro trocado enquanto o contexto resolve vale para o que
/// ainda chega.
#[gpui_kit::test]
async fn a_filter_change_during_resolution_still_holds(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    server.on(
        "GET",
        "/v1/tracks/3",
        ScriptedResponse::json(200, &track_json_flags(3, true, false))
            .with_delay(Duration::from_millis(400)),
    );
    server.on(
        "GET",
        "/v1/tracks/3/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(3, "https://cdn-teste/3.mp4?token=t1~3"),
        ),
    );
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(2), TrackId(3), TrackId(1)], cx)
    });
    until(cx, Duration::from_secs(3), || {
        !hits(&server, "GET", "/v1/tracks/3").is_empty()
    })
    .await;
    player.update(cx, |player, cx| player.set_content_filter(NO_EXPLICIT, cx));
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
    player.read_with(cx, |player, _| {
        let next: Vec<u64> = player
            .whole_queue()
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(next, vec![1]);
    });
}

/// (regra 14) O caminho online do motor (a resolução na hora de tocar)
/// aplica o filtro ANTES de pedir o manifesto — vale para o que entrou na
/// fila sem rótulo (sessão restaurada, arraste); a cópia guardada idem.
#[gpui_kit::test]
async fn the_engine_resolver_applies_the_content_filter(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_two_tracks(
        &server,
        &track_json_flags(1, true, false),
        &track_json_flags(2, false, false),
    );
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let store = local_store_with(
        state.path(),
        5,
        &bytes,
        AudioQuality::Lossless,
        "Explicit Local",
        true,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "5"), 0),
        8847,
        "",
    )
    .await;
    let restoring = Arc::new(AtomicBool::new(false));
    let resolver = Arc::new(super::LibraryResolver {
        slot: Arc::new(Mutex::new(Some(test_api(&server)))),
        adaptive: Arc::new(Mutex::new(AdaptiveQuality::new(AudioQuality::Lossless))),
        restoring: Arc::clone(&restoring),
        local: Arc::new(Mutex::new(Some(store))),
        content: Arc::new(Mutex::new(NO_EXPLICIT)),
        videos: Arc::new(Mutex::new(HashSet::new())),
        manifests: Arc::new(Mutex::new(HashMap::new())),
        audio_cache: None,
        pending: Arc::new(Mutex::new(HashMap::new())),
        video_quality: Arc::new(Mutex::new(super::VideoQuality::default())),
    });
    // O resolve bloqueia a thread do motor: aqui, uma thread à parte.
    let resolve = {
        let resolver = Arc::clone(&resolver);
        move |id: u64| {
            let resolver = Arc::clone(&resolver);
            thread::spawn(move || {
                resolver.resolve(&tidalgpui_engine::Track {
                    id,
                    title: String::new(),
                    artist: String::new(),
                    duration_secs: 369,
                    isrc: None,
                    artist_ids: Vec::new(),
                })
            })
            .join()
            .expect("thread do resolve")
        }
    };
    let refused = |result: Result<ManifestSpec, FetchError>| match result {
        Err(FetchError::Permanent(reason)) => reason,
        Err(other) => panic!("esperava a recusa: {other:?}"),
        Ok(_) => panic!("a faixa barrada resolveu"),
    };
    assert_eq!(refused(resolve(1)), "explicit content is turned off");
    assert!(hits(&server, "GET", "/v1/tracks/1/playbackinfopostpaywall").is_empty());
    assert!(resolve(2).is_ok(), "a limpa resolve");
    assert_eq!(refused(resolve(5)), "explicit content is turned off");
    assert!(
        hits(&server, "GET", "/v1/tracks/5").is_empty(),
        "a cópia se recusa sem rede"
    );
    // Na janela da restauração a recusa segura (o contexto ainda vem).
    restoring.store(true, Ordering::SeqCst);
    assert!(matches!(resolve(1), Err(FetchError::Transient)));
}

/// Uma escrita da conta que saiu não mexe no que vem depois.
#[gpui_kit::test]
async fn a_stale_block_answer_never_touches_the_next_account(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "POST",
        BLOCK_TRACKS,
        ScriptedResponse::json(201, "{}").with_delay(Duration::from_millis(300)),
    );
    let session = signed_in_session(cx, &server).await;
    let player = cx.new(|cx| {
        Player::with_parts(
            Box::new(pacing_factory().0),
            Arc::new(RejectingFetch),
            session.clone(),
            AudioQuality::Lossless,
            cx,
        )
    });
    player.update(cx, |player, cx| player.block_track(TrackId(9), cx));
    until(cx, Duration::from_secs(3), || {
        !hits(&server, "POST", BLOCK_TRACKS).is_empty()
    })
    .await;
    session.update(cx, |session, cx| session.sign_out(cx));
    cx.run_until_parked();
    for _ in 0..50 {
        cx.run_until_parked();
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    player.read_with(cx, |player, _| {
        assert!(
            !player.blocked().tracks.contains(&9),
            "{:?}",
            player.blocked()
        );
    });
}

/// Os pedidos de um método ao caminho exato (sem a query).
fn hits(server: &TestServer, method: &str, path: &str) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == method && request.path.split('?').next() == Some(path))
        .map(|request| request.path)
        .collect()
}

fn serve_flagged(server: &TestServer, id: u64, explicit: bool) {
    server.on(
        "GET",
        &format!("/v1/tracks/{id}"),
        ScriptedResponse::json(200, &track_json_flags(id, explicit, false)),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(id, &format!("https://cdn-teste/{id}.mp4?token=t1~{id}")),
        ),
    );
}

/// (regra 14 + regra 9) O restore reaplica o filtro de conteúdo: uma
/// faixa explícita salva ANTES de o ouvinte desligar E não volta na fila
/// (a limpa ao lado volta).
#[gpui_kit::test]
async fn restore_fetch_applies_the_content_filter(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(200, &track_json_flags(1, true, false)),
    );
    server.on(
        "GET",
        "/v1/tracks/2",
        ScriptedResponse::json(200, &track_json_flags(2, false, false)),
    );
    let api = test_api(&server);
    let fetched = crate::runtime::spawn(async move {
        super::fetch_context(
            &api,
            ContentFilter {
                explicit: false,
                ai: true,
            },
            "list:1,2",
            super::Needed::default(),
        )
        .await
    })
    .await
    .expect("fetch do contexto");
    let ids: Vec<u64> = fetched.tracks.iter().map(|track| track.id.0).collect();
    assert_eq!(ids, vec![2], "a explícita salva não volta no restore");
}

/// (regra 13) As listas são lidas UMA vez por sessão: nem o render, nem
/// uma notificação da sessão da mesma conta, pedem de novo.
#[gpui_kit::test]
async fn block_lists_read_once_per_session(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    until(cx, Duration::from_secs(3), || {
        let requests = server.requests();
        requests
            .iter()
            .filter(|request| request.path.starts_with(BLOCK_ARTISTS))
            .count()
            >= 1
            && requests
                .iter()
                .filter(|request| request.path.starts_with(BLOCK_TRACKS))
                .count()
                >= 1
    })
    .await;

    // Pedir de novo (o seam que o app chama) não relê; a sessão da mesma
    // conta também não limpa/relê.
    player.update(cx, |player, cx| {
        player.start_block_read(cx);
        player.start_block_read(cx);
        player.session_changed(cx);
    });
    cx.executor().timer(Duration::from_millis(100)).await;

    let requests = server.requests();
    let artists = requests
        .iter()
        .filter(|request| request.path.starts_with(BLOCK_ARTISTS))
        .count();
    let tracks = requests
        .iter()
        .filter(|request| request.path.starts_with(BLOCK_TRACKS))
        .count();
    assert_eq!(artists, 1, "uma leitura de artistas por sessão");
    assert_eq!(tracks, 1, "uma leitura de faixas por sessão");
}

/// (regra 13) "Don't play this" na faixa que toca: bloqueia e passa na
/// hora, com a escrita indo ao TIDAL em paralelo.
#[gpui_kit::test]
async fn dont_play_this_skips_at_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_empty_block_lists(&server);
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    server.on("POST", BLOCK_TRACKS, ScriptedResponse::json(201, "{}"));
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;

    player.update(cx, |player, cx| player.dont_play_this(cx));
    player.read_with(cx, |player, _| {
        assert!(player.blocked().tracks.contains(&1), "bloqueada na hora");
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;
    until(cx, Duration::from_secs(3), || {
        server
            .requests()
            .iter()
            .filter(|request| request.method == "POST" && request.path.starts_with(BLOCK_TRACKS))
            .count()
            == 1
    })
    .await;
}

/// (regra 13) A escrita de artista é uma por vez: o desejo mais novo espera
/// a resposta da primeira e é enviado depois (o estado otimista mostra o
/// último desde já).
#[test]
fn one_write_per_artist_newer_wish_waits() {
    use crate::blocks::Blocks;

    let mut blocks = Blocks::default();
    let target = BlockTarget::Artist(ArtistId(7));
    assert!(blocks.want(target, true));
    assert!(blocks.is_blocked(target), "o primeiro aparece já");
    assert!(!blocks.want(target, false), "a primeira ainda viaja");
    assert!(!blocks.is_blocked(target), "o último desejo manda");
    assert_eq!(blocks.written(target, true, true), Some(false));
    assert_eq!(blocks.written(target, false, true), None);
    assert!(!blocks.for_queue().artists.contains(&7));
}

/// (autoplay, queue.md §76-77 + Task 12) A exaustão do contexto pede a rádio
/// da semente e a resposta continua a fila com a estação como contexto — a
/// estação da página de rádio emenda a próxima mistura no fim sozinha.
#[gpui_kit::test]
async fn need_autoplay_answers_station_context(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/tracks/99/radio",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":2,"items":[
                {"id":101,"title":"Radio A","duration":200,"artists":[{"id":8847,"name":"Artista"}]},
                {"id":102,"title":"Radio B","duration":210,"artists":[{"id":8847,"name":"Artista"}]}
            ]}"#,
        ),
    );
    // A estação continua tocando: os manifestos das faixas dela resolvem
    // no runtime (o fetch falso serve o fixture para qualquer URL).
    for id in [101, 102] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, "https://cdn-teste/radio.mp4?token=t1~x"),
            ),
        );
    }
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    // O motor exauriu na faixa 99: a semente dela pede a rádio.
    let seed = tidalgpui_engine::Track {
        id: 99,
        title: "Seed".into(),
        artist: "Artista".into(),
        duration_secs: 200,
        isrc: None,
        artist_ids: vec![8847],
    };
    player.update(cx, |player, cx| {
        player.apply(tidalgpui_engine::Event::NeedAutoplay { seed }, cx);
    });
    // A estação vira o contexto da fila (e a fila continua nela: a
    // primeira da estação toca).
    let mut last = String::new();
    for _ in 0..400 {
        let current = player.read_with(cx, |player, _| player.queue_view().context_uri.clone());
        if current == "tidal:station:track:99" {
            let playing = player.read_with(cx, |player, _| match player.state() {
                PlayerState::Playing { id, .. } => Some(id.0),
                _ => None,
            });
            if playing == Some(101) {
                return;
            }
            last = format!("station ok, playing={playing:?}");
        } else {
            last = current;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o autoplay não continuou a estação: {last:?}");
}

/// Autoplay desligado: a exaustão do contexto não pede rádio — a
/// fila para no fim em vez de continuar numa estação.
#[gpui_kit::test]
async fn autoplay_off_leaves_queue_ended(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;
    player.update(cx, |player, cx| player.set_autoplay(false, cx));
    assert!(
        !player.read_with(cx, |player, _| player.autoplay()),
        "o player recebeu o desligar"
    );

    // O motor exauriu na faixa 99, mas sem autoplay nada se pede.
    let seed = tidalgpui_engine::Track {
        id: 99,
        title: "Seed".into(),
        artist: "Artista".into(),
        duration_secs: 200,
        isrc: None,
        artist_ids: vec![8847],
    };
    player.update(cx, |player, cx| {
        player.apply(tidalgpui_engine::Event::NeedAutoplay { seed }, cx)
    });
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        assert_ne!(
            player.queue_view().context_uri,
            "tidal:station:track:99",
            "sem autoplay, nenhuma estação entra"
        );
        assert!(
            !matches!(player.state(), PlayerState::Playing { .. }),
            "sem autoplay, nada começa a tocar"
        );
    });
}

/// O catálogo e o `playbackinfo` de UMA faixa de contexto; `delay` atrasa
/// a resposta do catálogo (a resolução da página inteira fica presa nela).
fn serve_context_track(server: &TestServer, id: u64, delay: Option<Duration>) {
    let mut catalog = ScriptedResponse::json(200, &track_json(id));
    if let Some(delay) = delay {
        catalog = catalog.with_delay(delay);
    }
    server.on("GET", &format!("/v1/tracks/{id}"), catalog);
    server.on(
        "GET",
        &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(id, &format!("https://cdn-teste/{id}.mp4?token=t1~{id}")),
        ),
    );
}

/// (§21-44) A linha clicada numa lista longa começa ANTES de o resto do
/// contexto resolver: o motor recebe só ela (`Load` cedo) e o manifesto
/// buscado é o dela; o `Place` das outras chega depois. O contexto real
/// (`tidal:album:9`) já nomeia "Playing from" desde o começo.
#[gpui_kit::test]
async fn play_from_row_starts_immediately(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let ids: Vec<TrackId> = (0..45).map(|index| TrackId(100_000 + index)).collect();
    // A faixa seguinte à clicada segura a fase 2: o contexto não pode
    // chegar antes do `Started` da linha 40.
    for (index, &id) in ids.iter().enumerate() {
        let delay = (index == 41).then_some(Duration::from_millis(500));
        serve_context_track(&server, id.0, delay);
    }
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let fetches = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::clone(&fetches) as Arc<dyn Fetch>,
    )
    .await;

    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::Album(AlbumId(9)),
            Some("Long Album".into()),
            &ids,
            StartAt::Index(40),
            cx,
        )
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == ids[40]),
    )
    .await;

    // Só o manifesto da clicada foi buscado, e o resto do contexto ainda
    // não chegou (a faixa 41 está atrasada na fase 2).
    assert_eq!(
        fetches.calls.load(Ordering::SeqCst),
        1,
        "o som começou sem resolver a lista inteira"
    );
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.queue_view().context_uri,
            "tidal:album:9",
            "o contexto real nomeia desde o começo"
        );
        assert_eq!(player.playing_from_name(), Some("Long Album"));
        assert!(
            player.queue_view().next_up.is_empty(),
            "o resto do contexto ainda não chegou"
        );
    });

    // A fase 2 termina: o contexto chega em volta da clicada e o Next up
    // é o resto da lista, na ordem.
    until(cx, Duration::from_secs(10), || {
        player.read_with(cx, |player, _| player.queue_view().next_up.len() == 4)
    })
    .await;
    player.read_with(cx, |player, _| {
        let next: Vec<u64> = player
            .queue_view()
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(next, ids[41..].iter().map(|id| id.0).collect::<Vec<_>>());
    });
}

/// O painel e o play report leem o contexto REAL e o nome que a página
/// carregou: um play de álbum nomeia `album:<id>` com o título, não um
/// `list:` nem o rótulo genérico.
#[gpui_kit::test]
async fn playing_from_names_the_context(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let ids = [TrackId(201), TrackId(202), TrackId(203)];
    for &id in &ids {
        serve_context_track(&server, id.0, None);
    }
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::Album(AlbumId(9)),
            Some("Abbey Road".into()),
            &ids,
            StartAt::Beginning,
            cx,
        )
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == ids[0]),
    )
    .await;
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            player.queue_view().context_uri == "tidal:album:9"
        })
    })
    .await;
    player.read_with(cx, |player, _| {
        assert_eq!(player.playing_from_name(), Some("Abbey Road"));
        assert_eq!(
            crate::play_report::source(&player.queue_view().context_uri),
            ("ALBUM", "9".to_string()),
            "o report sai com a fonte real, não TRACK"
        );
    });
}

/// (§21-44) As páginas que chegam depois do play juntam à fila: o
/// contexto é o da lista, e `extend_context` acrescenta as faixas novas
/// no fim da ordem (sem duplicar as que já estavam).
#[gpui_kit::test]
async fn context_feeds_late_pages(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let ids = [TrackId(301), TrackId(302), TrackId(303)];
    for &id in &ids {
        serve_context_track(&server, id.0, None);
    }
    serve_context_track(&server, 304, None);
    serve_context_track(&server, 305, None);
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::Album(AlbumId(7)),
            None,
            &ids,
            StartAt::Beginning,
            cx,
        )
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| player.queue_view().next_up.len() == 2)
    })
    .await;

    // A janela seguinte da lista chega depois do play.
    player.update(cx, |player, _| {
        player.extend_context(vec![
            model_track(304, false, false),
            model_track(305, false, false),
        ])
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| player.queue_view().next_up.len() == 4)
    })
    .await;
    player.read_with(cx, |player, _| {
        let next: Vec<u64> = player
            .queue_view()
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(next, [302, 303, 304, 305]);
    });
}

/// A rádio continua a estação como contexto (`tidal:station:…`) e o play
/// report usa a SEMENTE; uma lista sem página continua `list:<ids>` e
/// `TRACK`. O contexto real das páginas não engoliu os dois.
#[gpui_kit::test]
async fn radio_keeps_list_context(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_context_track(&server, 401, None);
    serve_context_track(&server, 402, None);
    let player = test_player(cx, &server, Box::new(pacing_factory().0)).await;

    let station = vec![
        model_track(401, false, false),
        model_track(402, false, false),
    ];
    player.update(cx, |player, cx| {
        player.play_station("tidal:station:track:401".into(), &station, cx)
    });
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(401))
    })
    .await;
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.queue_view().context_uri,
            "tidal:station:track:401",
            "a estação segue sendo o contexto"
        );
        assert!(
            player.playing_from_name().is_none(),
            "a estação não usa o título de uma página"
        );
        assert_eq!(
            crate::play_report::source(&player.queue_view().context_uri),
            ("TRACK", "401".to_string()),
            "a semente da estação é a fonte"
        );
    });

    // Uma lista sem página (rádio/sugestões) continua `list:`.
    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::List,
            None,
            &[TrackId(402)],
            StartAt::Beginning,
            cx,
        )
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            player.queue_view().context_uri == "list:402"
        })
    })
    .await;
    player.read_with(cx, |player, _| {
        assert_eq!(
            crate::play_report::source(&player.queue_view().context_uri),
            ("TRACK", "402".to_string())
        );
    });
}

/// O quit manda o flush do play report pelo runtime tokio do app: o
/// executor do GPUI não tem contexto tokio, e o `tokio::time::timeout` do
/// `shutdown` chamado dali panicava ("no reactor running") na saída.
#[gpui_kit::test]
async fn quit_flushes_report_outside_tokio_context(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("dir de state do teste");
    let _player = crate::mpris::tests::player_in(cx, Some(dir.path().to_path_buf()));

    cx.update(|cx| cx.shutdown());
}

/// Uma página de `albums/{id}/tracks` com as faixas dadas.
fn album_page_json(offset: u32, limit: u32, total: u32, ids: &[u64]) -> String {
    let items = ids
        .iter()
        .map(|&id| track_json(id))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"limit":{limit},"offset":{offset},"totalNumberOfItems":{total},"items":[{items}]}}"#
    )
}

const ALBUM_PAGES: &str = "/v1/albums/9/tracks";

/// Os avisos publicados, como a shell os publica.
fn install_toasts(cx: &mut TestAppContext) -> Entity<Toasts> {
    let toasts = cx.new(|_| Toasts::default());
    cx.update(|cx| crate::shell::toast::install(&toasts, cx));
    toasts
}

fn queued_ids(cx: &mut TestAppContext, player: &Entity<Player>) -> Vec<u64> {
    player.read_with(cx, |player, _| {
        player
            .queue_view()
            .queued
            .iter()
            .map(|track| track.id)
            .collect()
    })
}

/// Deixa o runtime da rede e o motor andarem.
async fn settle(cx: &mut TestAppContext) {
    for _ in 0..30 {
        cx.run_until_parked();
        cx.executor().timer(Duration::from_millis(10)).await;
    }
}

async fn catalog_player(cx: &mut TestAppContext, server: &TestServer) -> Entity<Player> {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(server);
    test_player(cx, server, Box::new(pacing_factory().0)).await
}

/// (queue.md regra 2) "Add to queue" de um álbum leva TODAS as páginas, na
/// ordem do álbum, com as repetidas.
#[gpui_kit::test]
async fn queue_album_adds_all_pages_in_order(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    let first: Vec<u64> = (1..=100).collect();
    let second: Vec<u64> = (101..=149).chain([1]).collect();
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(200, &album_page_json(0, 100, 150, &first)),
    );
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(200, &album_page_json(100, 100, 150, &second)),
    );
    let player = catalog_player(cx, &server).await;
    let toasts = install_toasts(cx);

    player.update(cx, |player, cx| {
        player.queue_context(PlayContext::Album(AlbumId(9)), "Long".into(), false, cx)
    });
    until(cx, Duration::from_secs(10), || {
        player.read_with(cx, |player, _| !player.queue_view().queued.is_empty())
    })
    .await;
    settle(cx).await;

    let wanted: Vec<u64> = first.into_iter().chain(second).collect();
    assert_eq!(queued_ids(cx, &player), wanted);
    let said = toasts.read_with(cx, |toasts, _| toasts.messages());
    assert!(
        said.iter().any(|message| message.contains("150 tracks")),
        "{said:?}"
    );
}

/// (queue.md regra 2) Uma página que falha: nada entra na fila e o aviso é
/// de erro, não de sucesso.
#[gpui_kit::test]
async fn queue_context_fetch_failure_adds_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    let first: Vec<u64> = (1..=100).collect();
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(200, &album_page_json(0, 100, 150, &first)),
    );
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(404, r#"{"status":404,"subStatus":2001}"#),
    );
    let player = catalog_player(cx, &server).await;
    let toasts = install_toasts(cx);

    player.update(cx, |player, cx| {
        player.queue_context(PlayContext::Album(AlbumId(9)), "Long".into(), false, cx)
    });
    settle(cx).await;
    settle(cx).await;

    assert_eq!(queued_ids(cx, &player), Vec::<u64>::new());
    let said = toasts.read_with(cx, |toasts, _| toasts.messages());
    assert!(
        said.iter()
            .any(|message| message.starts_with("Couldn't add")),
        "{said:?}"
    );
    assert!(
        !said
            .iter()
            .any(|message| message.contains("added to queue") || message == "Added to queue"),
        "{said:?}"
    );
}

/// (queue.md regra 2) Clear queue e sign-out cancelam a busca em curso.
#[gpui_kit::test]
async fn queue_fetch_cancelled_by_clear_and_signout(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    for _ in 0..2 {
        server.on(
            "GET",
            ALBUM_PAGES,
            ScriptedResponse::json(200, &album_page_json(0, 100, 2, &[1, 2]))
                .with_delay(Duration::from_millis(200)),
        );
    }
    let player = catalog_player(cx, &server).await;

    player.update(cx, |player, cx| {
        player.queue_context(PlayContext::Album(AlbumId(9)), "Long".into(), false, cx);
        player.clear_queue(cx);
    });
    settle(cx).await;
    assert_eq!(queued_ids(cx, &player), Vec::<u64>::new(), "Clear cancela");

    player.update(cx, |player, cx| {
        player.queue_context(PlayContext::Album(AlbumId(9)), "Long".into(), false, cx)
    });
    let session = player.read_with(cx, |player, _| player.session_for_test());
    session.update(cx, |session, cx| session.sign_out(cx));
    settle(cx).await;
    assert_eq!(
        queued_ids(cx, &player),
        Vec::<u64>::new(),
        "sign-out cancela"
    );
}

/// O Play de um card toca o contexto INTEIRO: começa na primeira página e as
/// seguintes entram atrás, na ordem.
#[gpui_kit::test]
async fn card_play_feeds_late_pages(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(200, &album_page_json(0, 3, 5, &[501, 502, 503])),
    );
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(200, &album_page_json(3, 3, 5, &[504, 505])),
    );
    for id in 501..=505 {
        serve_context_track(&server, id, None);
    }
    let player = catalog_player(cx, &server).await;

    player.update(cx, |player, cx| {
        player.play_whole_context(PlayContext::Album(AlbumId(9)), "Long".into(), cx)
    });
    // Pausada na primeira, a fila não anda enquanto o teste olha.
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    player.update(cx, |player, cx| player.pause(cx));
    for _ in 0..500 {
        if player.read_with(cx, |player, _| player.queue_view().next_up.len() == 4) {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    player.read_with(cx, |player, _| {
        let next: Vec<u64> = player
            .queue_view()
            .next_up
            .iter()
            .map(|track| track.id)
            .collect();
        assert_eq!(next, [502, 503, 504, 505]);
    });
}

/// O "Add to playlist" de um contexto inteiro lê todas as páginas; uma que
/// falha não vira uma lista pela metade.
#[gpui_kit::test]
async fn read_context_takes_every_page_or_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    for (offset, ids) in [(0, [1, 2]), (2, [3, 4])] {
        server.on(
            "GET",
            ALBUM_PAGES,
            ScriptedResponse::json(200, &album_page_json(offset, 2, 4, &ids)),
        );
    }
    server.on(
        "GET",
        ALBUM_PAGES,
        ScriptedResponse::json(404, r#"{"status":404,"subStatus":2001}"#),
    );
    let player = catalog_player(cx, &server).await;
    let read = |cx: &mut TestAppContext| {
        player
            .read_with(cx, |player, cx| {
                player.read_context(PlayContext::Album(AlbumId(9)), cx)
            })
            .expect("há sessão")
    };

    let whole = read(cx).await.expect("as duas páginas");
    let ids: Vec<u64> = whole.iter().map(|track| track.id.0).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
    assert!(
        read(cx).await.is_none(),
        "a falha não devolve lista parcial"
    );
}

/// Uma faixa enfileirada à mão não perde título, artista e capa quando um
/// contexto novo (play de página, rádio ou play direto) assume: a barra a
/// anuncia na vez dela. O que não está mais em lugar nenhum sai.
#[gpui_kit::test]
async fn queued_track_metadata_survives_new_context(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    for id in [301, 302, 303, 900] {
        serve_context_track(&server, id, None);
    }
    let player = catalog_player(cx, &server).await;
    player.update(cx, |player, cx| {
        player.queue_track(&model_track(900, false, false), cx)
    });
    until(cx, Duration::from_secs(30), || {
        player.read_with(cx, |player, _| !player.queue_view().queued.is_empty())
    })
    .await;
    let kept = |cx: &mut TestAppContext, after: &str| {
        player.read_with(cx, |player, _| {
            assert!(player.meta.contains_key(&900), "a fila manual, {after}");
        })
    };

    player.update(cx, |player, cx| {
        player.play_context(
            PlayContext::Album(AlbumId(7)),
            None,
            &[TrackId(301), TrackId(302)],
            StartAt::Beginning,
            cx,
        )
    });
    until(cx, Duration::from_secs(30), || {
        player.read_with(cx, |player, _| !player.context_loading())
    })
    .await;
    kept(cx, "depois do play de página");

    player.update(cx, |player, cx| {
        player.play_station(
            "tidal:station:track:303".into(),
            &[model_track(303, false, false)],
            cx,
        )
    });
    kept(cx, "depois da rádio");
    player.read_with(cx, |player, _| {
        assert!(
            !player.meta.contains_key(&302),
            "o contexto velho não fica guardado"
        );
    });

    player.update(cx, |player, cx| player.play_ids(&[TrackId(301)], cx));
    until(cx, Duration::from_secs(30), || {
        player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(301))
        })
    })
    .await;
    kept(cx, "depois do play direto");

    player.update(cx, |player, cx| player.next(cx));
    until(cx, Duration::from_secs(30), || {
        player.read_with(
            cx,
            |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(900)),
        )
    })
    .await;
    player.read_with(cx, |player, _| {
        assert_eq!(player.now_playing(), Some(("Faixa 900", "Artista")));
    });
}

// ==================== Task 8: reprodução local ====================

/// Guarda o fixture no disco via a loja e devolve a loja aberta.
#[allow(clippy::too_many_arguments)] // o seam do teste: faixa, bytes, qualidade e rótulos
async fn local_store_with(
    state: &std::path::Path,
    track: u64,
    bytes: &[u8],
    quality: AudioQuality,
    title: &str,
    explicit: bool,
    ai: bool,
    collection: CollectionSlot,
    artist_id: u64,
    album_id: &str,
) -> tidalgpui_library::DownloadStore {
    use tidalgpui_library::{DownloadMeta, DownloadStore, Library};
    use tidalgpui_library::{LibraryHandle, NewDownload};
    let title = title.to_owned();
    let album_id = album_id.to_owned();
    let library: LibraryHandle =
        Library::open(&state.join("library"), "12345678").expect("banco da conta");
    let root = state.join("offline");
    let store = crate::runtime::spawn(async move { DownloadStore::open(&library, &root).await })
        .await
        .expect("tarefa do runtime")
        .expect("loja local");
    let mut part = store.begin(&track.to_string()).expect("parte local");
    use std::io::Write as _;
    part.write_all(bytes).expect("bytes locais");
    let entry = crate::runtime::spawn(async move {
        store
            .commit(
                part,
                NewDownload {
                    track_id: track.to_string(),
                    container: tidalgpui_library::Container::Mp4,
                    codec: "mp4a.40.2".into(),
                    quality,
                    meta: DownloadMeta {
                        title,
                        artists: vec!["Local Artist".into()],
                        artist_ids: vec![artist_id.to_string()],
                        album_id,
                        album_title: "Local Album".into(),
                        cover: None,
                        duration_ms: 369_000,
                        explicit,
                        ai,
                    },
                    contexts: vec![collection],
                },
            )
            .await
    })
    .await
    .expect("tarefa do runtime")
    .expect("cópia guardada");
    assert!(entry.size > 0);
    // Reabre a loja pelo mesmo banco (o que o player usa): a linha persiste.
    let library: LibraryHandle =
        Library::open(&state.join("library"), "12345678").expect("banco da conta");
    let root = state.join("offline");
    crate::runtime::spawn(async move { DownloadStore::open(&library, &root).await })
        .await
        .expect("tarefa do runtime")
        .expect("loja local")
}

/// A faixa baixada resolve sem nenhuma requisição: sem `api.track` nem
/// `playbackinfo`, com os metadados e a qualidade da loja — e toca o arquivo.
#[gpui_kit::test]
async fn a_downloaded_track_resolves_without_any_request(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // Sem rota de catálogo nem de playbackinfo: qualquer rede vira 404 e o
    // play falharia — o verde prova ZERO requisição para a faixa.
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let store = local_store_with(
        state.path(),
        1,
        &bytes,
        AudioQuality::Lossless,
        "Local Title",
        false,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "1"), 0),
        8847,
        "",
    )
    .await;
    let fetch = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let calls = Arc::clone(&fetch);
    let (factory, stats) = pacing_factory();
    let player = signed_in_player(cx, &server, Box::new(factory), fetch as Arc<dyn Fetch>).await;
    player.update(cx, |player, _| {
        player.set_local_store(Some(store));
    });

    let before = server
        .requests()
        .iter()
        .filter(|request| {
            request.path == "/v1/tracks/1" || request.path.starts_with("/v1/tracks/1/playbackinfo")
        })
        .count();
    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(1)),
    )
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing {
            id,
            duration_secs,
            actual_quality,
            ..
        } => {
            assert_eq!(*id, TrackId(1));
            assert_eq!(*duration_secs, 369, "a duração vem da loja");
            assert_eq!(
                *actual_quality,
                AudioQuality::Lossless,
                "a qualidade é a guardada (o online daria HIGH)"
            );
        }
        other => panic!("estado: {other:?}"),
    });
    // Barra/MPRIS/título vêm da loja, sem `api.track`.
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.now_playing(),
            Some(("Local Title", "Local Artist")),
            "o título vem da loja"
        );
        let current = player.mpris_track().expect("faixa corrente");
        assert_eq!(current.title, "Local Title");
        assert_eq!(current.artists, vec!["Local Artist".to_string()]);
        assert_eq!(current.album.as_deref(), Some("Local Album"));
    });
    until(cx, Duration::from_secs(3), || stats.played_frames() > 0).await;
    assert_eq!(
        calls.calls.load(Ordering::SeqCst),
        0,
        "o arquivo local não sai do fetch de rede"
    );
    let after = server
        .requests()
        .iter()
        .filter(|request| {
            request.path == "/v1/tracks/1" || request.path.starts_with("/v1/tracks/1/playbackinfo")
        })
        .count();
    assert_eq!(after, before, "nenhuma requisição para a faixa baixada");
}

/// O arquivo local sumiu: pula (Notice) em vez de segurar como rede — e
/// sem vazar o caminho no aviso.
#[gpui_kit::test]
async fn a_missing_local_file_skips_instead_of_holding(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let store = local_store_with(
        state.path(),
        1,
        &bytes,
        AudioQuality::Lossless,
        "Local Title",
        false,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "1"), 0),
        8847,
        "",
    )
    .await;
    let entry = crate::runtime::spawn({
        let store = store.clone();
        async move {
            store
                .list()
                .await
                .expect("lista")
                .into_iter()
                .find(|entry| entry.track_id == "1")
                .expect("entrada")
        }
    })
    .await
    .expect("tarefa do runtime");
    std::fs::remove_file(store.path_of(&entry)).expect("arquivo some");
    let fetch = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let calls = Arc::clone(&fetch);
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(cx, &server, Box::new(factory), fetch as Arc<dyn Fetch>).await;
    player.update(cx, |player, _| {
        player.set_local_store(Some(store));
    });

    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    // Pula: Notice rápido. Segurar (Transient/hold) ficaria em Loading.
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => {
            assert!(!notice.contains(".bin"), "caminho no aviso: {notice}");
            assert!(!notice.contains("offline"), "pasta no aviso: {notice}");
            assert!(!notice.contains("http"), "URL no aviso: {notice}");
        }
        other => panic!("estado: {other:?}"),
    });
    // E continua sem segurar: nada toca depois.
    cx.executor().timer(Duration::from_millis(500)).await;
    player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Notice(_)),
            "sumiu e não segurou: {:?}",
            player.state()
        );
    });
    assert_eq!(calls.calls.load(Ordering::SeqCst), 0, "sem busca de rede");
    let tracks: Vec<String> = server
        .requests()
        .iter()
        .filter(|request| {
            request.path == "/v1/tracks/1" || request.path.starts_with("/v1/tracks/1/playbackinfo")
        })
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();
    assert!(
        tracks.is_empty(),
        "a cópia quebrada nem tenta o online: {tracks:?}"
    );
}

/// (regra 14) O filtro de conteúdo vale na reprodução
/// local: com explícito desligado, a cópia guardada explícita é recusada
/// antes de tocar — sem nem pedir o catálogo.
#[gpui_kit::test]
async fn local_playback_applies_the_content_filter(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    // A faixa 1 está guardada, mas é explícita; a 2 é limpa (só online).
    let store = local_store_with(
        state.path(),
        1,
        &bytes,
        AudioQuality::Lossless,
        "Explicit Local",
        true,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "1"), 0),
        8847,
        "",
    )
    .await;
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    player.update(cx, |player, _| {
        player.set_local_store(Some(store));
    });
    player.update(cx, |player, cx| {
        player.set_content_filter(
            ContentFilter {
                explicit: false,
                ai: true,
            },
            cx,
        )
    });

    // A explícita local é recusada sem tocar: aviso de uma linha, sem
    // nem pedir o catálogo — e nada chega ao motor.
    player.update(cx, |player, cx| player.play_ids(&[TrackId(1)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => {
            assert_eq!(
                notice, "1 track couldn't be played: explicit content is turned off",
                "{notice}"
            );
        }
        other => panic!("estado: {other:?}"),
    });
    // A barrada local nem pede o catálogo.
    let catalog: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/v1/tracks/1")
        .collect();
    assert!(
        catalog.is_empty(),
        "a explícita local nem chega ao catálogo: {catalog:?}"
    );
}

/// A cópia guardada carrega os ids de artista e álbum: o artista
/// bloqueado pula a faixa baixada sem nenhuma requisição (o resolve é
/// local-first, online ou não), e a faixa que toca leva os ids (a listen
/// os carrega — sem eles, o histórico perde os links e as estatísticas
/// se partem).
#[gpui_kit::test]
async fn blocked_artist_skips_downloaded_track_and_listen_keeps_ids(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    // O artista 8847 bloqueado; sem rota de catálogo nem de playbackinfo:
    // qualquer rede para as faixas vira 404 e o play falharia — o verde
    // prova ZERO requisição para elas.
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_block_lists(&server, &blocked_tracks_json(&[8847]), EMPTY_BLOCKS);
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    local_store_with(
        state.path(),
        1,
        &bytes,
        AudioQuality::Lossless,
        "Bloqueada",
        false,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "1"), 0),
        8847,
        "9",
    )
    .await;
    let store = local_store_with(
        state.path(),
        2,
        &bytes,
        AudioQuality::Lossless,
        "Livre",
        false,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "2"), 0),
        555,
        "7",
    )
    .await;
    let fetch = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(cx, &server, Box::new(factory), fetch as Arc<dyn Fetch>).await;
    player.update(cx, |player, _| {
        player.set_local_store(Some(store));
    });

    // A leitura da sessão chega e sincroniza o motor.
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| player.blocked().artists.contains(&8847))
    })
    .await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    // A fila do motor decide no load: sem os ids, a bloqueada é a
    // corrente (e toca); com eles, a 2 assume direto.
    until(cx, Duration::from_secs(3), || {
        player.read_with(cx, |player, _| player.queue_view().current.is_some())
    })
    .await;
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.queue_view().current.as_ref().map(|track| track.id),
            Some(2),
            "a faixa do artista bloqueado tocou"
        );
    });
    cx.condition(
        &player,
        |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(2)),
    )
    .await;

    // A bloqueada nem pediu o catálogo: o pulo saiu só da loja.
    let catalog: Vec<String> = server
        .requests()
        .iter()
        .filter(|request| {
            request.path == "/v1/tracks/1" || request.path.starts_with("/v1/tracks/2")
        })
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();
    assert!(
        catalog.is_empty(),
        "as baixadas nem chegam ao catálogo: {catalog:?}"
    );

    // A faixa que toca leva os ids da cópia guardada: é deles que a
    // listen sai (nomes sozinhos deixam artista e álbum vazios).
    player.read_with(cx, |player, _| {
        let track = player.current_catalog_track().expect("faixa corrente");
        assert_eq!(
            track.artists,
            vec![ArtistRef {
                id: ArtistId(555),
                name: "Local Artist".into(),
                picture: None,
            }],
            "o artista da cópia guardada"
        );
        assert_eq!(
            track.album.as_ref().map(|album| album.id),
            Some(AlbumId(7)),
            "o álbum da cópia guardada"
        );
    });
}

/// A cópia guardada vira faixa do motor com os ids de artista (o
/// bloqueio acerta sem rede) e metadados com catálogo (a listen leva os
/// ids de artista e álbum).
#[test]
fn downloaded_entries_keep_artist_and_album_ids() {
    use tidalgpui_library::{Container, DownloadEntry, DownloadMeta};
    let entry = DownloadEntry {
        track_id: "1".into(),
        container: Container::Mp4,
        codec: "mp4a.40.2".into(),
        quality: AudioQuality::Lossless,
        size: 10,
        file: "abc.bin".into(),
        meta: DownloadMeta {
            title: "Local".into(),
            artists: vec!["Artista".into()],
            artist_ids: vec!["8847".into()],
            album_id: "9".into(),
            album_title: "Álbum".into(),
            cover: None,
            duration_ms: 369_000,
            explicit: false,
            ai: false,
        },
        created_ms: 1,
    };
    let engine = super::engine_track_of_entry(TrackId(1), &entry);
    assert_eq!(engine.artist_ids, vec![8847], "o motor bloqueia sem rede");
    let listen = super::meta_of_entry(TrackId(1), &entry).listen_meta();
    assert_eq!(
        listen.artists,
        vec![("8847".to_string(), "Artista".to_string())],
        "a listen leva o id do artista"
    );
    assert_eq!(listen.album_id, "9", "a listen leva o id do álbum");
    assert_eq!(listen.album_title, "Álbum");
}

/// Sem rede, o contexto toca o que está guardado dele, na ordem da lista:
/// o álbum 9 tem 1..=4 no catálogo, mas só 4 e 2 estão baixados (o 4
/// terminou primeiro) — a fila do motor recebe [2, 4], sem nenhum socket.
/// Depois, o contexto "todos os downloads" toca tudo que está guardado.
#[gpui_kit::test]
async fn an_unreachable_context_plays_what_is_downloaded_in_its_order(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let album = CollectionRef::new(CollectionKind::Album, "9");
    // Guarda o 4 antes do 2, mas na lista o 2 vem antes: a ordem que a loja
    // conhece é a da lista [2, 4], não a de conclusão.
    for (id, title, position) in [(4u64, "Quarta", 1), (2u64, "Segunda", 0)] {
        local_store_with(
            state.path(),
            id,
            &bytes,
            AudioQuality::Lossless,
            title,
            false,
            false,
            CollectionSlot::new(album.clone(), position),
            8847,
            "9",
        )
        .await;
    }
    let store = local_store_with(
        state.path(),
        7,
        &bytes,
        AudioQuality::Lossless,
        "Sétima avulsa",
        false,
        false,
        CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "7"), 0),
        8847,
        "",
    )
    .await;
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    player.update(cx, |player, _| {
        player.set_local_store(Some(store));
    });
    // A rede some com a sessão de pé: a guarda recusa sem socket.
    player.update(cx, |player, _| {
        player.api().expect("sessão de pé").set_offline_mode(true);
    });

    // O álbum inteiro, sem rede: só o guardado, na ordem da lista.
    player.update(cx, |player, cx| {
        player.play_whole_context(PlayContext::Album(AlbumId(9)), "Álbum Nove".to_string(), cx)
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            let view = player.queue_view();
            view.current.as_ref().is_some_and(|track| track.id == 2)
                && view
                    .next_up
                    .iter()
                    .map(|track| track.id)
                    .collect::<Vec<_>>()
                    == vec![4]
        })
    })
    .await;
    // Nenhum socket para o catálogo: a página do álbum nem foi pedida.
    let catalog: Vec<String> = server
        .requests()
        .into_iter()
        .filter(|request| {
            request.path.starts_with("/v1/tracks")
                || request.path.starts_with("/v1/albums")
                || request.path.starts_with("/v1/playlists")
        })
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();
    assert!(catalog.is_empty(), "sem rede, zero requisição: {catalog:?}");

    // "Todos os downloads": o 7, o 2 e o 4, na ordem da loja (a mais
    // recente primeiro).
    player.update(cx, |player, cx| player.play_downloads(cx));
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            let view = player.queue_view();
            view.current.as_ref().is_some_and(|track| track.id == 7)
                && view
                    .next_up
                    .iter()
                    .map(|track| track.id)
                    .collect::<Vec<_>>()
                    == vec![2, 4]
        })
    })
    .await;
}

/// O restore sem rede (ou o contexto dos guardados) sai da loja: `list:`
/// na ordem dos ids, o `tidal:offline` com tudo, as curtidas com as
/// favoritas baixadas e o álbum com o guardado dele (página aberta manda,
/// sem ela a ordem da lista guardada).
#[gpui_kit::test]
async fn offline_context_restore_uses_the_store(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let state = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let album = CollectionRef::new(CollectionKind::Album, "9");
    for (id, title, collection) in [
        (1u64, "Um", CollectionSlot::new(album.clone(), 0)),
        (2u64, "Dois", CollectionSlot::new(album.clone(), 1)),
        (
            3u64,
            "Três avulsa",
            CollectionSlot::new(CollectionRef::new(CollectionKind::Track, "3"), 0),
        ),
    ] {
        local_store_with(
            state.path(),
            id,
            &bytes,
            AudioQuality::Lossless,
            title,
            false,
            false,
            collection,
            8847,
            "",
        )
        .await;
    }
    // A faixa 1 é favorita (as outras, não).
    let library = tidalgpui_library::Library::open(&state.path().join("library"), "12345678")
        .expect("banco da conta");
    let mut sync = library.favorites_sync();
    sync.read(
        "track",
        vec![tidalgpui_library::FavoriteRow {
            item: tidalgpui_model::FavoriteItem::Track(TrackId(1)),
            title: "Um".into(),
            subtitle: String::new(),
            cover: None,
            added_ms: 1,
        }],
    );
    sync.commit_detached();
    // A leitura na mesma alça escoa a fila: o commit entrou antes dela.
    let state_now = library.favorites().await.expect("leitura do cache");
    assert!(
        matches!(state_now, tidalgpui_library::FavoritesState::Known(_)),
        "a sincronização de teste entrou"
    );
    // A loja final vê tudo (linhas e favorita).
    let library = tidalgpui_library::Library::open(&state.path().join("library"), "12345678")
        .expect("banco da conta");
    let store = crate::runtime::spawn({
        let root = state.path().join("offline");
        async move { tidalgpui_library::DownloadStore::open(&library, &root).await }
    })
    .await
    .expect("tarefa do runtime")
    .expect("loja local");
    let local = Some(store);
    let content = ContentFilter::default();
    let ids_of = |tracks: Vec<Track>| {
        tracks
            .into_iter()
            .map(|track| track.id.0)
            .collect::<Vec<_>>()
    };

    // `list:` na ordem dos ids, pulando o que não está guardado.
    let read = crate::runtime::spawn({
        let local = local.clone();
        async move {
            super::fetch_context_offline(
                local.as_ref(),
                content,
                "list:1,2,9",
                None,
                super::Needed::default(),
            )
            .await
        }
    })
    .await
    .expect("tarefa do runtime");
    assert!(!read.failed);
    assert_eq!(ids_of(read.tracks), vec![1, 2]);

    // `tidal:offline` com tudo que está guardado.
    let read = crate::runtime::spawn({
        let local = local.clone();
        async move {
            super::fetch_context_offline(
                local.as_ref(),
                content,
                "tidal:offline",
                None,
                super::Needed::default(),
            )
            .await
        }
    })
    .await
    .expect("tarefa do runtime");
    assert_eq!(ids_of(read.tracks).len(), 3);

    // Curtidas: só a favorita baixada.
    let read = crate::runtime::spawn({
        let local = local.clone();
        async move {
            super::fetch_context_offline(
                local.as_ref(),
                content,
                "tidal:collection",
                None,
                super::Needed::default(),
            )
            .await
        }
    })
    .await
    .expect("tarefa do runtime");
    assert_eq!(ids_of(read.tracks), vec![1]);

    // Álbum sem página: o guardado dele, na entrada da loja.
    let read = crate::runtime::spawn({
        let local = local.clone();
        async move {
            super::fetch_context_offline(
                local.as_ref(),
                content,
                "tidal:album:9",
                None,
                super::Needed::default(),
            )
            .await
        }
    })
    .await
    .expect("tarefa do runtime");
    assert_eq!(ids_of(read.tracks), vec![1, 2]);

    // Álbum com a página aberta: só o que a página tem E está guardado.
    let loaded = vec![model_track(3, false, false), model_track(9, false, false)];
    let read = crate::runtime::spawn({
        let local = local.clone();
        async move {
            super::fetch_context_offline(
                local.as_ref(),
                content,
                "tidal:album:9",
                Some(loaded),
                super::Needed::default(),
            )
            .await
        }
    })
    .await
    .expect("tarefa do runtime");
    assert_eq!(ids_of(read.tracks), vec![3]);

    // Sem loja, volta vazio sem falhar (o retrato segura a posição).
    let read = crate::runtime::spawn(async move {
        super::fetch_context_offline(None, content, "list:1,2", None, super::Needed::default())
            .await
    })
    .await
    .expect("tarefa do runtime");
    assert!(read.tracks.is_empty() && !read.failed);
}

/// Cair no offline (manual) não para a fila nem desloga: a sessão segue
/// `SignedIn` guardada, o motor não recebe `Stop` e voltar sonda a rede.
#[gpui_kit::test]
async fn going_offline_keeps_the_queue_session(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    serve_two_tracks(&server, &track_json(1), &track_json(2));
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (factory, stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let session = player.read_with(cx, |player, _| player.session_for_test());
    // Online: a fila anda; pausa no primeiro som — a partir daí a fila fica
    // congelada e o resto do teste é determinístico.
    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(1), TrackId(2)], cx)
    });
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    player.update(cx, |player, cx| player.pause(cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;

    // Cai no offline manual: segue logado (guardado), pausado na mesma
    // faixa, com a fila intacta e o motor rodando.
    let before = player.read_with(cx, |player, _| {
        let view = player.queue_view();
        (
            player.current_track(),
            view.current.clone().map(|track| track.id),
            view.next_up
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
        )
    });
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    session.read_with(cx, |session, _| {
        assert!(session.is_offline(), "a sessão caiu no guardado");
        assert!(session.api().is_some(), "a API segue, guardada");
        match session.state() {
            AuthState::SignedIn {
                user,
                offline: true,
            } => {
                assert_eq!(user.id.0, 12345678, "a conta segue a mesma");
            }
            other => panic!("esperava logado-offline, veio {other:?}"),
        }
    });
    player.read_with(cx, |player, _| {
        let view = player.queue_view();
        let now = (
            player.current_track(),
            view.current.clone().map(|track| track.id),
            view.next_up
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
        );
        assert_eq!(now, before, "a fila segue inteira, na mesma faixa");
        assert!(
            matches!(player.state(), PlayerState::Playing { paused: true, .. }),
            "o offline não para nem troca a faixa: {:?}",
            player.state()
        );
    });
    assert_eq!(stats.stops(), 0, "o motor nunca recebeu Stop");

    // Voltar (desligar o manual) sonda a rede: com o servidor de pé, sai
    // do offline sozinho.
    session.update(cx, |session, cx| session.set_offline_mode(false, cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { offline: false, .. })
    })
    .await;
    session.read_with(cx, |session, _| {
        assert!(!session.is_offline());
    });
    player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Playing { paused: true, .. }),
            "voltar não toca sozinho: {:?}",
            player.state()
        );
    });
}

// ==================== I2: guarda de conta/era da loja local =================

/// Sign-out durante uma abertura lenta não restaura nada da conta velha.
#[gpui_kit::test]
async fn sign_out_during_slow_open_restores_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().to_path_buf();
    cx.update(|cx| {
        shared_library::install(session.clone(), Some(state.clone()), cx);
    });
    let (factory, _stats) = pacing_factory();
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            Arc::new(FakeFetch {
                bytes: Vec::new(),
                calls: AtomicUsize::new(0),
            }),
            session.clone(),
            AudioQuality::Lossless,
            Some(state.clone()),
            cx,
        )
    });

    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |_, cx| owned_library(cx).is_some())
    })
    .await;
    let library = player
        .read_with(cx, |_, cx| owned_library(cx))
        .expect("biblioteca aberta");
    // Lentidão: milhares de órfãos na pasta da conta para a reconciliação varrer.
    let offline = state.join("offline").join(format!("{:x}", 12_345_678u64));
    std::fs::create_dir_all(&offline).unwrap();
    for i in 0..2000 {
        std::fs::write(offline.join(format!("lixo{i}.bin")), b"x").unwrap();
    }
    // Dispara a abertura lenta…
    player.update(cx, |player, cx| {
        player.refresh_local_store(Some(library), cx)
    });
    // …e sai antes dela terminar.
    session.update(cx, |session, cx| session.sign_out(cx));
    cx.run_until_parked();
    cx.executor().timer(Duration::from_secs(2)).await;
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        assert!(
            !player.has_local_store(),
            "a loja da conta velha voltou depois do logout"
        );
    });
}

/// A abertura tardia de A depois de B mantém a loja de B.
#[gpui_kit::test]
async fn late_a_open_after_b_keeps_b_store(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().to_path_buf();
    let (factory, _stats) = pacing_factory();
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            Arc::new(FakeFetch {
                bytes: Vec::new(),
                calls: AtomicUsize::new(0),
            }),
            session.clone(),
            AudioQuality::Lossless,
            Some(state.clone()),
            cx,
        )
    });

    // A é lenta (milhares de órfãos para varrer); B abre rápido e por último.
    let lib_a = Library::open(&state.join("library"), "12345678").expect("banco A");
    let slow = state.join("offline").join(format!("{:x}", 12_345_678u64));
    std::fs::create_dir_all(&slow).unwrap();
    for i in 0..2000 {
        std::fs::write(slow.join(format!("lixo{i}.bin")), b"x").unwrap();
    }
    let lib_b = Library::open(&state.join("library"), "999").expect("banco B");
    player.update(cx, |player, cx| {
        player.refresh_local_store(Some(lib_a), cx);
        player.refresh_local_store(Some(lib_b), cx);
    });
    cx.executor().timer(Duration::from_secs(2)).await;
    cx.run_until_parked();
    let account = player.read_with(cx, |player, _| {
        player
            .local_store()
            .expect("loja aberta")
            .handle()
            .account_id()
            .to_owned()
    });
    assert_eq!(account, "999", "a abertura tardia de A não pode vencer B");
}

/// O vídeo dos testes (id numérico fora da faixa de catálogo usada aqui).
fn model_video(id: u64) -> Video {
    Video {
        id: VideoId(id),
        title: format!("Vídeo {id}"),
        artists: vec![ArtistRef {
            id: ArtistId(8847),
            name: "Artista".into(),
            picture: None,
        }],
        cover: None,
        duration_secs: 244,
        release_date: None,
    }
}

/// A resposta `videos/{id}/playbackinfopostpaywall` com um mestre HLS
/// (EMU limpo: sem DRM, com URL) — o caminho que todo vídeo real toma.
fn hls_video_playbackinfo() -> String {
    let emu = r#"{"mimeType":"video/mp4","codecs":"hls","encryptionType":"NONE","urls":["https://video-teste/master.m3u8"]}"#;
    let manifest = base64::engine::general_purpose::STANDARD.encode(emu);
    format!(
        r#"{{"assetPresentation":"FULL","manifestMimeType":"application/vnd.tidal.emu","manifest":"{manifest}"}}"#
    )
}

/// A recusa do vídeo (HLS com mestre ilegível: o fetch
/// falso serve mp4) para o áudio velho e avisa — nada segue tocando sob
/// o aviso.
#[gpui_kit::test]
async fn video_refusal_stops_old_audio(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    server.on(
        "GET",
        "/v1/videos/113264/playbackinfopostpaywall",
        ScriptedResponse::json(200, &hls_video_playbackinfo()),
    );
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    until(cx, Duration::from_secs(5), || stats.played_frames() > 0).await;

    player.update(cx, |player, cx| {
        player.play_video(&model_video(113_264), cx)
    });
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Notice(_))
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Notice(notice) => assert!(
            !notice.is_empty(),
            "o HLS ilegível avisa em vez de tocar em silêncio"
        ),
        other => panic!("esperava o aviso do HLS, veio {other:?}"),
    });
    player.read_with(cx, |player, _| {
        assert!(
            !matches!(player.state(), PlayerState::Playing { .. }),
            "nada segue tocando sob o aviso"
        );
    });
    // O áudio velho parou de verdade: os frames ouvidos estabilizam (se
    // ele seguisse, cada janela de 200 ms traria ~10 escritas do passo).
    let mut ouvido = stats.played_frames();
    let mut parou = false;
    for _ in 0..25 {
        cx.executor().timer(Duration::from_millis(200)).await;
        let agora = stats.played_frames();
        if agora == ouvido {
            parou = true;
            break;
        }
        ouvido = agora;
    }
    assert!(parou, "o áudio velho parou: played_frames estabiliza");
}

/// O id do vídeo não vaza para o espaço de faixas: com um id
/// de vídeo no estado, o `current_track` é `None` — é por ele que o
/// coração da barra, o atalho de like, as letras e o menu de faixa
/// enxergam (ou deixam de enxergar) a faixa.
#[gpui_kit::test]
async fn video_id_does_not_leak_into_track_namespace(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes: Vec::new(),
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    const VID: u64 = 113_264;
    player.update(cx, |player, _| {
        player.video_ids.lock().expect("ids de vídeo").insert(VID);
        player.state = PlayerState::Playing {
            id: TrackId(VID),
            paused: false,
            position_secs: 0.0,
            duration_secs: 244,
            actual_quality: AudioQuality::Lossless,
        };
    });
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.current_track(),
            None,
            "o id do vídeo não é faixa: like/atalho/letras/menu não veem nada"
        );
    });
    // Um id normal segue visível no mesmo estado.
    player.update(cx, |player, _| {
        player.state = PlayerState::Playing {
            id: TrackId(TRACK),
            paused: false,
            position_secs: 0.0,
            duration_secs: 369,
            actual_quality: AudioQuality::Lossless,
        };
    });
    player.read_with(cx, |player, _| {
        assert_eq!(player.current_track(), Some(TrackId(TRACK)));
    });
}

/// O avanço vídeo→vídeo pela fila do motor segue o vídeo corrente: o
/// `Started` do id que está nos vídeos atualiza o `video_now` com os
/// metadados do vídeo (antes, só o `play_video` gravava).
#[gpui_kit::test]
async fn video_now_segue_avanco_da_fila(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes: Vec::new(),
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    // Fila com dois vídeos: o 7 tocando, o 9 a seguir.
    player.update(cx, |player, cx| {
        for video in [model_video(7), model_video(9)] {
            player
                .video_ids
                .lock()
                .expect("ids de vídeo")
                .insert(video.id.0);
            player.meta.insert(
                video.id.0,
                super::TrackMeta::plain(
                    &video.title,
                    "Artista",
                    video.duration_secs,
                    AudioQuality::High,
                ),
            );
            player.video_meta.insert(video.id.0, video.clone());
        }
        player.video_now = Some(model_video(7));
        // O motor avança 7→9 e anuncia o `Started` do 9.
        player.apply(
            tidalgpui_engine::Event::Started {
                id: 9,
                params: StreamParams {
                    sample_rate: 44_100,
                    channels: 2,
                    format: audio_out::PcmFormat::S16Le,
                    bits: 16,
                    valid_bits: 16,
                },
            },
            cx,
        );
    });
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.current_video(),
            Some(VideoId(9)),
            "o avanço da fila troca o vídeo corrente"
        );
        assert_eq!(
            player
                .current_video_full()
                .as_ref()
                .map(|video| video.title.as_str()),
            Some("Vídeo 9"),
            "os metadados acompanham o vídeo novo"
        );
    });
}

/// Um play de áudio limpa o vídeo corrente (a tela esvazia e
/// o PiP fecha pela guarda de geração) e tira o id do conjunto de vídeos.
#[gpui_kit::test]
async fn starting_audio_clears_video_and_closes_pip(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    server.on(
        "GET",
        "/v1/videos/113264/playbackinfopostpaywall",
        ScriptedResponse::json(200, &hls_video_playbackinfo()),
    );
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    const VID: u64 = 113_264;
    player.update(cx, |player, cx| player.play_video(&model_video(VID), cx));
    player.read_with(cx, |player, _| {
        assert_eq!(player.current_video(), Some(VideoId(VID)));
    });
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    player.read_with(cx, |player, _| {
        assert_eq!(
            player.current_video(),
            None,
            "o áudio tira o vídeo da tela (e o PiP fecha junto)"
        );
        assert!(
            !player
                .video_ids
                .lock()
                .expect("ids de vídeo")
                .contains(&VID),
            "o id sai do conjunto de vídeos"
        );
        assert_eq!(player.current_track(), Some(TrackId(TRACK)));
    });
}

/// A faixa leve do motor para mandar um `Load` direto nos testes.
fn engine_track(id: u64) -> EngineTrack {
    EngineTrack {
        id,
        title: format!("Faixa {id}"),
        artist: "Artista".into(),
        duration_secs: 200,
        isrc: None,
        artist_ids: Vec::new(),
    }
}

/// A sessão de fila não guarda contexto de vídeo: depois do
/// restart o id se resolveria pela rota de faixas.
#[gpui_kit::test]
async fn queue_save_skips_video_context(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let dir = tempfile::tempdir().unwrap();
    let (factory, _stats) = pacing_factory();
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            Arc::new(FakeFetch {
                bytes: Vec::new(),
                calls: AtomicUsize::new(0),
            }),
            session.clone(),
            AudioQuality::Lossless,
            Some(dir.path().to_path_buf()),
            cx,
        )
    });
    player.update(cx, |player, _| {
        player.set_queue_account_for_test("12345678");
        player.handle.send(Command::Load {
            context_uri: "tidal:video:999".into(),
            tracks: vec![engine_track(999)],
            start: Start::Beginning,
        });
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            player.snapshot().context_uri == "tidal:video:999"
        })
    })
    .await;
    player.update(cx, |player, _| player.save_queue_session());
    assert!(
        queue_session::read(dir.path(), "12345678").is_none(),
        "o contexto de vídeo não vai para o disco"
    );

    // Um contexto de áudio normal salva.
    player.update(cx, |player, _| {
        player.handle.send(Command::Load {
            context_uri: "list:7".into(),
            tracks: vec![engine_track(7)],
            start: Start::Beginning,
        });
    });
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| player.snapshot().context_uri == "list:7")
    })
    .await;
    player.update(cx, |player, _| player.save_queue_session());
    let saved = queue_session::read(dir.path(), "12345678").expect("o contexto de áudio salva");
    assert_eq!(saved.snapshot.context_uri, "list:7");
}

/// O fetch dos testes de vídeo e de cache DASH: serve os bytes
/// roteirizados por URL e conta as buscas.
struct MapFetch {
    files: HashMap<String, Vec<u8>>,
    calls: AtomicUsize,
}

impl Fetch for MapFetch {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
    }
}

/// O `frag.mp4` do engine recortado em init + segmentos, como nos testes
/// da tela de vídeo.
fn dash_parts() -> (Vec<u8>, Vec<Vec<u8>>) {
    let bytes = std::fs::read(fixture_path("frag.mp4")).expect("fixture frag.mp4");
    let mut edges = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("caixa")) as usize;
        let kind = &bytes[at + 4..at + 8];
        if kind == b"moof" || kind == b"mfra" {
            edges.push(at);
        }
        let size = if size == 0 { bytes.len() - at } else { size };
        at += size;
    }
    let init = bytes[..edges[0]].to_vec();
    let mut segments = Vec::new();
    for (index, start) in edges.iter().enumerate() {
        let end = edges.get(index + 1).copied().unwrap_or(bytes.len());
        if &bytes[*start + 4..*start + 8] == b"moof" {
            segments.push(bytes[*start..end].to_vec());
        }
    }
    (init, segments)
}

/// O MPD de vídeo do teste, com as URLs na base dada.
fn video_mpd(base: &str, repeats: u32) -> String {
    format!(
        r#"<MPD mediaPresentationDuration="PT60S"><Period><AdaptationSet>
<Representation id="video" codecs="avc1.640028" bandwidth="1000000" width="640" height="360">
<SegmentTemplate initialization="{base}/init.mp4" media="{base}/$Number$.m4s" startNumber="1" timescale="90000">
<SegmentTimeline><S t="0" d="180000" r="{repeats}"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
    )
}

/// A resposta `videos/{id}/playbackinfopostpaywall` com o DASH dado.
fn dash_video_playbackinfo(manifest: &str) -> String {
    let manifest = base64::engine::general_purpose::STANDARD.encode(manifest);
    format!(
        r#"{{"assetPresentation":"FULL","videoQuality":"HIGH","manifestMimeType":"application/dash+xml","manifest":"{manifest}"}}"#
    )
}

/// O MPD de áudio do teste, com init + `segments` segmentos na base
/// dada (o `frag.mp4` recortado).
fn dash_audio_mpd(base: &str, segments: usize) -> String {
    let repeats = segments.saturating_sub(1);
    format!(
        r#"<MPD mediaPresentationDuration="PT60S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="{base}/init.mp4" media="{base}/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="267264" r="{repeats}"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
    )
}

/// A resposta `playbackinfopostpaywall` de áudio com o DASH dado (o MPD
/// em base64, como o TIDAL manda).
fn dash_audio_playbackinfo(mpd: &str) -> String {
    let manifest = base64::engine::general_purpose::STANDARD.encode(mpd);
    format!(
        r#"{{"trackId":{TRACK},"assetPresentation":"FULL","audioMode":"STEREO","audioQuality":"HIGH","manifestMimeType":"application/dash+xml","manifestHash":"aGFzaA==","manifest":"{manifest}"}}"#
    )
}

/// Tocar um vídeo não apaga a fila: ele entra como play-next
/// (a fila manual toca antes do contexto) e a ordem do usuário segue em
/// volta — o mais próximo de "video + followers" sem uma fila própria
/// de vídeos.
#[gpui_kit::test]
async fn video_play_keeps_queue(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SECOND: u64 = 77_646_169;
    const VID: u64 = 113_264;
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    serve_empty_block_lists(&server);
    for (id, file) in [(TRACK, "audio-a.mp4"), (SECOND, "audio-b.mp4")] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &track_json(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, &format!("https://cdn-teste/{file}")),
            ),
        );
    }
    let (init, segments) = dash_parts();
    assert!(!segments.is_empty(), "o frag.mp4 tem segmentos");
    server.on(
        "GET",
        "/v1/videos/113264/playbackinfopostpaywall",
        ScriptedResponse::json(
            200,
            &dash_video_playbackinfo(&video_mpd("https://video-teste", 24)),
        ),
    );
    let audio = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let mut files = HashMap::new();
    files.insert("https://cdn-teste/audio-a.mp4".to_string(), audio.clone());
    files.insert("https://cdn-teste/audio-b.mp4".to_string(), audio);
    files.insert("https://video-teste/init.mp4".to_string(), init);
    for (index, segment) in segments.iter().cycle().take(25).enumerate() {
        files.insert(
            format!("https://video-teste/{}.m4s", index + 1),
            segment.clone(),
        );
    }
    let (factory, _stats) = pacing_factory();
    let player = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(MapFetch {
            files,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;

    player.update(cx, |player, cx| {
        player.play_ids(&[TrackId(TRACK), TrackId(SECOND)], cx)
    });
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    player.update(cx, |player, cx| player.play_video(&model_video(VID), cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(VID))
    })
    .await;
    player.read_with(cx, |player, _| {
        let view = player.whole_queue();
        assert_eq!(
            view.current.as_ref().map(|track| track.id),
            Some(VID),
            "o vídeo toca"
        );
        assert!(
            view.next_up.iter().any(|track| track.id == SECOND),
            "a fila segue em volta do vídeo: {view:?}"
        );
        assert_eq!(
            view.context_uri,
            format!("list:{TRACK},{SECOND}"),
            "o contexto do usuário não foi trocado"
        );
    });
}

/// A fase 2 resolve o resto do contexto com no máximo 4 em voo e
/// ancora cada resposta no índice de origem: mesmo com respostas fora de
/// ordem (a última faixa responde primeiro), a fila sai na ordem pedida.
#[test]
fn fase2_concorrente_preserva_ordem_e_limita_em_4() {
    use std::sync::atomic::Ordering;

    // Nove faixas; o índice 4 é o clicado (a fase 1 já o trouxe).
    let ids: Vec<TrackId> = (1..=9u64).map(TrackId).collect();
    let current = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (slots, skipped) = crate::runtime::runtime().block_on(super::resolve_in_order(
        ids.clone(),
        4,
        super::BG_RESOLVE_LIMIT,
        {
            let current = Arc::clone(&current);
            let peak = Arc::clone(&peak);
            move |id: TrackId| {
                let current = Arc::clone(&current);
                let peak = Arc::clone(&peak);
                async move {
                    // Atraso inverso ao id: sem a âncora no índice, a fila
                    // sairia trocada (a 9 responde primeiro).
                    let delay_ms = 90 - id.0 * 10;
                    let now = current.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    current.fetch_sub(1, Ordering::SeqCst);
                    Ok::<u64, String>(id.0 * 10)
                }
            }
        },
    ));
    assert!(skipped.is_empty(), "nada é pulado: {skipped:?}");
    // A ordem é a do contexto, sem o clicado (índice 4 = faixa 5).
    let got: Vec<u64> = slots.into_iter().flatten().collect();
    let expected: Vec<u64> = ids
        .iter()
        .filter(|id| id.0 != 5)
        .map(|id| id.0 * 10)
        .collect();
    assert_eq!(got, expected, "a fila saiu na ordem do contexto");
    let max = peak.load(Ordering::SeqCst);
    assert!(
        max > 1 && max <= 4,
        "concorrência limitada e real (pico: {max})"
    );
}

/// A 2.ª reprodução sai do disco, sem rede: o 1.º play guarda o
/// áudio + o lado (o fetch conta 1 busca); com o servidor fora do ar, o
/// mesmo play toca de novo sem nenhuma busca nova.
#[gpui_kit::test]
async fn cache_segunda_reproducao_sem_rede(cx: &mut TestAppContext) {
    use tidalgpui_engine::cache::AudioCache;

    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 64 * 1024 * 1024);
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/audio.mp4?token=t1~x"),
        ),
    );
    let (factory, _stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let fetch = Arc::new(FakeFetch {
        bytes,
        calls: AtomicUsize::new(0),
    });
    let session = signed_in_session(cx, &server).await;
    let player = cx.new(|cx| {
        Player::with_cached_parts(
            Box::new(factory),
            fetch.clone(),
            session,
            AudioQuality::Lossless,
            cache.clone(),
            cx,
        )
    });

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // A guarda no disco acontece na carga (o fetch conta a busca).
    until(cx, Duration::from_secs(10), || {
        fetch.calls.load(Ordering::SeqCst) >= 1 && cache.find(TRACK, "HIGH").is_some()
    })
    .await;

    // A rede cai (o servidor local morre): a 2.ª reprodução não pode
    // buscar nada — e toca mesmo assim, do disco.
    let before = fetch.calls.load(Ordering::SeqCst);
    drop(server);
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    assert_eq!(
        fetch.calls.load(Ordering::SeqCst),
        before,
        "a 2.ª reprodução veio do disco, sem rede"
    );
}

/// A 2.ª reprodução de um DASH sai do disco, sem rede: o 1.º
/// play monta init + segmentos no cache (uma busca por URL); com o
/// servidor fora do ar, o mesmo play toca de novo sem nenhuma busca
/// nova.
#[gpui_kit::test]
async fn cache_dash_segunda_reproducao_sem_rede(cx: &mut TestAppContext) {
    use tidalgpui_engine::cache::AudioCache;

    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 64 * 1024 * 1024);
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    let (init, segments) = dash_parts();
    assert!(!segments.is_empty(), "o frag.mp4 tem segmentos");
    let mut files = HashMap::new();
    files.insert("https://cdn-teste/init.mp4".to_string(), init);
    for (index, segment) in segments.iter().enumerate() {
        files.insert(
            format!("https://cdn-teste/{}.m4s", index + 1),
            segment.clone(),
        );
    }
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(
            200,
            &dash_audio_playbackinfo(&dash_audio_mpd("https://cdn-teste", segments.len())),
        ),
    );
    let (factory, _stats) = pacing_factory();
    let fetch = Arc::new(MapFetch {
        files,
        calls: AtomicUsize::new(0),
    });
    let session = signed_in_session(cx, &server).await;
    let player = cx.new(|cx| {
        Player::with_cached_parts(
            Box::new(factory),
            fetch.clone(),
            session,
            AudioQuality::Lossless,
            cache.clone(),
            cx,
        )
    });

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    // A montagem entra no cache quando o último segmento chega.
    until(cx, Duration::from_secs(10), || {
        cache.find(TRACK, "HIGH").is_some()
    })
    .await;

    // Init + um segmento por busca: a montagem buscou tudo uma vez.
    let before = fetch.calls.load(Ordering::SeqCst);
    assert_eq!(
        before,
        segments.len() + 1,
        "a montagem buscou init + segmentos, uma vez cada"
    );
    // A rede cai (o servidor local morre): a 2.ª reprodução não pode
    // buscar nada — e toca mesmo assim, do disco.
    drop(server);
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    assert_eq!(
        fetch.calls.load(Ordering::SeqCst),
        before,
        "a 2.ª reprodução do DASH veio do disco, sem rede"
    );
}

/// O filtro de conteúdo continua valendo sem rede: o lado
/// explícito com o filtro fechado recusa (como no online); aberto,
/// serve a fila leve com os metadados do lado.
#[test]
fn cache_respeita_o_filtro_mesmo_sem_rede() {
    use tidalgpui_engine::cache::{AudioCache, CacheMeta};
    use tidalgpui_engine::decode::Container;

    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().to_path_buf(), 1024 * 1024);
    cache
        .store_meta(
            TRACK,
            &CacheMeta {
                title: "Faixa".to_string(),
                artist: "Artista".to_string(),
                duration_secs: 369,
                explicit: true,
                ai: false,
            },
        )
        .expect("lado");
    cache
        .store(TRACK, "HIGH", Container::Mp4, &[1u8; 64])
        .expect("áudio");

    // Fechado para explícito: recusa, como no online.
    let manifests = Arc::new(Mutex::new(HashMap::new()));
    let blocked = ContentFilter {
        explicit: false,
        ai: true,
    };
    let refused = super::resolve_cached(
        Some(&cache),
        TrackId(TRACK),
        AudioQuality::Lossless,
        blocked,
        &manifests,
    );
    assert!(refused.is_err(), "explícito barrado sem rede");

    // Aberto: serve a fila leve, com o manifesto local para o motor.
    let manifests = Arc::new(Mutex::new(HashMap::new()));
    let found = super::resolve_cached(
        Some(&cache),
        TrackId(TRACK),
        AudioQuality::Lossless,
        ContentFilter::default(),
        &manifests,
    )
    .expect("serve")
    .expect("há cache");
    assert_eq!(found.0.id, TRACK);
    assert_eq!(found.1.title, "Faixa");
    assert!(
        manifests.lock().expect("manifestos").contains_key(&TRACK),
        "o motor recebe o manifesto local sem refetch"
    );
}

/// Os controles do player valem na hora: baixar o teto apaga o
/// excedente do disco e desligar para de servir (o disco fica intacto e
/// volta ao religar).
#[gpui_kit::test]
async fn cache_controles_do_player_valem_na_hora(cx: &mut TestAppContext) {
    use tidalgpui_engine::cache::{AudioCache, CacheMeta};
    use tidalgpui_engine::decode::Container;

    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 4096);
    for id in [TRACK, TRACK + 1, TRACK + 2] {
        cache
            .store_meta(
                id,
                &CacheMeta {
                    title: "Faixa".to_string(),
                    artist: "Artista".to_string(),
                    duration_secs: 369,
                    explicit: false,
                    ai: false,
                },
            )
            .expect("lado");
        cache
            .store(id, "HIGH", Container::Mp4, &[7u8; 400])
            .expect("áudio");
    }
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let (factory, _stats) = pacing_factory();
    let fetch = Arc::new(FakeFetch {
        bytes: Vec::new(),
        calls: AtomicUsize::new(0),
    });
    let player = cx.new(|cx| {
        Player::with_cached_parts(
            Box::new(factory),
            fetch,
            session,
            AudioQuality::Lossless,
            cache.clone(),
            cx,
        )
    });

    // Baixar o teto apaga o excedente na hora.
    player.update(cx, |player, cx| player.set_audio_cache_max_bytes(800, cx));
    assert!(
        cache.total_bytes() <= 800,
        "o excedente saiu do disco: {}",
        cache.total_bytes()
    );

    // Desligar para de servir, sem apagar o disco.
    player.update(cx, |player, cx| player.set_audio_cache_enabled(false, cx));
    assert!(
        player
            .read_with(cx, |player, _| player
                .audio_cache_for_test()
                .expect("há cache"))
            .find(TRACK + 2, "HIGH")
            .is_none(),
        "desligado não serve"
    );
    assert!(cache.total_bytes() > 0, "desligar não apaga o guardado");

    // Religar serve de novo.
    player.update(cx, |player, cx| player.set_audio_cache_enabled(true, cx));
    assert!(
        cache.find(TRACK + 2, "HIGH").is_some(),
        "religou, serve de novo"
    );
}

/// Duas resoluções concorrentes da mesma faixa partilham UMA requisição
/// de `playbackinfo` em vez de enxurradar o TIDAL.
#[gpui_kit::test]
async fn resolve_concorrente_da_mesma_faixa_dedup(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    const ID: u64 = 99;
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}"),
        ScriptedResponse::json(200, &track_json(ID)),
    );
    // Lenta para as duas resoluções se sobreporem com certeza.
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(ID, "https://cdn-teste/dup.mp4?token=t1~x"),
        )
        .with_delay(Duration::from_millis(300)),
    );
    let api = test_api(&server);
    let manifests = super::ManifestCache::default();
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    // No runtime do app (como a fase 1 e a fase 2 fazem): o executor do
    // teste não é um runtime tokio e o HTTP precisa de um.
    // O mesmo mapa nas duas: sem partilha não há dedupe.
    let inflight = super::ResolveInflight::default();
    let run = || {
        let api = api.clone();
        let manifests = manifests.clone();
        let pending = pending.clone();
        let inflight = inflight.clone();
        crate::runtime::spawn(async move {
            super::resolve_one(
                &api,
                AudioQuality::High,
                ContentFilter::default(),
                TrackId(ID),
                None,
                &manifests,
                None,
                pending,
                inflight,
            )
            .await
        })
    };
    let (first, second) = tokio::join!(run(), run());
    first
        .expect("a tarefa acaba")
        .expect("a primeira resolução passa");
    second
        .expect("a tarefa acaba")
        .expect("a segunda resolução passa");
    let info_path = format!("/v1/tracks/{ID}/playbackinfopostpaywall");
    let info = server
        .requests()
        .iter()
        .filter(|request| request.path.split('?').next() == Some(info_path.as_str()))
        .count();
    assert_eq!(info, 1, "uma resolução em voo partilhada, sem reenvio");
}

/// Com o filtro de conteúdo ligado, a fase 1 busca catálogo e
/// playbackinfo EM PARALELO: com 200 ms de atraso em cada rota, a 2.ª
/// requisição chega antes de a 1.ª responder (em série, chegaria 200 ms
/// depois). Prova pela sobreposição no servidor, não por tempo de parede.
#[gpui_kit::test]
async fn filtro_ligado_sem_serializar_rtts(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    const ID: u64 = 96;
    const ATRASO: Duration = Duration::from_millis(200);
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}"),
        ScriptedResponse::json(200, &track_json(ID)).with_delay(ATRASO),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(ID, "https://cdn-teste/par.mp4?token=t1~x"),
        )
        .with_delay(ATRASO),
    );
    let api = test_api(&server);
    let manifests = super::ManifestCache::default();
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let inflight = super::ResolveInflight::default();
    crate::runtime::spawn(async move {
        super::resolve_one(
            &api,
            AudioQuality::High,
            NO_EXPLICIT,
            TrackId(ID),
            None,
            &manifests,
            None,
            pending,
            inflight,
        )
        .await
    })
    .await
    .expect("a tarefa acaba")
    .expect("a faixa limpa resolve com o filtro ligado");
    // As duas rotas foram chamadas uma vez cada…
    let pedidos: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET")
        .collect();
    let mut no_catalogo = pedidos.iter().filter(|request| {
        request.path.split('?').next() == Some(format!("/v1/tracks/{ID}").as_str())
    });
    let mut no_manifesto = pedidos.iter().filter(|request| {
        request.path.split('?').next()
            == Some(format!("/v1/tracks/{ID}/playbackinfopostpaywall").as_str())
    });
    let catalogo = no_catalogo.next().expect("o catálogo é buscado");
    assert!(
        no_catalogo.next().is_none(),
        "o catálogo é buscado uma vez só"
    );
    let manifesto = no_manifesto.next().expect("o playbackinfo é buscado");
    assert!(
        no_manifesto.next().is_none(),
        "o playbackinfo é buscado uma vez só"
    );
    // …e a 2.ª chegou antes de a 1.ª responder (cada resposta custa o
    // atraso: em série, a 2.ª chegaria um atraso inteiro depois).
    let (primeira, segunda) = if catalogo.arrived_at <= manifesto.arrived_at {
        (catalogo.arrived_at, manifesto.arrived_at)
    } else {
        (manifesto.arrived_at, catalogo.arrived_at)
    };
    assert!(
        segunda.duration_since(primeira) < ATRASO,
        "as rotas sobrepõem (2.ª chega antes de a 1.ª responder): {segunda:?} - {primeira:?}"
    );
}

/// Com o manifesto da fase 1 guardado, o resolver não reconfere o
/// catálogo: a fase 1 (filtro ligado) + o resolve somam UMA chamada só.
#[gpui_kit::test]
async fn resolver_nao_reconfere_catalogo_com_manifesto_valido(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    const ID: u64 = 97;
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}"),
        ScriptedResponse::json(200, &track_json(ID)),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{ID}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(ID, "https://cdn-teste/guardado.mp4?token=t1~x"),
        ),
    );
    let api = test_api(&server);
    let manifests = super::ManifestCache::default();
    let guardados = manifests.clone();
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let inflight = super::ResolveInflight::default();
    let (motor, _) = crate::runtime::spawn(async move {
        super::resolve_one(
            &api,
            AudioQuality::High,
            NO_EXPLICIT,
            TrackId(ID),
            None,
            &manifests,
            None,
            pending,
            inflight,
        )
        .await
    })
    .await
    .expect("a tarefa acaba")
    .expect("a fase 1 resolve com o filtro ligado");
    assert_eq!(
        hits(&server, "GET", &format!("/v1/tracks/{ID}")).len(),
        1,
        "a fase 1 busca o catálogo uma vez"
    );
    let resolver = Arc::new(super::LibraryResolver {
        slot: Arc::new(Mutex::new(Some(test_api(&server)))),
        adaptive: Arc::new(Mutex::new(AdaptiveQuality::new(AudioQuality::High))),
        restoring: Arc::new(AtomicBool::new(false)),
        local: Arc::new(Mutex::new(None)),
        content: Arc::new(Mutex::new(NO_EXPLICIT)),
        videos: Arc::new(Mutex::new(HashSet::new())),
        manifests: guardados,
        audio_cache: None,
        pending: Arc::new(Mutex::new(HashMap::new())),
        video_quality: Arc::new(Mutex::new(super::VideoQuality::default())),
    });
    let saida = {
        let resolver = Arc::clone(&resolver);
        thread::spawn(move || resolver.resolve(&motor))
            .join()
            .expect("thread do resolve")
    };
    saida.expect("o manifesto guardado resolve sem rede");
    assert_eq!(
        hits(&server, "GET", &format!("/v1/tracks/{ID}")).len(),
        1,
        "o resolver reconferiu o catálogo com o manifesto válido"
    );
}

/// O BTS em fluxo alimenta o cache de áudio: janelas contíguas a partir
/// do zero guardam o arquivo completo; seek (furo) abandona sem guardar;
/// Range ignorado monta da cauda e guarda.
#[test]
fn cache_fluxo_bts_acumula_janelas_e_abandona_seek() {
    use tidalgpui_engine::RangeDone;
    use tidalgpui_engine::cache::{AudioCache, CacheMeta};
    use tidalgpui_engine::decode::Container;

    /// Serve em pedaços de 1 KiB; com `resumed: false`, ignora o
    /// deslocamento e devolve o corpo do zero (como o `TidalApi` num 200).
    struct Fatiado {
        bytes: Vec<u8>,
        resumed: bool,
    }
    impl Fetch for Fatiado {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            panic!("o fluxo usa janelas, não o corpo inteiro");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            let total = self.bytes.len() as u64;
            let from = if !self.resumed && offset > 0 {
                0
            } else {
                offset as usize
            };
            let mut completo = true;
            for pedaco in self.bytes[from..].chunks(1024) {
                if !sink(pedaco, Some(total)) {
                    completo = false;
                    break;
                }
            }
            Ok(RangeDone {
                resumed: self.resumed || offset == 0,
                complete: completo,
                total: Some(total),
            })
        }
    }

    /// Baixa a URL pelo fetch em janelas, como o `RangeReader` do motor:
    /// cada chamada toma `min(entregue, falta)` e o deslocamento avança
    /// só pelo que foi TOMADO (não pelo entregue).
    fn baixa(fetch: &super::CachingFetch, url: &str, passo: u64, total: u64) {
        let mut at = 0u64;
        while at < total {
            let mut falta = passo;
            let mut tomados = 0u64;
            fetch
                .get_range(url, at, &mut |data: &[u8], _| {
                    let toma = data.len().min(falta as usize) as u64;
                    tomados += toma;
                    falta -= toma;
                    falta > 0
                })
                .expect("janela");
            assert!(tomados > 0, "a janela não entregou nada");
            at += tomados;
        }
    }

    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 64 * 1024 * 1024);
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let total = bytes.len() as u64;
    // O lado dos metadados, sem o qual nada entra no disco (a fase 1 o
    // grava junto do registro — o `prune` limpa lado órfão de passagem).
    fn lado(cache: &AudioCache, track: u64) {
        cache
            .store_meta(
                track,
                &CacheMeta {
                    title: format!("Faixa {track}"),
                    artist: "Artista".to_string(),
                    duration_secs: 369,
                    explicit: false,
                    ai: false,
                },
            )
            .expect("lado");
    }
    lado(&cache, 7);

    // Completo em janelas: guarda com os bytes idênticos e limpa o voo.
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let fetch = super::CachingFetch::new(
        Arc::new(Fatiado {
            bytes: bytes.clone(),
            resumed: true,
        }),
        Some(cache.clone()),
        pending.clone(),
    );
    pending.lock().expect("áudio pendente").insert(
        "https://cdn-teste/inteira.mp4?token=t1~a".to_string(),
        super::PendingAudioEntry::Bts {
            track: 7,
            quality: "HIGH".to_string(),
            container: Container::Mp4,
        },
    );
    baixa(
        &fetch,
        "https://cdn-teste/inteira.mp4?token=t1~a",
        5000,
        total,
    );
    let hit = cache
        .find(7, "HIGH")
        .expect("o fluxo completo entra no disco");
    assert_eq!(
        std::fs::read(&hit.path).expect("bytes guardados"),
        bytes,
        "o guardado diverge do stream"
    );
    assert!(
        !pending
            .lock()
            .expect("áudio pendente")
            .contains_key("https://cdn-teste/inteira.mp4?token=t1~a"),
        "o voo sai do mapa ao guardar"
    );

    // Seek no meio: o furo abandona — nem o resto completo guarda.
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let fetch = super::CachingFetch::new(
        Arc::new(Fatiado {
            bytes: bytes.clone(),
            resumed: true,
        }),
        Some(cache.clone()),
        pending.clone(),
    );
    let url = "https://cdn-teste/seek.mp4?token=t1~b";
    pending.lock().expect("áudio pendente").insert(
        url.to_string(),
        super::PendingAudioEntry::Bts {
            track: 8,
            quality: "HIGH".to_string(),
            container: Container::Mp4,
        },
    );
    lado(&cache, 8);
    // Primeira janela curta, depois um salto (furo), depois o resto.
    fetch
        .get_range(url, 0, &mut |_, _| false)
        .expect("primeira janela");
    fetch
        .get_range(url, 20_000, &mut |_, _| true)
        .expect("janela do salto");
    baixa(&fetch, url, 5000, total);
    assert!(
        cache.find(8, "HIGH").is_none(),
        "o fluxo com seek não entra no disco"
    );

    // Range ignorado: o corpo vem do zero e a cauda monta o completo.
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let fetch = super::CachingFetch::new(
        Arc::new(Fatiado {
            bytes: bytes.clone(),
            resumed: false,
        }),
        Some(cache.clone()),
        pending.clone(),
    );
    let url = "https://cdn-teste/ignorado.mp4?token=t1~c";
    pending.lock().expect("áudio pendente").insert(
        url.to_string(),
        super::PendingAudioEntry::Bts {
            track: 9,
            quality: "HIGH".to_string(),
            container: Container::Mp4,
        },
    );
    lado(&cache, 9);
    // Como o leitor do motor: abre com a primeira janela e puxa o resto
    // de uma vez — o corpo vem do zero e a cauda monta o completo.
    fetch
        .get_range(url, 0, &mut |_, _| false)
        .expect("primeira janela");
    fetch
        .get_range(url, 1024, &mut |_, _| true)
        .expect("o resto de uma vez");
    let hit = cache
        .find(9, "HIGH")
        .expect("o Range ignorado monta o completo");
    assert_eq!(
        std::fs::read(&hit.path).expect("bytes guardados"),
        bytes,
        "o montado diverge do stream"
    );
    assert_eq!(
        fetch.bytes_em_memoria(),
        0,
        "o fluxo em voo não retém bytes em RAM"
    );
}

/// O BTS em pedaços desalinhados guarda o completo e toca offline: o
/// fetch entrega o corpo em pedaços de 8 KiB (faixa 900) e de 1 KiB
/// (faixa 901), lidos pelo `RangeReader` de verdade em blocos de 1–32
/// KiB como o `MediaSourceStream`; ao fim, o cache tem o arquivo com os
/// bytes idênticos e a 2.ª reprodução sem rede toca.
#[gpui_kit::test]
async fn cache_bts_guarda_com_pedacos_desalinhados(cx: &mut TestAppContext) {
    use tidalgpui_engine::RangeDone;
    use tidalgpui_engine::cache::AudioCache;

    /// O corpo em pedaços fixos, honrando a parada do `sink` (como a
    /// rede): nunca o corpo inteiro de uma vez.
    struct Fatiado {
        arquivos: HashMap<String, (Vec<u8>, usize)>,
        chamadas: AtomicUsize,
    }

    impl Fetch for Fatiado {
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.chamadas.fetch_add(1, Ordering::SeqCst);
            self.arquivos
                .get(url)
                .map(|(bytes, _)| bytes.clone())
                .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
        }

        fn get_range(
            &self,
            url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            self.chamadas.fetch_add(1, Ordering::SeqCst);
            let (bytes, pedaco) = self
                .arquivos
                .get(url)
                .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))?;
            let total = Some(bytes.len() as u64);
            let mut at = offset as usize;
            if at > bytes.len() {
                return Ok(RangeDone {
                    resumed: false,
                    complete: false,
                    total,
                });
            }
            let mut completo = true;
            while at < bytes.len() {
                let fim = (at + pedaco).min(bytes.len());
                if !sink(&bytes[at..fim], total) {
                    completo = false;
                    break;
                }
                at = fim;
            }
            Ok(RangeDone {
                resumed: true,
                complete: completo,
                total,
            })
        }
    }

    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 64 * 1024 * 1024);
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    for id in [900u64, 901] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &track_json(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(
                200,
                &bts_playbackinfo(id, &format!("https://cdn-teste/audio-{id}.mp4?token=t1~x")),
            ),
        );
    }
    let mut arquivos = HashMap::new();
    arquivos.insert(
        "https://cdn-teste/audio-900.mp4?token=t1~x".to_string(),
        (bytes.clone(), 8 * 1024),
    );
    arquivos.insert(
        "https://cdn-teste/audio-901.mp4?token=t1~x".to_string(),
        (bytes.clone(), 1024),
    );
    let fetch = Arc::new(Fatiado {
        arquivos,
        chamadas: AtomicUsize::new(0),
    });
    let session = signed_in_session(cx, &server).await;
    let player = cx.new(|cx| {
        Player::with_cached_parts(
            Box::new(pacing_factory().0),
            fetch.clone(),
            session,
            AudioQuality::Lossless,
            cache.clone(),
            cx,
        )
    });

    // As duas faixas tocam e guardam o arquivo idêntico ao original.
    for id in [900u64, 901] {
        player.update(cx, |player, cx| player.play_ids(&[TrackId(id)], cx));
        until(cx, Duration::from_secs(10), || {
            cache.find(id, "HIGH").is_some()
        })
        .await;
        let hit = cache
            .find(id, "HIGH")
            .expect("o fluxo completo entra no disco");
        assert_eq!(
            std::fs::read(&hit.path).expect("bytes guardados"),
            bytes,
            "o guardado da faixa {id} diverge do stream"
        );
    }
    // A rede cai: a 2.ª reprodução não pode buscar nada — e toca mesmo
    // assim, do disco, sem nenhuma chamada a mais no fetch.
    let antes = fetch.chamadas.load(Ordering::SeqCst);
    drop(server);
    player.update(cx, |player, cx| player.play_ids(&[TrackId(900)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    assert_eq!(
        fetch.chamadas.load(Ordering::SeqCst),
        antes,
        "a 2.ª reprodução veio do disco, sem rede"
    );
}

/// O fluxo em voo não retém o arquivo em RAM: 9 faixas abertas e
/// abandonadas no meio + a corrente ativa — o retido fica abaixo do
/// teto, o LRU expulsa os abandonos e a corrente nunca cai.
#[test]
fn cache_fluxo_nao_retem_em_ram() {
    use tidalgpui_engine::cache::{AudioCache, CacheMeta};
    use tidalgpui_engine::decode::Container;

    struct Fatiado {
        bytes: Vec<u8>,
    }

    impl Fetch for Fatiado {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            panic!("o fluxo usa janelas, não o corpo inteiro");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<tidalgpui_engine::RangeDone, FetchError> {
            use tidalgpui_engine::RangeDone;
            let total = Some(self.bytes.len() as u64);
            let mut at = (offset as usize).min(self.bytes.len());
            let mut completo = true;
            while at < self.bytes.len() {
                let fim = (at + 8192).min(self.bytes.len());
                if !sink(&self.bytes[at..fim], total) {
                    completo = false;
                    break;
                }
                at = fim;
            }
            Ok(RangeDone {
                resumed: true,
                complete: completo,
                total,
            })
        }
    }

    fn partes(cache: &AudioCache) -> usize {
        std::fs::read_dir(cache.dir())
            .expect("dir do cache")
            .flatten()
            .filter(|item| {
                let nome = item.file_name().to_string_lossy().into_owned();
                nome.starts_with('.') && nome.ends_with(".part")
            })
            .count()
    }

    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    let cache = AudioCache::new(tmp.path().join("audio"), 64 * 1024 * 1024);
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let fetch = super::CachingFetch::new(
        Arc::new(Fatiado {
            bytes: bytes.clone(),
        }),
        Some(cache.clone()),
        pending.clone(),
    );
    for id in 1..=10u64 {
        cache
            .store_meta(
                id,
                &CacheMeta {
                    title: format!("Faixa {id}"),
                    artist: "Artista".to_string(),
                    duration_secs: 369,
                    explicit: false,
                    ai: false,
                },
            )
            .expect("lado");
        let url = format!("https://cdn-teste/fluxo-{id}.mp4?token=t1~x");
        pending.lock().expect("áudio pendente").insert(
            url.clone(),
            super::PendingAudioEntry::Bts {
                track: id,
                quality: "HIGH".to_string(),
                container: Container::Mp4,
            },
        );
    }
    // Abre 8 fluxos (o teto); a corrente (faixa 1) tem append novo e
    // vira a mais recente.
    for id in [1u64, 2, 3, 4, 5, 6, 7, 8] {
        let url = format!("https://cdn-teste/fluxo-{id}.mp4?token=t1~x");
        fetch
            .get_range(&url, 0, &mut |_, _| false)
            .expect("primeira janela");
    }
    fetch
        .get_range(
            "https://cdn-teste/fluxo-1.mp4?token=t1~x",
            8192,
            &mut |_, _| false,
        )
        .expect("append da corrente");
    // Mais dois fluxos: o LRU expulsa os mais velhos sem append (2 e 3),
    // nunca a corrente ativa (faixa 1).
    for id in [9u64, 10] {
        let url = format!("https://cdn-teste/fluxo-{id}.mp4?token=t1~x");
        fetch
            .get_range(&url, 0, &mut |_, _| false)
            .expect("primeira janela");
    }
    assert!(
        fetch.bytes_em_memoria() < 64 * 1024,
        "o fluxo em voo não retém o arquivo em RAM"
    );
    assert!(partes(&cache) <= 8, "o LRU expulsa os abandonos");
    assert!(
        pending
            .lock()
            .expect("áudio pendente")
            .contains_key("https://cdn-teste/fluxo-1.mp4?token=t1~x"),
        "a faixa corrente não é despejada"
    );
    // Os abandonos caem com um salto no meio; a corrente completa e o
    // disco tem os bytes idênticos, sem staging órfão.
    for id in 2..=10u64 {
        let url = format!("https://cdn-teste/fluxo-{id}.mp4?token=t1~x");
        fetch
            .get_range(&url, 50_000, &mut |_, _| true)
            .expect("salto abandona");
        assert!(
            !pending.lock().expect("áudio pendente").contains_key(&url),
            "o fluxo com seek sai dos mapas"
        );
    }
    // A corrente completa a partir do staging: o disco fica idêntico.
    let url1 = "https://cdn-teste/fluxo-1.mp4?token=t1~x";
    let mut at = fetch
        .fluxos
        .lock()
        .expect("fluxos")
        .get(url1)
        .map(|fluxo| fluxo.escrito)
        .unwrap_or(0);
    let total = bytes.len() as u64;
    while at < total {
        let mut falta = 8192u64;
        let mut tomados = 0u64;
        fetch
            .get_range(url1, at, &mut |data: &[u8], _| {
                let toma = data.len().min(falta as usize) as u64;
                tomados += toma;
                falta -= toma;
                falta > 0
            })
            .expect("janela da corrente");
        assert!(tomados > 0, "a corrente avança");
        at += tomados;
    }
    let hit = cache.find(1, "HIGH").expect("a corrente entra no disco");
    assert_eq!(
        std::fs::read(&hit.path).expect("bytes guardados"),
        bytes,
        "o guardado diverge do stream"
    );
    assert_eq!(partes(&cache), 0, "nada de staging órfão");
    assert_eq!(fetch.bytes_em_memoria(), 0, "nada retido em RAM no fim");
}

/// Completar um fluxo (rename) não segura os locks dos mapas: outro URL
/// faz `get_range` no meio da promoção — sem deadlock e sem erro.
#[test]
fn cache_store_nao_segura_lock() {
    use std::sync::Barrier;
    use tidalgpui_engine::cache::{AudioCache, CacheMeta};
    use tidalgpui_engine::decode::Container;

    struct Fatiado {
        bytes: Vec<u8>,
    }

    impl Fetch for Fatiado {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            panic!("o fluxo usa janelas, não o corpo inteiro");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<tidalgpui_engine::RangeDone, FetchError> {
            use tidalgpui_engine::RangeDone;
            let total = Some(self.bytes.len() as u64);
            let mut at = (offset as usize).min(self.bytes.len());
            let mut completo = true;
            while at < self.bytes.len() {
                let fim = (at + 8192).min(self.bytes.len());
                if !sink(&self.bytes[at..fim], total) {
                    completo = false;
                    break;
                }
                at = fim;
            }
            Ok(RangeDone {
                resumed: true,
                complete: completo,
                total,
            })
        }
    }

    let tmp = tempfile::tempdir().expect("dir temporário do teste");
    // O dir cheio de áudios velhos deixa a poda da promoção lenta (ela
    // remove milhares de arquivos): a janela em que o outro URL tem que
    // passar sem esperar. Nomes válidos de áudio para contarem no teto.
    for i in 0..5000u32 {
        let nome = format!("{}-LOW.m4a", 900_000 + i);
        std::fs::write(tmp.path().join("audio").join(&nome), b"x")
            .or_else(|_| {
                std::fs::create_dir_all(tmp.path().join("audio"))
                    .and_then(|_| std::fs::write(tmp.path().join("audio").join(&nome), b"x"))
            })
            .expect("lixo da poda");
    }
    let cache = AudioCache::new(tmp.path().join("audio"), 1024);
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    for id in [1u64, 2] {
        cache
            .store_meta(
                id,
                &CacheMeta {
                    title: format!("Faixa {id}"),
                    artist: "Artista".to_string(),
                    duration_secs: 369,
                    explicit: false,
                    ai: false,
                },
            )
            .expect("lado");
    }
    let pending: super::PendingAudio = Arc::new(Mutex::new(HashMap::new()));
    let fetch = Arc::new(super::CachingFetch::new(
        Arc::new(Fatiado {
            bytes: bytes.clone(),
        }),
        Some(cache.clone()),
        pending.clone(),
    ));
    for (id, url) in [
        (1u64, "https://cdn-teste/a.mp4?token=t1~x"),
        (2u64, "https://cdn-teste/b.mp4?token=t1~x"),
    ] {
        pending.lock().expect("áudio pendente").insert(
            url.to_string(),
            super::PendingAudioEntry::Bts {
                track: id,
                quality: "HIGH".to_string(),
                container: Container::Mp4,
            },
        );
    }
    // A enche o staging quase até o fim (falta uma janela).
    let total = bytes.len() as u64;
    let mut at = 0u64;
    while at + 8192 < total {
        let mut tomados = 0u64;
        fetch
            .get_range(
                "https://cdn-teste/a.mp4?token=t1~x",
                at,
                &mut |data: &[u8], _| {
                    let toma = data.len().min((8192 - tomados) as usize) as u64;
                    tomados += toma;
                    tomados < 8192
                },
            )
            .expect("janela de A");
        at += tomados;
    }
    // B martela em paralelo até A terminar; A promove no meio: cada
    // chamada de B marca o instante de começo e fim — as inteiramente
    // dentro da promoção provam que nada esperou o store.
    let barreira = Arc::new(Barrier::new(2));
    let janela: Arc<Mutex<Option<(std::time::Instant, std::time::Instant)>>> =
        Arc::new(Mutex::new(None));
    let durante: Arc<Mutex<Vec<(std::time::Instant, std::time::Instant)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let pronto = Arc::new(AtomicBool::new(false));
    let fetch_b = Arc::clone(&fetch);
    let barreira_b = Arc::clone(&barreira);
    let durante_b = Arc::clone(&durante);
    let pronto_b = Arc::clone(&pronto);
    let maestria = thread::spawn(move || {
        barreira_b.wait();
        // Sempre do zero e só a 1.ª janela: o fluxo de B nunca completa
        // (não promove nem some dos mapas), mas cada chamada passa pelos
        // locks — é a contenção que o teste mede.
        while !pronto_b.load(Ordering::SeqCst) {
            let comeco = std::time::Instant::now();
            let mut tomados = 0u64;
            fetch_b
                .get_range(
                    "https://cdn-teste/b.mp4?token=t1~x",
                    0,
                    &mut |data: &[u8], _| {
                        let toma = data.len().min((8192 - tomados) as usize) as u64;
                        tomados += toma;
                        tomados < 8192
                    },
                )
                .expect("janela de B");
            let fim = std::time::Instant::now();
            durante_b.lock().expect("tempos").push((comeco, fim));
        }
    });
    barreira.wait();
    // A última janela completa e promove (poda lenta no meio).
    let antes = std::time::Instant::now();
    let mut tomados = 0u64;
    fetch
        .get_range(
            "https://cdn-teste/a.mp4?token=t1~x",
            at,
            &mut |data: &[u8], _| {
                tomados += data.len() as u64;
                true
            },
        )
        .expect("janela final de A");
    let depois = std::time::Instant::now();
    *janela.lock().expect("janela") = Some((antes, depois));
    pronto.store(true, Ordering::SeqCst);
    maestria.join().expect("B termina sem deadlock");
    assert!(tomados > 0);
    let (w0, w1) = janela.lock().expect("janela").expect("promoção medida");
    let dentro = durante
        .lock()
        .expect("tempos")
        .iter()
        .filter(|(comeco, fim)| *comeco >= w0 && *fim <= w1)
        .count();
    assert!(
        dentro >= 5,
        "B passou {dentro}x no meio da promoção de A (sem esperar o store)"
    );
    assert!(
        cache.find(1, "HIGH").is_some(),
        "A promoveu apesar da concorrência"
    );
}
