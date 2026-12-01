//! Testes do now playing: as abas por faixa (com/sem letras, sem
//! API), a resposta de letra de uma faixa anterior descartada, os cards de
//! rádio e os créditos com links de artista. A rede é só o servidor HTTP
//! local do `tidal`, no runtime real do app.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use audio_out::{Output, OutputError, OutputFactory};
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use tidalgpui_engine::{Fetch, FetchError};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, ArtistRef, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::{DataState, NowPlaying};
use crate::player::Player;
use crate::router::{RadioSeed, Route, Router};
use crate::session::tests::{USER_JSON, endpoints, local_server};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};

/// A faixa com palavras dos testes.
const WORDS: u64 = 7;
/// A faixa instrumental dos testes.
const INSTRUMENTAL: u64 = 8;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

fn grant_json() -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
        now_secs() + 3600
    )
}

async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json())
        .expect("grant no cofre de teste");
    let session = cx.update(|cx| {
        cx.new(|cx| {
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
        })
    });
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    session
}

/// Uma sessão que nunca entrou: o now playing fica no estado sem API.
fn signed_out_session(cx: &mut TestAppContext) -> Entity<Session> {
    cx.update(|cx| {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store: Arc::new(MemoryStore::default()),
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: tidalgpui_tidal::config::Endpoints::default(),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        })
    })
}

struct FakeFactory;

impl OutputFactory for FakeFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        let (output, _stats) = audio_out::fake::FakeOutput::shared();
        Ok(output)
    }

    fn name(&self) -> &'static str {
        "teste"
    }
}

struct NoFetch;

impl Fetch for NoFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Err(FetchError::Permanent("sem stream nos testes".into()))
    }
}

fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
    cx.update(|cx| {
        cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(NoFetch),
                session.clone(),
                model::AudioQuality::Lossless,
                cx,
            )
        })
    })
}

fn test_router(cx: &mut TestAppContext) -> Entity<Router> {
    cx.update(|cx| cx.new(|cx| Router::new(Route::Home, cx)))
}

/// Abre a janela real com o now playing como raiz (o teste o renderiza como
/// a shell o monta quando o player o abre).
fn open_now_playing(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
) -> (AnyWindowHandle, Entity<NowPlaying>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });
    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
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
            |_, cx| cx.new(|cx| NowPlaying::new(session, router, player, settings, None, cx)),
        )
        .expect("janela de teste")
    })
}

async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    for _ in 0..400 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id.clone()).is_some()
            })
            .unwrap();
        if found {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o elemento {id} não apareceu na janela");
}

fn lyrics_json(text: &str) -> String {
    format!(
        r#"{{"data":[{{"id":"l1","type":"lyrics"}}],"included":[{{"id":"l1","type":"lyrics","attributes":{{"lrcText":"{text}"}}}}]}}"#
    )
}

fn instrumental_json() -> String {
    r#"{"data":[{"id":"l1","type":"lyrics"}],"included":[{"id":"l1","type":"lyrics","attributes":{"text":""}}]}"#.to_string()
}

fn track(id: u64, title: &str, album: Option<model::AlbumRef>) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: title.into(),
        version: None,
        duration_secs: 200,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: vec![ArtistRef {
            id: ArtistId(8847),
            name: "Daft Punk".into(),
            picture: None,
        }],
        album,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

fn album_ref() -> model::AlbumRef {
    model::AlbumRef {
        id: AlbumId(9),
        title: "Album Nine".into(),
        cover: None,
    }
}

async fn wait_lyrics(cx: &mut TestAppContext, now: &Entity<NowPlaying>, track: u64) {
    let mut last = String::new();
    for _ in 0..400 {
        let ready = now.read_with(cx, |now, _| {
            let matches = matches!(
                &now.lyrics,
                DataState::Ready(Some(_)) if now.track_id == Some(TrackId(track))
            );
            if !matches {
                last = format!("{:?} id={:?}", now.lyrics, now.track_id);
            }
            matches
        });
        if ready {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("a letra da faixa {track} não chegou: {last}");
}

#[gpui_kit::test]
async fn now_playing_tabs_render_per_track(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/openapi/tracks/{WORDS}/relationships/lyrics"),
        ScriptedResponse::json(200, &lyrics_json("[00:01.00]Hello\\n[00:03.00]World")),
    );
    server.on(
        "GET",
        &format!("/openapi/tracks/{INSTRUMENTAL}/relationships/lyrics"),
        ScriptedResponse::json(200, &instrumental_json()),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (window, now) = open_now_playing(cx, session, router, player);

    // Com letras: as três abas; a Lyrics mostra as linhas estáticas.
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Words", None), cx)
    });
    wait_lyrics(cx, &now, WORDS).await;
    until_visible(cx, window, "np-tab-similar").await;
    until_visible(cx, window, "np-tab-credits").await;
    until_visible(cx, window, "np-tab-lyrics").await;
    cx.update_window(window, |_, window, cx| window.click("np-tab-lyrics", cx))
        .unwrap();
    until_visible(cx, window, "np-lyrics-line-0").await;

    // Instrumental: a aba Lyrics some (a linha "Instrumental" não aparece
    // porque a aba é escondida, como no TIDAL).
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(INSTRUMENTAL, "No Words", None), cx)
    });
    wait_lyrics(cx, &now, INSTRUMENTAL).await;
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("np-tab-lyrics").is_none(),
            "instrumental não tem aba Lyrics"
        );
        assert!(window.try_find("np-tab-similar").is_some());
        assert!(window.try_find("np-tab-credits").is_some());
    })
    .unwrap();

    // Sem API: a faixa entra em carregamento e a Lyrics existe para dizer
    // isso.
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (window, now) = open_now_playing(cx, session, router, player);
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Words", None), cx)
    });
    until_visible(cx, window, "np-tab-lyrics").await;
    cx.update_window(window, |_, window, cx| window.click("np-tab-lyrics", cx))
        .unwrap();
    now.read_with(cx, |now, _| {
        assert_eq!(
            now.tab,
            super::NowPlayingTab::Lyrics,
            "o clique na aba não abriu Lyrics"
        );
    });
    until_visible(cx, window, "np-lyrics-loading").await;
    now.read_with(cx, |now, _| {
        assert_eq!(now.lyrics, DataState::Loading);
    });
}

#[gpui_kit::test]
async fn stale_lyrics_answer_dropped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/openapi/tracks/{WORDS}/relationships/lyrics"),
        ScriptedResponse::json(200, &lyrics_json("[00:01.00]Old words"))
            .with_delay(Duration::from_millis(120)),
    );
    server.on(
        "GET",
        &format!("/openapi/tracks/{INSTRUMENTAL}/relationships/lyrics"),
        ScriptedResponse::json(200, &lyrics_json("[00:01.00]New words")),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (_window, now) = open_now_playing(cx, session, router, player);

    // A faixa 7 pede a letra; antes de a resposta chegar, a faixa 8 assume.
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Old", None), cx)
    });
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(INSTRUMENTAL, "New", None), cx)
    });
    wait_lyrics(cx, &now, INSTRUMENTAL).await;
    now.read_with(cx, |now, _| {
        let DataState::Ready(Some(lyrics)) = &now.lyrics else {
            panic!("letra da faixa nova");
        };
        assert_eq!(lyrics.lines[0].text, "New words");
    });

    // A resposta atrasada da faixa velha chega e é descartada.
    cx.executor().timer(Duration::from_millis(250)).await;
    now.read_with(cx, |now, _| {
        let DataState::Ready(Some(lyrics)) = &now.lyrics else {
            panic!("letra da faixa nova");
        };
        assert_eq!(lyrics.lines[0].text, "New words");
        assert_eq!(now.track_id, Some(TrackId(INSTRUMENTAL)));
    });
}

#[gpui_kit::test]
async fn similar_cards_navigate_to_radio(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{WORDS}/radio"),
        ScriptedResponse::json(
            200,
            r#"{"limit":10,"offset":0,"totalNumberOfItems":2,"items":[
                {"id":21,"title":"Suggested A","duration":180,"artists":[{"id":8847,"name":"Daft Punk"}]},
                {"id":22,"title":"Suggested B","duration":190,"artists":[{"id":8847,"name":"Daft Punk"}]}
            ]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (window, now) = open_now_playing(cx, session, router.clone(), player.clone());

    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Words", None), cx)
    });
    cx.condition(
        &now,
        |now, _| matches!(&now.suggested, DataState::Ready(tracks) if !tracks.is_empty()),
    )
    .await;
    until_visible(cx, window, "np-radio-track").await;
    until_visible(cx, window, "np-radio-artist").await;
    until_visible(cx, window, "np-suggested-0").await;

    cx.update_window(window, |_, window, cx| window.click("np-radio-track", cx))
        .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Radio(RadioSeed::Track(TrackId(WORDS)))
        );
    });
    // O card do artista navega com a semente de artista.
    cx.update_window(window, |_, window, cx| window.click("np-radio-artist", cx))
        .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Radio(RadioSeed::Artist(ArtistId(8847)))
        );
    });

    // A linha de sugestão não é a rádio; o Add to queue fica para a fila
    // (o player a recebe — sem tocar nada aqui).
    let before = player.read_with(cx, |player, _| player.queue_view().queued.len());
    cx.update_window(window, |_, window, cx| {
        window.click("np-suggested-add-0", cx)
    })
    .unwrap();
    let mut after = before;
    for _ in 0..200 {
        after = player.read_with(cx, |player, _| player.queue_view().queued.len());
        if after == before + 1 {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert_eq!(after, before + 1, "Add to queue enfileirou a sugestão");
}

#[gpui_kit::test]
async fn credits_link_artists(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/tracks/7/credits",
        ScriptedResponse::json(
            200,
            r#"[{"type":"Main Artist","contributors":[{"id":8847,"name":"Daft Punk"}]},
                {"type":"Producer","contributors":[{"name":"Thomas Bangalter"}]}]"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/9",
        ScriptedResponse::json(
            200,
            r#"{"id":9,"title":"Album Nine","artists":[],"numberOfTracks":2,"duration":600,
                "releaseDate":"2013-05-17","copyright":"(P) 2013 Daft Life Limited"}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (window, now) = open_now_playing(cx, session, router.clone(), player);

    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Words", Some(album_ref())), cx)
    });
    cx.condition(&now, |now, _| {
        matches!(&now.credits, DataState::Ready(credits) if !credits.is_empty())
            && now.album.is_some()
    })
    .await;
    until_visible(cx, window, "np-tab-credits").await;
    cx.update_window(window, |_, window, cx| window.click("np-tab-credits", cx))
        .unwrap();
    until_visible(cx, window, "np-credit-artist-8847-main-artist").await;
    until_visible(cx, window, "np-credit-released").await;
    until_visible(cx, window, "np-credit-label").await;

    cx.update_window(window, |_, window, cx| {
        window.click("np-credit-artist-8847-main-artist", cx)
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Artist(ArtistId(8847)));
    });
    now.read_with(cx, |now, _| {
        let DataState::Ready(credits) = &now.credits else {
            panic!("créditos");
        };
        assert_eq!(credits[0].artist_id, Some(ArtistId(8847)));
        assert_eq!(now.release_year().as_deref(), Some("2013"));
    });
}

/// O porte das medidas: 720 sozinha e 682 ao lado da aba num
/// view de 2000x1107 (título 28, player bar 88), a coluna em 1016–1756 e o
/// caso estreito da capa que some abaixo de 160.
#[test]
fn cover_placement_matches_tidals_measured_rects() {
    let alone = super::place(2000.0, 1107.0, 28.0, 1019.0, false);
    let cover = alone.cover.expect("capa sozinha");
    assert!((cover.width - 720.0).abs() < 2.0, "{cover:?}");
    assert!((cover.x + cover.width / 2.0 - 1000.0).abs() < 1.0);
    assert!(alone.content.is_none());

    let beside = super::place(2000.0, 1107.0, 28.0, 1019.0, true);
    let cover = beside.cover.expect("capa ao lado");
    assert!((cover.width - 682.0).abs() < 3.0, "{cover:?}");
    assert!((cover.x - 243.0).abs() < 3.0, "{cover:?}");
    let content = beside.content.expect("coluna");
    assert!((content.x - 1016.0).abs() < 1.0, "{content:?}");
    assert!(
        (content.x + content.width - 1757.0).abs() < 2.0,
        "{content:?}"
    );

    // 1787 de view (o TIDAL com a fila aberta): a capa é 572 em x 259.
    let narrowed = super::place(1787.0, 1183.0, 30.0, 1095.0, true);
    let cover = narrowed.cover.expect("capa");
    assert!((cover.width - 572.0).abs() < 3.0, "{cover:?}");
    assert!((cover.x - 259.0).abs() < 7.0, "{cover:?}");

    // Estreito demais: a capa some e a aba começa 58 px dentro.
    let narrow = super::place(650.0, 1183.0, 30.0, 1095.0, true);
    assert!(narrow.cover.is_none());
    assert_eq!(narrow.content.expect("coluna").x, 58.0);
}

/// O uuid da capa animada, com os traços que viram barras na URL.
const VIDEO_UUID: &str = "6878308-7758431-95eb42915fdd9c";

/// Um quadro 2x2 de cor sólida para o decodificador falso.
fn solid_frame(red: u8, green: u8, blue: u8) -> tidalgpui_engine::h264::Frame {
    tidalgpui_engine::h264::Frame {
        width: 2,
        height: 2,
        rgb: vec![
            red, green, blue, red, green, blue, red, green, blue, red, green, blue,
        ],
    }
}

/// O álbum com `videoCover`: a fixa vem da faixa, o uuid do loop, do álbum.
fn album_with_video() -> model::Album {
    model::Album {
        id: AlbumId(9),
        title: "Album Nine".into(),
        artists: Vec::new(),
        cover: None,
        release_date: None,
        number_of_tracks: 1,
        duration_secs: 200,
        explicit: false,
        quality: None,
        copyright: None,
        copyrights: Vec::new(),
        quality_tags: Vec::new(),
        video_cover: Some(VIDEO_UUID.into()),
    }
}

#[gpui_kit::test]
async fn capa_animada_pinta_quadros(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    // Sem API: o loop não depende do catálogo (o álbum entra direto).
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (window, now) = open_now_playing(cx, session, router, player);

    // A fixa precisa da capa da faixa para o `np-cover` pintar por baixo.
    let capa = model::AlbumRef {
        id: AlbumId(9),
        title: "Album Nine".into(),
        cover: Some(model::Image("9abc-def0".into())),
    };
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS, "Words", Some(capa)), cx)
    });
    // Gate ligada + decodificador por perto, ainda sem álbum: o observador
    // de ajustes não tem o que baixar (sem rede no teste).
    now.update(cx, |now, cx| {
        now.settings.update(cx, |settings, _| {
            settings
                .set_animated_covers(true, None)
                .expect("liga as capas animadas")
        });
        now.cover_decoder = Some(true);
    });
    // O uuid entra depois, direto (a produção o recebe do álbum da API).
    now.update(cx, |now, _| {
        now.album = Some(album_with_video());
    });

    // O mp4 falso: três NALs de fatia; o falso devolve um quadro por NAL
    // pelo caminho real (agrupa por access unit e converte para imagem).
    let mp4_falso = [
        [0u8, 0, 0, 1, 0x65, 0xaa].as_slice(),
        [0, 0, 0, 1, 0x65, 0xbb].as_slice(),
        [0, 0, 1, 0x61, 0xcc].as_slice(),
    ]
    .concat();
    let mut devolvidos = vec![
        solid_frame(255, 0, 0),
        solid_frame(0, 255, 0),
        solid_frame(0, 0, 255),
    ]
    .into_iter();
    let decodificados = super::video_cover::decode_loop_frames(
        |_: &[u8]| {
            Ok::<Option<tidalgpui_engine::h264::Frame>, tidalgpui_engine::h264::H264Error>(
                devolvidos.next(),
            )
        },
        &mp4_falso,
    );
    assert_eq!(decodificados.len(), 3, "o falso devolve 3 quadros");
    let imagens = super::video_cover::loop_images(decodificados);
    assert_eq!(imagens.len(), 3, "os 3 quadros viram imagem");

    let url = super::video_cover::loop_url(
        Some(VIDEO_UUID),
        true,
        true,
        super::video_cover::COVER_LOOP_PX,
    )
    .expect("url do loop");
    let sobra = imagens.clone();
    now.update(cx, |now, cx| now.apply_cover_loop(url.clone(), imagens, cx));

    // O loop pinta sobre a fixa.
    until_visible(cx, window, "now-playing-cover-loop").await;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("np-cover").is_some(),
            "a fixa pinta por baixo do loop"
        );
    })
    .unwrap();

    // O timer só anda com a vitrine aberta e tocando.
    let player = now.read_with(cx, |now, _| now.player.clone());
    player.update(cx, |player, cx| player.set_now_playing_open(true, cx));
    now.update(cx, |now, cx| {
        now.playing = true;
        now.refresh_cover_loop_timer(cx);
    });

    // O quadro avança no timer.
    let antes = now.read_with(cx, |now, _| {
        now.cover_loop.as_ref().map(|loop_| loop_.index)
    });
    let mut avancou = false;
    for _ in 0..400 {
        let mudou = now.read_with(cx, |now, _| {
            now.cover_loop.as_ref().map(|loop_| loop_.index) != antes && now.cover_loop.is_some()
        });
        if mudou {
            avancou = true;
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert!(avancou, "o quadro do loop não avançou");

    // Reaplicar aposenta o timer antigo pelo token: ele sai sem tocar na
    // tira (aqui simulado). Sem timer vivo, desligar o gate não limpa nada
    // — com dois timers acumulados, o velho limparia a tira alheia.
    now.update(cx, |now, _| {
        now.cover_loop_timer = now.cover_loop_timer.wrapping_add(100);
    });
    cx.executor().timer(Duration::from_millis(300)).await;
    now.update(cx, |now, cx| {
        now.cover_decoder = Some(false);
        cx.notify();
    });
    cx.executor().timer(Duration::from_millis(150)).await;
    now.read_with(cx, |now, _| {
        assert!(
            now.cover_loop.is_some(),
            "o timer aposentado sai sem limpar a tira"
        );
    });
    now.update(cx, |now, _| {
        now.cover_decoder = Some(true);
    });

    // Sem decodificador: a resposta é descartada e só a fixa pinta.
    now.update(cx, |now, cx| {
        now.cover_decoder = Some(false);
        now.cover_loop = None;
        now.cover_loop_loading = None;
        now.apply_cover_loop(url.clone(), sobra, cx);
        cx.notify();
    });
    now.read_with(cx, |now, _| {
        assert!(now.cover_loop.is_none(), "sem decoder o loop é descartado");
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("now-playing-cover-loop").is_none(),
            "sem decoder não há overlay"
        );
        assert!(
            window.try_find("np-cover").is_some(),
            "sem decoder só a fixa"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn loop_nao_notifica_fechado(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (_window, now) = open_now_playing(cx, session, router, player.clone());
    player.read_with(cx, |player, _| {
        assert!(!player.now_playing_open(), "o teste começa fechado");
    });
    now.update(cx, |now, cx| {
        now.settings.update(cx, |settings, _| {
            settings
                .set_animated_covers(true, None)
                .expect("liga as capas animadas")
        });
        now.cover_decoder = Some(true);
        now.album = Some(album_with_video());
    });
    let url = super::video_cover::loop_url(
        Some(VIDEO_UUID),
        true,
        true,
        super::video_cover::COVER_LOOP_PX,
    )
    .expect("url do loop");
    let imagens =
        super::video_cover::loop_images(vec![solid_frame(255, 0, 0), solid_frame(0, 255, 0)]);
    assert_eq!(imagens.len(), 2);
    now.update(cx, |now, cx| now.apply_cover_loop(url, imagens, cx));
    // Conta as notificações do NowPlaying daqui em diante.
    let avisos = Rc::new(Cell::new(0u32));
    let conta = avisos.clone();
    let _assinatura = cx.update(|cx| {
        cx.observe(&now, move |_, _| {
            conta.set(conta.get() + 1);
        })
    });
    // Fechado: 1 s de relógio sem notificar nem andar o quadro.
    cx.executor().timer(Duration::from_secs(1)).await;
    now.read_with(cx, |now, _| {
        assert_eq!(
            now.cover_loop.as_ref().map(|tira| tira.index),
            Some(0),
            "o quadro andou com o now playing fechado"
        );
    });
    assert_eq!(
        avisos.get(),
        0,
        "o timer notificou com o now playing fechado"
    );
    // Abrir + tocando retoma: o índice volta a andar.
    player.update(cx, |player, cx| player.set_now_playing_open(true, cx));
    now.update(cx, |now, cx| {
        now.playing = true;
        now.refresh_cover_loop_timer(cx);
    });
    let mut andou = false;
    for _ in 0..200 {
        let mudou = now.read_with(cx, |now, _| {
            now.cover_loop.as_ref().is_some_and(|tira| tira.index != 0)
        });
        if mudou {
            andou = true;
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert!(andou, "abrir não retomou o loop");
}

#[gpui_kit::test]
async fn loop_mantido_no_mesmo_album(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (_window, now) = open_now_playing(cx, session, router, player);
    now.update(cx, |now, cx| {
        now.settings.update(cx, |settings, _| {
            settings
                .set_animated_covers(true, None)
                .expect("liga as capas animadas")
        });
        now.cover_decoder = Some(true);
        now.album = Some(album_with_video());
    });
    let url = super::video_cover::loop_url(
        Some(VIDEO_UUID),
        true,
        true,
        super::video_cover::COVER_LOOP_PX,
    )
    .expect("url do loop");
    let imagens =
        super::video_cover::loop_images(vec![solid_frame(255, 0, 0), solid_frame(0, 255, 0)]);
    now.update(cx, |now, cx| now.apply_cover_loop(url.clone(), imagens, cx));
    let primeira = now.read_with(cx, |now, _| {
        now.cover_loop.as_ref().map(|tira| tira.frames()[0].clone())
    });
    // Outra faixa do mesmo álbum: a tira fica (mesma URL, sem `release`)
    // e nada baixa de novo.
    now.update(cx, |now, cx| {
        now.show_track_for_test(track(WORDS + 100, "Next", Some(album_ref())), cx);
        now.album = Some(album_with_video());
        now.resolver_loop_do_album(cx);
    });
    now.read_with(cx, |now, _| {
        let tira = now.cover_loop.as_ref().expect("a tira ficou");
        assert_eq!(tira.url(), url.as_str());
        assert!(
            primeira.is_some_and(|quadro| std::sync::Arc::ptr_eq(&quadro, &tira.frames()[0])),
            "a tira trocou no mesmo álbum"
        );
        assert!(now.cover_loop_loading.is_none(), "baixou de novo");
        assert!(now.cover_loop_task.is_none(), "baixa nova em voo");
    });
}

#[gpui_kit::test]
async fn loop_cancelado_na_troca(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (_window, now) = open_now_playing(cx, session, router, player);
    now.update(cx, |now, cx| {
        now.settings.update(cx, |settings, _| {
            settings
                .set_animated_covers(true, None)
                .expect("liga as capas animadas")
        });
        now.cover_decoder = Some(true);
        now.album = Some(album_with_video());
    });
    let url_a = super::video_cover::loop_url(
        Some(VIDEO_UUID),
        true,
        true,
        super::video_cover::COVER_LOOP_PX,
    )
    .expect("url do álbum A");
    // A baixa do álbum A em voo: trocar para um álbum sem vídeo aposenta
    // a baixa (sem rede no teste: o gate novo é `None`).
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    now.update(cx, |now, cx| {
        now.cover_loop_loading = Some(url_a.clone());
        now.cover_loop_cancel = Some(cancel.clone());
        now.album = Some(model::Album {
            video_cover: None,
            ..album_with_video()
        });
        now.resolver_loop_do_album(cx);
    });
    assert!(
        cancel.load(std::sync::atomic::Ordering::Relaxed),
        "a troca não aposentou a baixa em voo"
    );
    now.read_with(cx, |now, _| {
        assert!(now.cover_loop_loading.is_none());
        assert!(now.cover_loop_task.is_none());
    });
    // A resposta tardia do álbum A não aplica nem marca falha no gate novo.
    now.update(cx, |now, cx| {
        now.apply_cover_loop(
            url_a,
            vec![super::video_cover::loop_images(vec![solid_frame(1, 2, 3)]).remove(0)],
            cx,
        );
    });
    now.read_with(cx, |now, _| {
        assert!(now.cover_loop.is_none(), "a tira tardia aplicou");
        assert!(now.cover_loop_failed.is_none());
    });
}

/// O GPUI lê `RenderImage` como BGRA: o vermelho tem de sair no slot
/// azul, nos três pontos que montam textura (fundo, barra e loop).
#[test]
fn backdrop_render_image_em_bgra() {
    // PNG 4x4 vermelho puro: o desfoque de cor sólida segue vermelho.
    let capa = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(capa)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    let borrada = super::backdrop::prepare_blur(&png.into_inner()).expect("borrão");
    let dados = borrada.image().as_bytes(0).expect("bytes do borrão");
    assert!(
        dados.len() >= 4 && dados[2] > dados[0],
        "o vermelho saiu no slot errado: {:?}",
        &dados[..4]
    );
    // O mesmo vale para os quadros do loop.
    let imagens = super::video_cover::loop_images(vec![solid_frame(255, 0, 0)]);
    assert_eq!(imagens.len(), 1);
    let dados = imagens[0].as_bytes(0).expect("bytes do quadro");
    assert!(
        dados.len() >= 4 && dados[2] > dados[0],
        "o quadro saiu no slot errado"
    );
    // A tinta continua avermelhada: a média sai do RGBA original.
    let fundo = super::backdrop::prepare(&png_vermelho()).expect("fundo");
    let vermelho = (fundo.tint >> 16) & 0xff;
    let azul = fundo.tint & 0xff;
    assert!(vermelho > azul, "tinta trocada: {:#06x}", fundo.tint);
}

/// Um PNG 64x64 vermelho puro para a tinta do fundo.
fn png_vermelho() -> Vec<u8> {
    let capa = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(capa)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    png.into_inner()
}

#[gpui_kit::test]
async fn capa_animada_falha_nao_repete(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let session = signed_out_session(cx);
    let player = test_player(cx, &session);
    let router = test_router(cx);
    let (_window, now) = open_now_playing(cx, session, router, player);
    // O gate pede o loop: animadas ligadas, decodificador e o uuid.
    now.update(cx, |now, cx| {
        now.settings.update(cx, |settings, _| {
            settings
                .set_animated_covers(true, None)
                .expect("liga as capas animadas")
        });
        now.cover_decoder = Some(true);
        now.album = Some(album_with_video());
    });
    let url = super::video_cover::loop_url(
        Some(VIDEO_UUID),
        true,
        true,
        super::video_cover::COVER_LOOP_PX,
    )
    .expect("url do loop");
    // A baixa voltou vazia (bytes inválidos): marca a URL como falha.
    now.update(cx, |now, cx| {
        now.cover_loop_loading = Some(url.clone());
        now.apply_cover_loop(url.clone(), Vec::new(), cx);
    });
    now.read_with(cx, |now, _| {
        assert_eq!(now.cover_loop_failed.as_deref(), Some(url.as_str()));
        assert!(now.cover_loop_loading.is_none());
    });
    // Um notify do Settings (o observador do `new`) não baixa de novo: sem
    // URL em baixa, nenhuma baixa recomeçou.
    now.update(cx, |now, cx| {
        now.settings.update(cx, |_, _| {});
    });
    cx.executor().timer(Duration::from_millis(100)).await;
    now.read_with(cx, |now, _| {
        assert!(now.cover_loop_loading.is_none(), "baixou de novo");
        assert!(now.cover_loop.is_none());
    });
}
