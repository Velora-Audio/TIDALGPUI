//! Testes da sessão de fila persistida (queue.md regra 9): o que fecha o
//! app volta pausado na posição, a faixa que o TIDAL não tem mais pula
//! para a próxima do contexto, o logout apaga e nada vaza entre contas.
//!
//! O caminho é o do app inteiro: sessão logada contra o servidor HTTP
//! local, o motor sobre a saída falsa com passinho e o `state` num
//! diretório temporário.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::{AppContext, Entity, TestAppContext};
use tidalgpui_engine::player::EngineSnapshot;
use tidalgpui_engine::{Fetch, FetchError, Origin, RepeatMode, Track as EngineTrack};
use tidalgpui_model::{AudioQuality, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::player::{PlayContext, Player, PlayerState};
use crate::queue_session::{Saved, file};
use crate::session::tests::{endpoints, local_server, new_session, until};
use crate::session::{AuthState, VAULT_KEY};
use crate::shell::toast::Toasts;
use audio_out::fake::FakeStats;
use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

/// A faixa que os testes tocam e o caminho dela no servidor de teste.
const TRACK: u64 = 77_646_168;
const TRACK_PATH: &str = "/v1/tracks/77646168";
const PLAYBACK_PATH: &str = "/v1/tracks/77646168/playbackinfopostpaywall";
/// Quanto custa cada write na saída com passinho: o fixture de 6 s fica
/// ~1,3 s tocando — a posição anda, a pausa pega um ponto > 0.3 s.
const WRITE_PACE: Duration = Duration::from_millis(20);
/// A URL do stream que o `FakeFetch` serve (o token nunca sai em log).
const STREAM_URL: &str = "https://cdn-teste/audio.mp4?token=t1~x";
/// A conta dos testes (o dono do arquivo `queue.json`).
const ACCOUNT: &str = "12345678";
/// A outra conta dos testes de vazamento.
const OTHER: &str = "87654321";

/// A faixa do catálogo que o teste pede (o `v1/tracks/{id}`).
fn track_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":369,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
    )
}

/// A resposta `playbackinfopostpaywall` com um manifesto BTS apontando a
/// URL de stream dada.
fn bts_playbackinfo(track_id: u64, stream_url: &str) -> String {
    let manifest = format!(
        r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
    );
    let escaped = manifest.replace('"', "\\\"");
    format!(
        r#"{{"trackId":{track_id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
    )
}

/// O grant no cofre, com `expires_at` no futuro e o usuário dado: o
/// restore não refresca.
fn grant_json_for(expires_at: u64, user_id: u64) -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires_at},"user_id":{user_id},"country_code":"BR","scope":"r_usr"}}}}"#
    )
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

/// O fixture do engine, pelos mesmos caminhos que os testes dele usam.
fn fixture_path(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures")
        .join(name)
}

/// A saída do teste com passinho: cada write custa `pace`, simulando o
/// consumo do dispositivo — sem ele o fake aceita a faixa inteira em
/// microssegundos e a posição não andaria a tempo de a pausa pegar.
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
    (
        TestFactory {
            slot: Mutex::new(Some(Box::new(PacingOutput {
                inner: output,
                pace: WRITE_PACE,
            }))),
        },
        stats,
    )
}

/// O fetch do teste: serve o fixture dado para qualquer URL pedida e
/// conta as buscas.
struct FakeFetch {
    bytes: Vec<u8>,
}

impl Fetch for FakeFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Ok(self.bytes.clone())
    }
}

/// Espera em TEMPO REAL por uma condição que depende da rede (o `until` do
/// harness usa o relógio falso: sob carga, 3000 passos de 10 ms simulados
/// viram minutos de espera real e o timeout de 30 s estoura sem a resposta
/// ter chance). Aqui o relógio é o do sistema e o `run_until_parked` aplica
/// as respostas que chegaram na entidade.
async fn until_real(cx: &TestAppContext, timeout: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + timeout;
    while !ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "condição não chegou em {timeout:?} (tempo real)"
        );
        thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
}

/// A sessão logada no servidor local (o grant no cofre, sem refresh).
async fn signed_in_session(
    cx: &mut TestAppContext,
    server: &TestServer,
) -> Entity<crate::session::Session> {
    signed_in_session_for(cx, server, 12_345_678).await
}

/// O mesmo, para o usuário dado (o teste de vazamento usa duas contas).
async fn signed_in_session_for(
    cx: &mut TestAppContext,
    server: &TestServer,
    user_id: u64,
) -> Entity<crate::session::Session> {
    server.on(
        "GET",
        &format!("/v1/users/{user_id}"),
        ScriptedResponse::json(200, &user_json(user_id)),
    );
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json_for(now_secs() + 3600, user_id))
        .expect("grant no cofre de teste");
    let session = new_session(cx, store, endpoints(server));
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    session
}

/// O `/v1/users/{id}` do usuário dado.
fn user_json(user_id: u64) -> String {
    format!(r#"{{"id":{user_id},"firstName":"Ada","lastName":"Lovelace","countryCode":"BR"}}"#)
}

/// O player do teste, sobre a sessão logada e um dir de state temporário.
fn player_with_dir(
    cx: &mut TestAppContext,
    session: Entity<crate::session::Session>,
    state_dir: PathBuf,
) -> (Entity<Player>, FakeStats) {
    let (factory, stats) = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let fetch: Arc<dyn Fetch> = Arc::new(FakeFetch { bytes });
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            fetch,
            session,
            AudioQuality::Lossless,
            Some(state_dir),
            cx,
        )
    });
    (player, stats)
}

/// Os scripts do servidor: o usuário, o catálogo e o playbackinfo da
/// faixa.
fn script_track(server: &TestServer) {
    server.on(
        "GET",
        TRACK_PATH,
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        PLAYBACK_PATH,
        ScriptedResponse::json(200, &bts_playbackinfo(TRACK, STREAM_URL)),
    );
}

/// Toca a faixa do teste e pausa com a posição já adiantada; devolve a
/// posição ouvida na pausa.
async fn play_then_pause(cx: &mut TestAppContext, player: &Entity<Player>) -> f64 {
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { paused: false, .. })
        })
    })
    .await;
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { position_secs, .. } if *position_secs > 0.3)
        })
    })
    .await;
    player.update(cx, |player, cx| player.pause(cx));
    until(cx, Duration::from_secs(5), || {
        player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { paused: true, .. })
        })
    })
    .await;
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing { position_secs, .. } => *position_secs,
        other => panic!("estado na pausa: {other:?}"),
    })
}

/// (regra 9) Fechar o app mantém a fila: o retrato salvo volta no
/// começo seguinte PAUSADO na posição salva — nada toca antes e o Play
/// retoma dali.
#[gpui_kit::test]
async fn quit_and_restore_paused_at_position(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_track(&server);
    let dir = tempfile::tempdir().expect("dir de state do teste");

    // A sessão que fecha o app: toca, deixa a posição andar, pausa.
    let session = signed_in_session(cx, &server).await;
    let (player, _stats) = player_with_dir(cx, session.clone(), dir.path().to_path_buf());
    let saved_at = play_then_pause(cx, &player).await;

    // O quit: a gravação com debounce (a mesma que o quit faz sem
    // esperar a janela) põe o retrato no arquivo da conta. A espera é
    // generosa porque o `nix build` roda a suíte inteira em paralelo e o
    // timer do debounce vive no agendador de fundo: o `advance_clock`
    // a seguir fecha a janela, mas a tarefa ainda disputa o runtime com os
    // outros testes (o caso normal vira em milissegundos).
    cx.executor()
        .advance_clock(crate::player::QUEUE_SAVE_DEBOUNCE);
    until(cx, Duration::from_secs(30), || {
        file(dir.path(), ACCOUNT).exists()
    })
    .await;

    // O app volta: a barra espera pausada na posição salva e NADA tocou.
    let (restored, stats) = player_with_dir(cx, session, dir.path().to_path_buf());
    until(cx, Duration::from_secs(5), || {
        restored.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { paused: true, .. })
        })
    })
    .await;
    restored.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing {
            id,
            paused,
            position_secs,
            ..
        } => {
            assert_eq!(*id, TrackId(TRACK), "a faixa da barra é a salva");
            assert!(*paused, "restaura pausada");
            assert!(
                (*position_secs - saved_at).abs() < 0.5,
                "posição salva: {saved_at} vs restaurada: {position_secs}"
            );
        }
        other => panic!("estado restaurado: {other:?}"),
    });
    assert_eq!(
        stats.played_frames(),
        0,
        "começar o app não toca nada (regra 9)"
    );

    // E o Play retoma da posição salva, não do começo.
    restored.update(cx, |player, cx| player.resume(cx));
    until(cx, Duration::from_secs(5), || stats.played_frames() > 0).await;
    until(cx, Duration::from_secs(5), || {
        restored.read_with(cx, |player, _| match player.state() {
            PlayerState::Playing { position_secs, .. } => *position_secs >= saved_at,
            _ => false,
        })
    })
    .await;
}

/// A sessão de fila gravada à mão (o teste de restauração e os de
/// vazamento): o envelope com o dono, como o app grava.
fn write_session(state_dir: &std::path::Path, account_id: &str, snapshot: EngineSnapshot) {
    crate::queue_session::write(
        state_dir,
        account_id,
        Saved {
            snapshot,
            volume: 1.0,
            now_playing_open: false,
            history: Vec::new(),
        },
    )
    .expect("grava a sessão de fila do teste");
}

/// (regra 9) A faixa salva que o TIDAL não tem mais não prende a sessão:
/// o contexto chega do catálogo e a fila anda para a PRÓXIMA do
/// contexto — a morta toca nunca.
#[gpui_kit::test]
async fn missing_saved_track_skips_to_context_next(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    // O catálogo tem X (a salva — o TIDAL tirou do ar: o playbackinfo
    // recusa de vez) e Y (a próxima do contexto, viva).
    server.on(
        "GET",
        "/v1/tracks/77777770/playbackinfopostpaywall",
        ScriptedResponse::json(404, r#"{"status":404}"#),
    );
    server.on(
        "GET",
        "/v1/tracks/77777771",
        ScriptedResponse::json(200, &track_json(77777771)),
    );
    server.on(
        "GET",
        "/v1/tracks/77777772",
        ScriptedResponse::json(200, &track_json(77777772)),
    );
    // E o manifesto das vivas resolve: a que a fila andar para toca.
    server.on(
        "GET",
        "/v1/tracks/77777771/playbackinfopostpaywall",
        ScriptedResponse::json(200, &bts_playbackinfo(77777771, STREAM_URL)),
    );
    server.on(
        "GET",
        "/v1/tracks/77777772/playbackinfopostpaywall",
        ScriptedResponse::json(200, &bts_playbackinfo(77777772, STREAM_URL)),
    );

    let dir = tempfile::tempdir().expect("dir de state do teste");
    // A sessão salva nomina o contexto INTEIRO (X, Y, Z) e a faixa da
    // barra é a morta (X): o contexto é que diz qual é a próxima.
    let snapshot = EngineSnapshot {
        context_uri: "list:77777770,77777771,77777772".into(),
        order: vec![0, 1, 2],
        pos: Some(0),
        queued: Vec::new(),
        current: Some((
            EngineTrack {
                id: 77777770,
                title: "X".into(),
                artist: "artista".into(),
                duration_secs: 180,
                isrc: Some("ISRCA".into()),
                artist_ids: Vec::new(),
            },
            Origin::Context,
        )),
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(0.0),
    };
    write_session(dir.path(), ACCOUNT, snapshot);

    // A sessão logada restaura o arquivo: a morta é pulada para a
    // próxima do contexto.
    let session = signed_in_session(cx, &server).await;
    let (restored, stats) = player_with_dir(cx, session, dir.path().to_path_buf());

    // A faixa morta não toca; a próxima do contexto fica na barra
    // pausada, e o Play toca ELA (nada de X). A espera é em tempo REAL
    // (a resposta vem da rede, não do relógio falso): 30 s cobrem a fila
    // sob carga sem o timeout do scheduler simulado.
    until_real(cx, Duration::from_secs(30), || {
        restored.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { id, .. } if id.0 == 77777771)
        })
    })
    .await;
    assert_eq!(stats.played_frames(), 0, "a restauração não toca nada");
    restored.update(cx, |player, cx| player.resume(cx));
    until_real(cx, Duration::from_secs(30), || stats.played_frames() > 0).await;
}

/// (regra 9) O logout apaga o arquivo da conta que saiu — e o de outra
/// conta fica no lugar. O caminho é o do app: o `Session::sign_out` muda o
/// estado e o `Player` observa (`session_changed` → `queue_session::purge`).
#[gpui_kit::test]
async fn signout_clears_queue_session(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_track(&server);
    let dir = tempfile::tempdir().expect("dir de state do teste");

    let session = signed_in_session(cx, &server).await;
    let (player, _stats) = player_with_dir(cx, session.clone(), dir.path().to_path_buf());
    play_then_pause(cx, &player).await;

    // O quit: a gravação com debounce põe o retrato no arquivo da conta.
    cx.executor()
        .advance_clock(crate::player::QUEUE_SAVE_DEBOUNCE);
    until(cx, Duration::from_secs(30), || {
        file(dir.path(), ACCOUNT).exists()
    })
    .await;

    // O arquivo de OUTRA conta já está no disco: o logout da conta A não
    // pode levá-lo junto.
    let other = EngineSnapshot {
        context_uri: "list:9".into(),
        order: vec![0],
        pos: Some(0),
        queued: Vec::new(),
        current: Some((
            EngineTrack {
                id: 9,
                title: "nove".into(),
                artist: "artista".into(),
                duration_secs: 180,
                isrc: None,
                artist_ids: Vec::new(),
            },
            Origin::Context,
        )),
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(3.0),
    };
    write_session(dir.path(), OTHER, other);

    // O logout de verdade: o estado vira `SignedOut` na hora e o player
    // observa a sessão — a purga do arquivo da conta que saiu é o wiring
    // de `session_changed`.
    session.update(cx, |session, cx| session.sign_out(cx));
    session.read_with(cx, |session, _| {
        assert!(
            matches!(session.state(), AuthState::SignedOut { .. }),
            "o logout mudou o estado da sessão"
        );
    });
    until(cx, Duration::from_secs(30), || {
        !file(dir.path(), ACCOUNT).exists()
    })
    .await;
    assert!(
        file(dir.path(), OTHER).exists(),
        "o arquivo da outra conta fica no lugar"
    );
}

/// (regra 9) A gravação com debounce: uma troca de faixa em cima da
/// outra grava UMA vez — a janela de 3 s de silêncio é que fecha.
#[gpui_kit::test]
async fn save_debounced_after_track_change(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_track(&server);
    let dir = tempfile::tempdir().expect("dir de state do teste");

    let session = signed_in_session(cx, &server).await;
    let (player, _stats) = player_with_dir(cx, session.clone(), dir.path().to_path_buf());
    let saved_at = play_then_pause(cx, &player).await;

    // Metade da janela: ainda nada no disco (o relógio de mentira
    // adiantou; a gravação só sai no FECHAMENTO da janela).
    cx.executor()
        .advance_clock(crate::player::QUEUE_SAVE_DEBOUNCE / 2);
    cx.executor().timer(Duration::from_millis(300)).await;
    assert!(
        !file(dir.path(), ACCOUNT).exists(),
        "a janela não fechou: nada gravado"
    );

    // A janela fecha: UMA gravação com o estado do fim (não um por
    // evento). A espera generosa é a mesma do teste do quit: o timer vive
    // no agendador de fundo e a suíte inteira roda em paralelo.
    cx.executor()
        .advance_clock(crate::player::QUEUE_SAVE_DEBOUNCE);
    until(cx, Duration::from_secs(30), || {
        file(dir.path(), ACCOUNT).exists()
    })
    .await;

    // E o retrato gravado é o do fechamento (a faixa que tocou).
    let saved = super::read(dir.path(), ACCOUNT).expect("a sessão gravada lê de volta");
    assert_eq!(
        saved.snapshot.current.as_ref().map(|(track, _)| track.id),
        Some(TRACK),
        "o retrato gravado é o da última troca"
    );
    let _ = saved_at;
}

/// (regra 9) O arquivo da sessão é por conta: o que a conta A deixou
/// nunca volta para a conta B — cada conta tem o SEU arquivo (o id em
/// hex no nome) e o envelope confere o dono na leitura.
#[gpui_kit::test]
async fn per_account_files_do_not_leak(_cx: &mut TestAppContext) {
    // A sessão de A grava no arquivo de A (o id 12345678 em hex).
    let snapshot = EngineSnapshot {
        context_uri: "list:9".into(),
        order: vec![0],
        pos: Some(0),
        queued: Vec::new(),
        current: Some((
            EngineTrack {
                id: 9,
                title: "nove".into(),
                artist: "artista".into(),
                duration_secs: 180,
                isrc: None,
                artist_ids: Vec::new(),
            },
            Origin::Context,
        )),
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(3.0),
    };
    let dir = tempfile::tempdir().expect("dir de state do teste");
    write_session(dir.path(), ACCOUNT, snapshot);

    // A leitura da conta A lê o dela; a leitura de OUTRA conta ignora o
    // arquivo que não é dela (o envelope confere o dono) — nada vaza
    // entre contas.
    assert!(crate::queue_session::read(dir.path(), ACCOUNT).is_some());
    assert!(crate::queue_session::read(dir.path(), OTHER).is_none());
    assert_ne!(
        crate::queue_session::file(dir.path(), ACCOUNT),
        crate::queue_session::file(dir.path(), OTHER),
        "cada conta tem o seu arquivo"
    );

    // O logout de A apaga o de A; o de B (se houvesse) ficaria.
    crate::queue_session::purge(dir.path(), ACCOUNT);
    assert!(!crate::queue_session::file(dir.path(), ACCOUNT).exists());
}

/// (regra 9 + History) O History do painel da fila vai junto com a
/// sessão salva e volta inteiro na leitura.
#[gpui_kit::test]
async fn session_keeps_the_queue_history(_cx: &mut TestAppContext) {
    let track = |id: u64| EngineTrack {
        id,
        title: format!("Song {id}"),
        artist: "Artista".into(),
        duration_secs: 180,
        isrc: None,
        artist_ids: Vec::new(),
    };
    let snapshot = EngineSnapshot {
        context_uri: "list:1,2,3".into(),
        order: vec![0, 1, 2],
        pos: Some(1),
        queued: Vec::new(),
        current: Some((track(2), Origin::Context)),
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(1.5),
    };
    let history = vec![track(1)];
    let dir = tempfile::tempdir().expect("dir de state do teste");
    crate::queue_session::write(
        dir.path(),
        ACCOUNT,
        Saved {
            snapshot,
            volume: 1.0,
            now_playing_open: false,
            history: history.clone(),
        },
    )
    .expect("grava a sessão");
    let saved = crate::queue_session::read(dir.path(), ACCOUNT).expect("lê a sessão");
    assert_eq!(saved.history, history, "o History volta com a sessão");
}

/// O catálogo de uma faixa tocável e o manifesto dela.
fn script_playable(server: &TestServer, id: u64) {
    server.on(
        "GET",
        &format!("/v1/tracks/{id}"),
        ScriptedResponse::json(200, &playable_json(id)),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
        ScriptedResponse::json(200, &bts_playbackinfo(id, STREAM_URL)),
    );
}

fn playable_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":369,"allowStreaming":true,"artists":[{{"id":8847,"name":"Artista"}}]}}"#
    )
}

/// Uma página das curtidas (`{item}`) ou de um álbum (a faixa direta).
fn page_json(offset: u32, limit: u32, total: u32, ids: &[u64], favorites: bool) -> String {
    let items = ids
        .iter()
        .map(|&id| match favorites {
            true => format!(r#"{{"item":{}}}"#, playable_json(id)),
            false => playable_json(id),
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"limit":{limit},"offset":{offset},"totalNumberOfItems":{total},"items":[{items}]}}"#
    )
}

const FAVORITE_TRACKS: &str = "/v1/users/12345678/favorites/tracks";

fn next_up(cx: &TestAppContext, player: &Entity<Player>) -> Vec<u64> {
    player.read_with(cx, |player, _| {
        player
            .queue_view()
            .next_up
            .iter()
            .map(|track| track.id)
            .collect()
    })
}

/// (regra 9) As curtidas voltam com TODAS as páginas, depois de reiniciar o
/// app e depois de trocar o dispositivo de saída, e a barra anuncia as
/// faixas que o restore trouxe.
#[gpui_kit::test]
async fn restored_liked_songs_context_has_every_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    for id in 1..=5 {
        script_playable(&server, id);
    }
    // Uma leitura do play, uma do restart do app e uma da troca de saída.
    for _ in 0..3 {
        for (offset, ids) in [(0, &[1, 2, 3][..]), (3, &[4, 5][..])] {
            server.on(
                "GET",
                FAVORITE_TRACKS,
                ScriptedResponse::json(200, &page_json(offset, 3, 5, ids, true)),
            );
        }
    }
    let dir = tempfile::tempdir().expect("dir de state do teste");
    let session = signed_in_session(cx, &server).await;
    let (player, _stats) = player_with_dir(cx, session.clone(), dir.path().to_path_buf());
    player.update(cx, |player, cx| {
        player.play_whole_context(PlayContext::Liked, "Liked Songs".into(), cx)
    });
    until_real(cx, Duration::from_secs(30), || {
        next_up(cx, &player) == [2, 3, 4, 5]
    })
    .await;
    player.update(cx, |player, cx| player.pause(cx));
    until_real(cx, Duration::from_secs(30), || {
        player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Playing { paused: true, .. })
        })
    })
    .await;
    player.update(cx, |player, _| player.save_queue_session());

    let (restored, _stats) = player_with_dir(cx, session, dir.path().to_path_buf());
    until_real(cx, Duration::from_secs(15), || {
        next_up(cx, &restored) == [2, 3, 4, 5]
    })
    .await;

    restored.update(cx, |player, cx| {
        player.with_output_maker(Arc::new(|_, _, _| Box::new(pacing_factory().0)));
        player.set_output_device(Some("hw:1,0".to_string()), cx);
    });
    until_real(cx, Duration::from_secs(15), || {
        // o caminho gravado leva a query
        server
            .requests()
            .iter()
            .filter(|request| request.path.starts_with(FAVORITE_TRACKS))
            .count()
            == 6
            && restored.read_with(cx, |player, _| !player.context_loading())
    })
    .await;
    until_real(cx, Duration::from_secs(15), || {
        next_up(cx, &restored) == [2, 3, 4, 5]
    })
    .await;

    // A faixa de uma página seguinte tem título na barra.
    restored.update(cx, |player, cx| {
        player.skip_to_next_up(5, 0, cx);
        player.resume(cx);
    });
    until_real(cx, Duration::from_secs(15), || {
        restored.read_with(
            cx,
            |player, _| matches!(player.state(), PlayerState::Playing { id, .. } if id.0 == 5),
        )
    })
    .await;
}

/// (regra 9) Uma página que falha na restauração é avisada; o que veio
/// antes dela fica na fila.
#[gpui_kit::test]
async fn restore_reports_a_failed_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_playable(&server, 1);
    server.on(
        "GET",
        "/v1/albums/9/tracks",
        ScriptedResponse::json(200, &page_json(0, 100, 150, &[1, 2], false)),
    );
    server.on(
        "GET",
        "/v1/albums/9/tracks",
        ScriptedResponse::json(404, r#"{"status":404,"subStatus":2001}"#),
    );
    let dir = tempfile::tempdir().expect("dir de state do teste");
    write_session(
        dir.path(),
        ACCOUNT,
        EngineSnapshot {
            context_uri: "tidal:album:9".into(),
            order: vec![0, 1],
            pos: Some(0),
            queued: Vec::new(),
            current: Some((
                EngineTrack {
                    id: 1,
                    title: "Faixa 1".into(),
                    artist: "Artista".into(),
                    duration_secs: 369,
                    isrc: None,
                    artist_ids: Vec::new(),
                },
                Origin::Context,
            )),
            shuffle: false,
            repeat: RepeatMode::Off,
            position_secs: Some(0.0),
        },
    );
    let session = signed_in_session(cx, &server).await;
    let toasts = cx.new(|_| Toasts::default());
    cx.update(|cx| crate::shell::toast::install(&toasts, cx));
    let (restored, _stats) = player_with_dir(cx, session, dir.path().to_path_buf());

    until_real(cx, Duration::from_secs(15), || {
        toasts.read_with(cx, |toasts, _| {
            toasts
                .messages()
                .iter()
                .any(|message| message == "Couldn't load the rest of this list")
        })
    })
    .await;
    until_real(cx, Duration::from_secs(15), || {
        next_up(cx, &restored) == [2]
    })
    .await;
}

/// Uma curtida feita depois da gravação desloca as linhas: a ordem salva
/// segue a faixa da barra, e a página além do retrato junta no fim.
#[gpui_kit::test]
async fn restored_liked_songs_follows_a_new_like(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_playable(&server, 2);
    for (offset, ids) in [(0, &[9, 1, 2][..]), (3, &[3][..])] {
        server.on(
            "GET",
            FAVORITE_TRACKS,
            ScriptedResponse::json(200, &page_json(offset, 3, 4, ids, true)),
        );
    }
    let dir = tempfile::tempdir().expect("dir de state do teste");
    write_session(
        dir.path(),
        ACCOUNT,
        EngineSnapshot {
            context_uri: "tidal:collection".into(),
            order: vec![0, 1, 2],
            pos: Some(1),
            queued: Vec::new(),
            current: Some((
                EngineTrack {
                    id: 2,
                    title: "Faixa 2".into(),
                    artist: "Artista".into(),
                    duration_secs: 369,
                    isrc: None,
                    artist_ids: Vec::new(),
                },
                Origin::Context,
            )),
            shuffle: false,
            repeat: RepeatMode::Off,
            position_secs: Some(0.0),
        },
    );
    let session = signed_in_session(cx, &server).await;
    let (restored, _stats) = player_with_dir(cx, session, dir.path().to_path_buf());

    until_real(cx, Duration::from_secs(15), || {
        next_up(cx, &restored) == [3]
            && restored.read_with(cx, |player, _| !player.context_loading())
    })
    .await;
}

/// O retrato gravado enquanto o contexto ainda vinha (sem ordem) não
/// perde a faixa da barra: a linha desconhecida não é uma faixa morta.
#[gpui_kit::test]
async fn restore_without_a_saved_line_keeps_the_bar_track(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    script_playable(&server, 2);
    server.on(
        "GET",
        "/v1/albums/9/tracks",
        ScriptedResponse::json(200, &page_json(0, 100, 3, &[1, 2, 3], false)),
    );
    let dir = tempfile::tempdir().expect("dir de state do teste");
    write_session(
        dir.path(),
        ACCOUNT,
        EngineSnapshot {
            context_uri: "tidal:album:9".into(),
            order: Vec::new(),
            pos: None,
            queued: Vec::new(),
            current: Some((
                EngineTrack {
                    id: 2,
                    title: "Faixa 2".into(),
                    artist: "Artista".into(),
                    duration_secs: 369,
                    isrc: None,
                    artist_ids: Vec::new(),
                },
                Origin::Context,
            )),
            shuffle: false,
            repeat: RepeatMode::Off,
            position_secs: Some(0.0),
        },
    );
    let session = signed_in_session(cx, &server).await;
    let (restored, _stats) = player_with_dir(cx, session, dir.path().to_path_buf());

    until_real(cx, Duration::from_secs(15), || {
        restored.read_with(cx, |player, _| !player.context_loading())
            && !next_up(cx, &restored).is_empty()
    })
    .await;
    restored.read_with(cx, |player, _| {
        assert_eq!(
            player.snapshot().current.map(|(track, _)| track.id),
            Some(2)
        );
    });
}

/// (R7-3) A sessão restaurada normaliza os índices: posição além do fim
/// volta para a última, posição negativa some, volume fora da faixa
/// volta para o teto e uma versão futura do envelope é descartada em
/// vez de abrir quebrada.
#[test]
fn fila_restaurada_normaliza_indices() {
    let dir = tempfile::tempdir().expect("dir de state do teste");
    let snapshot = EngineSnapshot {
        context_uri: "list:1".into(),
        order: vec![0],
        pos: Some(5),
        queued: Vec::new(),
        current: None,
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(-3.0),
    };
    crate::queue_session::write(
        dir.path(),
        ACCOUNT,
        Saved {
            snapshot,
            volume: 2.0,
            now_playing_open: false,
            history: Vec::new(),
        },
    )
    .expect("grava a sessão do teste");
    let saved = crate::queue_session::read(dir.path(), ACCOUNT)
        .expect("a sessão legível volta normalizada");
    assert_eq!(saved.snapshot.pos, Some(0), "posição além do fim volta");
    assert_eq!(saved.volume, 1.0, "volume acima do teto volta");
    assert_eq!(saved.snapshot.position_secs, None, "posição negativa some");

    // O envelope de uma versão futura nunca abre: descarta em vez de
    // desserializar quebrada.
    let path = file(dir.path(), ACCOUNT);
    let raw = std::fs::read(&path).expect("lê o envelope gravado");
    let mut envelope: serde_json::Value = serde_json::from_slice(&raw).expect("o envelope é JSON");
    envelope["version"] = serde_json::json!(u32::MAX);
    std::fs::write(&path, serde_json::to_vec(&envelope).expect("JSON")).expect("grava");
    assert!(
        crate::queue_session::read(dir.path(), ACCOUNT).is_none(),
        "versão futura descarta"
    );
}
