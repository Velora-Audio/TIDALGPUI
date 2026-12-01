//! Testes da chrome viva: a sidebar com as playlists do usuário
//! (cache-first e clique que abre a rota) e a busca do topo com o dropdown
//! de sugestões (debounce de ~200 ms + teclado numa janela real). A rede é
//! só contra o servidor HTTP local do `tidal`, no runtime real do app.

#[cfg(target_os = "linux")]
use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicBool, sync::atomic::Ordering};

use std::sync::Arc;
use std::time::Duration;

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Keystroke, TestAppContext, WindowBounds,
    WindowOptions, point, px, size,
};
use tidalgpui_engine::{Fetch, FetchError};
use tidalgpui_model as model;
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use audio_out::{Output, OutputError, OutputFactory};

use crate::account_cache::AccountCache;
use crate::pages::store::{Loadable, Pages};
use crate::player::Player;
use crate::router::{ArtistSection, Route, Router};
use crate::session::tests::{USER_JSON, endpoints, local_server, until};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};
use crate::shell::{Shell, Sidebar};
#[cfg(target_os = "linux")]
use crate::tray::{Close, Handle};
#[cfg(target_os = "linux")]
use gpui_kit::{Decorations, VisualTestContext};

use super::window::{compact_window_options, main_window_options};

/// O uuid da playlist dos testes.
const PLAYLIST_UUID: &str = "aaaaaaaa-1111-4222-8333-444444444444";

/// A página de `users/{id}/playlists` com uma playlist de título dado.
fn playlists_json(title: &str) -> String {
    format!(
        r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"uuid":"{PLAYLIST_UUID}","title":"{title}","numberOfTracks":3,"duration":900,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}]}}"#
    )
}

/// As sugestões do dropdown (2 hits: artista e playlist).
const SUGGESTIONS_JSON: &str = r#"{"directHits":[
  {"type":"ARTISTS","value":{"id":18,"name":"Eminem","picture":null,"popularity":98}},
  {"type":"PLAYLISTS","value":{"uuid":"0e8f0d0f-1c66-4c4b-9e7e-2c4e2f8e1a22","title":"Eminem Essentials","numberOfTracks":50,"duration":12000,"creator":{"id":0},"image":null}}
]}"#;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

/// O grant no cofre, válido por uma hora: o restore não refresca.
fn grant_json() -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
        now_secs() + 3600
    )
}

/// GETs de um caminho exato (a query fica de fora do casamento).
fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET" && request.path.split('?').next() == Some(path))
        .map(|request| request.path)
        .collect()
}

/// Diretórios de teste isolados por teste.
pub(super) fn test_dirs() -> (tempfile::TempDir, AppDirs) {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let dirs = AppDirs::under(dir.path());
    (dir, dirs)
}

/// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
pub(super) async fn signed_in_session(
    cx: &mut TestAppContext,
    server: &TestServer,
) -> Entity<Session> {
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

/// A fábrica de saída falsa do teste (o player não toca nada aqui).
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

/// Um fetch que não serve nada (nada é tocado nestes testes).
struct NoFetch;

impl Fetch for NoFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Err(FetchError::Permanent("sem stream nos testes".into()))
    }
}

/// O player sobre a sessão, com saída e fetch falsos.
pub(super) fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
    cx.update(|cx| {
        cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(NoFetch),
                session.clone(),
                AudioQuality::Lossless,
                cx,
            )
        })
    })
}

/// Um fetch que fica preso até o portão fechar (o `Sender` cair): a faixa
/// pedida segue em `Loading`, sem o motor a tocar até o fim num instante.
struct GatedFetch {
    gate: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Fetch for GatedFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        let gate = self.gate.lock().expect("portão do fetch");
        // Sem nada a enviar: só retorna quando o dono larga o portão.
        let _ = gate.recv();
        Err(FetchError::Permanent("portão fechado".into()))
    }
}

/// O player sobre a sessão cujo stream fica preso: a faixa tocada pelo
/// teste fica em `Loading` de forma estável (o motor não corre até o fim
/// sob carga). O `Sender` devolvido solta o stream quando cai — largue-o
/// no fim do teste.
pub(super) fn gated_player(
    cx: &mut TestAppContext,
    session: &Entity<Session>,
) -> (Entity<Player>, std::sync::mpsc::Sender<()>) {
    let (open, gate) = std::sync::mpsc::channel();
    let player = cx.update(|cx| {
        cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(GatedFetch {
                    gate: std::sync::Mutex::new(gate),
                }),
                session.clone(),
                AudioQuality::Lossless,
                cx,
            )
        })
    });
    (player, open)
}

/// Abre a janela real com o `Shell` (que observa sessão, roteador e
/// configurações) sobre a sessão e o player dados.
pub(super) fn open_shell(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    player: Entity<Player>,
) -> (AnyWindowHandle, Entity<Shell>) {
    let (_dir, dirs) = test_dirs();
    open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        (1200., 800.),
    )
}

/// O mesmo, com as configurações, os diretórios e o tamanho de janela dados.
pub(super) fn open_shell_with(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    player: Entity<Player>,
    settings: Settings,
    dirs: AppDirs,
    (width, height): (f32, f32),
) -> (AnyWindowHandle, Entity<Shell>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    let settings = cx.update(|cx| cx.new(|_| settings));
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(width), px(height)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
    })
}

/// Espera o elemento com o id dado aparecer na janela (renderiza de novo a
/// cada passo de 10 ms).
async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    for _ in 0..500 {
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

/// `sidebar_opens_route`: clicar numa playlist do usuário na sidebar abre a
/// rota da playlist no roteador (janela real, clique de verdade).
#[gpui_kit::test]
async fn sidebar_opens_route(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(200, &playlists_json("My Friday")),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    // A linha da playlist aparece quando a resposta viva chega.
    let row = format!("playlist-row-{PLAYLIST_UUID}");
    until_visible(cx, window, &row).await;

    // Clica nela: o roteador abriu a rota da playlist.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(row.clone(), cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Playlist(model::PlaylistId(PLAYLIST_UUID.into())),
            "o clique na playlist abriu a rota dela"
        );
    });

    // A seta voltar da top bar ficou habilitada e volta para a Home.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("nav-back", cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Home, "voltar voltou para a Home");
    });
    assert!(
        gets_to(&server, "/v1/users/12345678/playlists").len() == 1,
        "uma única requisição de playlists"
    );
}

/// `offline_indicator_shows_when_offline`: a top bar mostra "Offline" com a
/// sessão guardada e esconde online.
#[gpui_kit::test]
async fn offline_indicator_shows_when_offline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, _shell) = open_shell(cx, session.clone(), player);

    let online = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("offline-indicator").is_some()
        })
        .unwrap();
    assert!(!online, "online não tem indicador");

    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    for _ in 0..300 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("offline-indicator").is_some()
            })
            .unwrap();
        if found {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o indicador offline não apareceu na top bar");
}

/// `compact_replaces_window_single_taskbar_entry`: o compacto é uma janela
/// PRÓPRIA que troca de lugar com a principal — sempre exatamente uma aberta
/// (uma entrada na taskbar); sair abre a principal no tamanho guardado.
#[gpui_kit::test]
async fn compact_replaces_window_single_taskbar_entry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (main, shell) = open_shell(cx, session, player);

    cx.update_window(main, |_, window, cx| {
        window.render_frame(cx);
        shell.update(cx, |shell, cx| shell.set_compact(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 1, "uma janela só: uma entrada na taskbar");
    let compact = windows[0];
    assert_ne!(compact, main, "a compacta é outra janela");
    cx.update_window(compact, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.bounds().size, size(px(320.), px(320.)));
        assert!(window.try_find("compact-view").is_some(), "a vista troca");
        assert!(window.try_find("shell-root").is_none(), "a principal sai");
    })
    .unwrap();
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell.window_slot().get(),
            compact,
            "bandeja, MPRIS e instância única seguem a janela aberta"
        );
    });
    // O GPUI de teste não guarda o mínimo da janela criada: vale o das
    // opções com que a compacta abre.
    cx.update(|cx| {
        assert_eq!(
            compact_window_options(None, true, cx).window_min_size,
            Some(size(px(200.), px(200.)))
        );
        assert_eq!(
            main_window_options(None, true, cx).window_min_size,
            Some(size(px(800.), px(600.)))
        );
    });

    // Redimensionar a compacta grava o tamanho lógico novo.
    cx.simulate_window_resize(compact, size(px(260.), px(240.)));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(settings_of(&shell, cx).compact_size, Some([260.0, 240.0])));

    // O clique no Expand devolve a principal.
    cx.update_window(compact, |_, window, cx| window.click("compact-expand", cx))
        .unwrap();
    cx.run_until_parked();

    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 1, "sair também deixa uma janela só");
    let restored = windows[0];
    assert_ne!(restored, compact, "a compacta fechou");
    cx.update_window(restored, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.bounds().size,
            size(px(1200.), px(800.)),
            "a principal volta no tamanho guardado"
        );
        assert!(window.try_find("shell-root").is_some(), "a principal volta");
        assert!(window.try_find("compact-view").is_none());
    })
    .unwrap();
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.window_slot().get(), restored);
    });

    // De volta ao compacto no tamanho que ficou, e o atalho (a vista nasce
    // com o foco) sai dele.
    cx.update_window(restored, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.set_compact(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let compact = cx.update(|cx| cx.windows())[0];
    cx.update_window(compact, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.bounds().size, size(px(260.), px(240.)));
    })
    .unwrap();
    cx.dispatch_keystroke(compact, Keystroke::parse("ctrl-shift-m").unwrap());
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 1);
    assert_ne!(windows[0], compact, "o atalho saiu do compacto");
    cx.update(|cx| assert!(!settings_of(&shell, cx).compact));
}

/// O X da barra de título desenhada pelo app segue a mesma regra do fechar
/// do gerenciador de janelas — esconde com a bandeja à vista ou com o
/// "fechar continua" dos Ajustes, senão sai —, na principal e depois de ida
/// e volta ao compacto (cujo X é dele).
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn titlebar_close_follows_tray_rule(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (main, shell) = open_shell(cx, session, player);

    let shown = Arc::new(AtomicBool::new(true));
    let decisions = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&decisions);
    let tray = Handle::for_test(Arc::clone(&shown), move |decision, _, _| {
        record.borrow_mut().push(decision);
    });
    cx.update_window(main, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.set_tray_for_test(tray, window, cx));
    })
    .unwrap();

    // #when: o X da principal com a bandeja à vista, e sem ela (o
    // "fechar continua" nasce ligado)
    click_titlebar_close(cx, main);
    shown.store(false, Ordering::Relaxed);
    click_titlebar_close(cx, main);

    // #then: a regra da bandeja decidiu, e quem fecha é ela (não o kit)
    assert_eq!(*decisions.borrow(), vec![Close::Hide, Close::Hide]);
    assert_eq!(cx.update(|cx| cx.windows()), vec![main]);

    // #when: sem o "fechar continua" e sem bandeja, o X sai
    decisions.borrow_mut().clear();
    shell.update(cx, |shell, cx| {
        shell.settings().update(cx, |settings, cx| {
            let _ = settings.set_close_keeps_playing(false, None);
            cx.notify();
        });
    });
    click_titlebar_close(cx, main);

    // #then: sai de verdade
    assert_eq!(*decisions.borrow(), vec![Close::Quit]);
    assert_eq!(cx.update(|cx| cx.windows()), vec![main]);

    // #when: o X do mini-player e o fechar do gerenciador nele
    decisions.borrow_mut().clear();
    shown.store(true, Ordering::Relaxed);
    cx.update_window(main, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.set_compact(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let compact = cx.update(|cx| cx.windows())[0];
    cx.update_window(compact, |_, window, cx| {
        window.render_frame(cx);
        window.click("compact-close", cx);
    })
    .unwrap();
    let closed = VisualTestContext::from_window(compact, cx).simulate_close();

    // #then: o mesmo, e a janela fica
    assert!(!closed, "com a bandeja à vista o fechar é recusado");
    assert_eq!(*decisions.borrow(), vec![Close::Hide, Close::Hide]);

    // #when: de volta à principal, o X dela
    decisions.borrow_mut().clear();
    cx.update_window(compact, |_, window, cx| window.click("compact-expand", cx))
        .unwrap();
    cx.run_until_parked();
    let restored = cx.update(|cx| cx.windows())[0];
    click_titlebar_close(cx, restored);

    // #then
    assert_eq!(*decisions.borrow(), vec![Close::Hide]);
    assert_eq!(cx.update(|cx| cx.windows()), vec![restored]);
}

/// Clica no X da barra de título (só desenhado com a decoração no cliente, que
/// a janela de teste não assume sozinha).
#[cfg(target_os = "linux")]
fn click_titlebar_close(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Default::default(),
        },
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("close", cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn settings_of(shell: &Entity<Shell>, cx: &gpui_kit::App) -> Settings {
    shell.read(cx).settings().read(cx).clone()
}

/// O botão Queue da player bar abre o painel flutuante da fila e o X o
/// fecha — a shell desenha o painel e reserva a coluna dele.
#[gpui_kit::test]
async fn queue_button_opens_and_closes_panel(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let live_player = player.clone();
    let (window, _shell) = open_shell(cx, session, player);

    // Fechado de nascença: o botão Queue abre o painel.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("queue-panel").is_none(), "nasce fechado");
        window.click("queue", cx);
    })
    .unwrap();
    until_visible(cx, window, "queue-panel").await;

    // Uma faixa enfileirada aparece em Playing next (o retrato do motor
    // chega pela ponte) com o X da regra 11.
    live_player.update(cx, |player, cx| {
        player.queue_engine_track(
            tidalgpui_engine::Track {
                id: 42,
                title: "Fila".into(),
                artist: "Artista".into(),
                duration_secs: 180,
                isrc: None,
                artist_ids: Vec::new(),
            },
            true,
            cx,
        )
    });
    until_visible(cx, window, "queue-playing-next-0").await;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("queue-playing-next-remove-0").is_some(),
            "o X da linha"
        );
    })
    .unwrap();

    // O X fecha.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("queue-close", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("queue-panel").is_none(),
            "o X fechou o painel"
        );
    })
    .unwrap();
}

/// `sidebar_playlists_cache_first`: com o snapshot da conta em disco, a
/// sidebar pinta o cache ANTES de a resposta viva chegar (atrasada no
/// servidor) e a resposta viva troca por cima, atrás da geração.
#[gpui_kit::test]
async fn sidebar_playlists_cache_first(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A resposta viva vem atrasada: o cache pinta antes dela.
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(200, &playlists_json("Ao vivo"))
            .with_delay(Duration::from_millis(800)),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();

    // O snapshot da conta já existe (login anterior): uma playlist de cache.
    let cache = AccountCache::new(&dirs, "12345678");
    cache.save_library(&[model::Playlist {
        id: model::PlaylistId(PLAYLIST_UUID.into()),
        title: "Do cache".into(),
        description: None,
        creator_name: Some("Ada Lovelace".into()),
        image: None,
        square_image: None,
        number_of_tracks: 3,
        duration_secs: 900,
        last_updated: None,
        public: None,
        followers: None,
    }]);
    until(cx, Duration::from_secs(2), || {
        cache.load_library().is_some()
    })
    .await;

    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    let pages = cx.new(|cx| Pages::new(session.clone(), dirs.clone(), cx));
    let player = test_player(cx, &session);
    let playlists = cx.update(|cx| {
        crate::playlists::install(session, pages, router.clone(), Some(dirs.clone()), cx)
    });
    let sidebar = cx.new(|cx| Sidebar::new(playlists, router, settings, player, Some(dirs), cx));

    // O cache pinta quando a LEITURA DE FUNDO do disco chega (ms) — a
    // resposta viva (atrasada 800 ms no servidor) ainda não veio,
    // embora o pedido já tenha saído.
    until(cx, Duration::from_secs(2), || {
        sidebar.read_with(cx, |sidebar, cx| {
            matches!(sidebar.playlists(cx), Loadable::Ready { data, .. } if data[0].title == "Do cache")
        })
    })
    .await;
    assert_eq!(
        gets_to(&server, "/v1/users/12345678/playlists").len(),
        1,
        "o pedido vivo saiu uma única vez"
    );

    // A resposta viva chega e troca por cima (geração certa), uma vez só.
    until(cx, Duration::from_secs(5), || {
        sidebar.read_with(cx, |sidebar, cx| {
            matches!(sidebar.playlists(cx), Loadable::Ready { data, .. } if data[0].title == "Ao vivo")
        })
    })
    .await;
    assert_eq!(
        gets_to(&server, "/v1/users/12345678/playlists").len(),
        1,
        "a resposta viva foi pedida uma única vez"
    );
}

/// `suggestions_dropdown_debounces_and_navigates`: digitar no campo agenda
/// UM único `suggest` depois do debounce (~200 ms), o dropdown abre, Escape
/// fecha, Enter abre a rota de busca — e, com o campo focado, o Alt+← do
/// T7 continua voltando no histórico (carry-forward).
#[gpui_kit::test]
async fn suggestions_dropdown_debounces_and_navigates(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/suggestions/",
        ScriptedResponse::json(200, SUGGESTIONS_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    // Foca o campo e digita letra por letra (cada tecla agenda o debounce).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("search-input", cx);
        for letter in ["d", "a", "f"] {
            window.input(letter, cx);
        }
        assert_eq!(
            window.find("search-input").value(),
            Some("daf"),
            "o campo mostra o texto digitado"
        );
    })
    .unwrap();

    // O debounce disparou UMA única requisição de sugestões.
    cx.run_until_parked();
    until(cx, Duration::from_secs(5), || {
        gets_to(&server, "/v2/suggestions/").len() == 1
    })
    .await;
    assert_eq!(
        gets_to(&server, "/v2/suggestions/").len(),
        1,
        "três teclas → um único suggest (debounce)"
    );
    assert!(
        gets_to(&server, "/v2/suggestions/")[0].contains("query=daf"),
        "a consulta foi a última digitada: {}",
        gets_to(&server, "/v2/suggestions/")[0]
    );

    // O dropdown abriu com as sugestões.
    until_visible(cx, window, "suggestion-0").await;

    // Setas navegam no dropdown e Escape fecha.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("up", cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("suggestions-dropdown").is_none(),
            "Escape fechou o dropdown"
        );
    })
    .unwrap();

    // Enter abre a rota de busca com a consulta (campo ainda focado).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Search {
                query: "daf".into()
            },
            "Enter abriu a busca com a consulta"
        );
    });

    // Carry-forward do T7: com o campo de texto focado, o Alt+← global
    // ainda volta no histórico (o input não consome a tecla).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("alt-left", cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Home,
            "Alt+← com o campo focado voltou no histórico"
        );
    });
}

/// `every_route_renders_a_view`: o despacho da shell resolve TODA
/// variante de [`Route`] numa tela — nenhuma rota deixa a área de
/// conteúdo em branco. Cada rota é aberta no roteador e a sua página
/// renderiza na janela (o id da raiz de cada tela aparece).
#[gpui_kit::test]
async fn every_route_renders_a_view(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    // A conta.
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A Home: um feed v2 vazio (a página renderiza o estado vazio).
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(200, r#"{"page":{"cursor":null},"items":[]}"#),
    );
    // O álbum 1 com duas faixas.
    server.on(
        "GET",
        "/v1/albums/1",
        ScriptedResponse::json(
            200,
            r#"{"id":1,"title":"Album Um","artists":[{"id":8847,"name":"Daft Punk"}],"numberOfTracks":2,"duration":500}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/1/tracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":41,"title":"Faixa Um","duration":200},{"id":42,"title":"Faixa Dois","duration":220}]}"#,
        ),
    );
    // A playlist com dois itens.
    server.on(
        "GET",
        &format!("/v1/playlists/{PLAYLIST_UUID}"),
        ScriptedResponse::json(
            200,
            &r#"{"uuid":"PLAYLIST","title":"Minha Lista","numberOfTracks":2,"duration":440,"creator":{"id":12345678,"name":"Ada Lovelace"}}"#
                .replace("PLAYLIST", PLAYLIST_UUID),
        ),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{PLAYLIST_UUID}/items"),
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"type":"track","item":{"id":41,"title":"Faixa Um","duration":200}},{"type":"track","item":{"id":42,"title":"Faixa Dois","duration":220}}]}"#,
        ),
    );
    // O artista 5: o núcleo (herói + top tracks); as seções que falharem
    // somem (404 padrão do servidor) e a página segue. A grade cheia de
    // uma seção usa os mesmos stubs.
    server.on(
        "GET",
        "/v1/artists/5",
        ScriptedResponse::json(200, r#"{"id":5,"name":"Daft Punk"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/5/albums",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"id":10,"title":"Homework","artists":[{"id":5,"name":"Daft Punk"}]}]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/artists/5/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":41,"title":"Faixa Um","duration":200},{"id":42,"title":"Faixa Dois","duration":220}]}"#,
        ),
    );
    // O mix com duas faixas (o cabeçalho pode não vir: a página segue).
    server.on(
        "GET",
        "/v1/mixes/mix-0001/items",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"type":"track","item":{"id":41,"title":"Faixa Um","duration":200}},{"type":"track","item":{"id":42,"title":"Faixa Dois","duration":220}}]}"#,
        ),
    );
    // As curtidas da conta (a rota Liked Songs e a seção Tracks da
    // Coleção) e os grids da Coleção.
    server.on(
        "GET",
        "/v1/users/12345678/favorites/tracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"created":"2026-10-01T12:00:00.000+0000","item":{"id":41,"title":"Liked One","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}]}}]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/albums",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"created":"2026-10-01T12:00:00.000+0000","item":{"id":1,"title":"Album Um","artists":[{"id":8847,"name":"Daft Punk"}]}}]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/artists",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"created":"2026-10-01T12:00:00.000+0000","item":{"id":5,"name":"Daft Punk"}}]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(200, &playlists_json("Minha Lista")),
    );
    // A busca v2 com um resultado de cada tipo.
    server.on(
        "GET",
        "/v2/search/",
        ScriptedResponse::json(
            200,
            r#"{"topHits":[{"type":"ARTISTS","value":{"id":5,"name":"Daft Punk"}}],"artists":{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"id":5,"name":"Daft Punk"}]},"albums":{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]},"tracks":{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]},"playlists":{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]},"videos":{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]},"didYouMean":null}"#,
        ),
    );
    // A página de dados da shelf ("View all").
    server.on(
        "GET",
        "/v1/pages/data/aaaaaaaa-0000-4000-8000-000000000009",
        ScriptedResponse::json(
            200,
            r#"{"limit":20,"offset":0,"totalNumberOfItems":1,"title":"Editor's picks","items":[{"uuid":"bbbbbbbb-0000-4000-8000-000000000004","title":"Sample One","squareImage":"cccc1111-2222-3333-4444-555566667780","numberOfTracks":30}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    // Cada variante de rota, com o id da raiz da tela que a despacha —
    // abrir e renderizar SEM pânico, com a página na tela (nada de
    // conteúdo em branco).
    let playlist_id = model::PlaylistId(PLAYLIST_UUID.into());
    let routes: Vec<(Route, &str)> = vec![
        (Route::Home, "home"),
        (
            Route::Search {
                query: "daft".into(),
            },
            "search-page",
        ),
        (Route::Collection, "collection-page"),
        (Route::Album(model::AlbumId(1)), "album-page"),
        (Route::Artist(model::ArtistId(5)), "artist-page"),
        (
            Route::ArtistTopTracks(model::ArtistId(5)),
            "artist-toptracks-page",
        ),
        (
            Route::ArtistSection(model::ArtistId(5), ArtistSection::Albums),
            "artist-section-page",
        ),
        (Route::Playlist(playlist_id.clone()), "playlist-page"),
        (Route::Mix(model::MixId("mix-0001".into())), "mix-page"),
        (
            Route::Shelf {
                title: "Para você".into(),
                path: "pages/data/aaaaaaaa-0000-4000-8000-000000000009".into(),
            },
            "shelf-page",
        ),
        (Route::LikedSongs, "liked-songs-page"),
    ];
    for (route, root) in routes {
        let route = route.clone();
        let root = root.to_string();
        router.update(cx, |router, cx| router.open(route.clone(), cx));
        until_visible(cx, window, &root).await;
        // Nada de placeholder: o despacho resolveu a rota numa tela.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("page-placeholder").is_none(),
                "a rota {route:?} despachou numa tela de verdade"
            );
        })
        .unwrap();
        // As telas com tabela virtualizada mostram as linhas.
        let row = match &route {
            Route::Collection => "liked-row-0",
            Route::Album(_) => "album-row-0",
            Route::ArtistTopTracks(_) => "artist-all-row-0",
            Route::Playlist(_) => "playlist-row-0",
            Route::Mix(_) => "mix-row-0",
            Route::LikedSongs => "liked-row-0",
            _ => continue,
        };
        until_visible(cx, window, row).await;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let found = window.find(row);
            assert!(found.visible(), "a linha está recortada: {found:?}");
            assert_eq!(found.bounds().size.height, px(48.));
        })
        .unwrap();
    }
}

/// `artist_top_tracks_page_numbers_each_row_with_cover`: a página cheia das
/// top tracks mostra a numeração junto da capa em cada linha (o
/// número à esquerda da capa), com Reproduzir e Aleatório no topo.
#[gpui_kit::test]
async fn artist_top_tracks_page_numbers_each_row_with_cover(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/artists/5",
        ScriptedResponse::json(200, r#"{"id":5,"name":"Daft Punk"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/5/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":41,"title":"Faixa Um","duration":200,"artists":[{"id":5,"name":"Daft Punk"}],"album":{"id":1,"title":"Album","cover":"cccc1111-2222-3333-4444-555566667780"}},{"id":42,"title":"Faixa Dois","duration":220,"artists":[{"id":5,"name":"Daft Punk"}],"album":{"id":1,"title":"Album","cover":"cccc1111-2222-3333-4444-555566667780"}}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::ArtistTopTracks(model::ArtistId(5)), cx);
    });
    for (row, number) in [("artist-all-row-0", "1"), ("artist-all-row-1", "2")] {
        until_visible(cx, window, row).await;
        until_visible(cx, window, &format!("{row}-number")).await;
        until_visible(cx, window, &format!("{row}-cover")).await;
        let shown = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .find(format!("{row}-number"))
                    .label()
                    .map(str::to_string)
            })
            .unwrap();
        assert_eq!(shown.as_deref(), Some(number), "o número da linha {row}");
        let (number_left, cover_left) = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let number = window.find(format!("{row}-number")).bounds().left();
                let cover = window.find(format!("{row}-cover")).bounds().left();
                (f32::from(number), f32::from(cover))
            })
            .unwrap();
        assert!(
            number_left < cover_left,
            "o número vem antes da capa na linha {row}"
        );
    }
    until_visible(cx, window, "toptracks-play").await;
    until_visible(cx, window, "toptracks-shuffle").await;
}

/// O álbum do catálogo (`v1/albums/{id}`).
fn album_json(id: u64, title: &str) -> String {
    format!(
        r#"{{"id":{id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":300,"duration":36000}}"#
    )
}

/// A página de faixas do álbum com 100 itens (a página fica alta — o
/// suficiente para rolar bem além da dobra).
fn tracks_json(offset: u32, total: u32) -> String {
    let end = (offset + 100).min(total);
    let items: Vec<String> = (offset..end)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"Track {index}","duration":200}}"#,
                100_000 + index
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
        items.join(",")
    )
}

/// `back_forward_restores_scroll`: a rolagem do conteúdo é da ROTA —
/// rolar a Home, abrir um álbum e voltar devolve a Home com a rolagem
/// onde estava (o dado é reusado E a rolagem volta).
#[gpui_kit::test]
async fn back_forward_restores_scroll(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A Home: uma shelf no feed e as seções finais com muitas linhas —
    // a página fica alta, bem além da dobra.
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(
            200,
            r#"{"page":{"cursor":null},"items":[{"type":"HORIZONTAL_LIST","title":"For you","items":[{"type":"PLAYLIST","data":{"uuid":"bbbbbbbb-0000-4000-8000-000000000004","title":"Sample Pick","squareImage":"cccc1111-2222-3333-4444-555566667780","numberOfTracks":30,"duration":1800}}]}]}"#,
        ),
    );
    server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
    let recent_items: Vec<String> = (0..20)
        .map(|index| {
            format!(
                r#"{{"type":"track","item":{{"id":{index},"title":"Recent {index}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}]}},"playedAt":"2026-11-27T10:00:00Z"}}"#
            )
        })
        .collect();
    let recent_page = format!(r#"{{"items":[{}]}}"#, recent_items.join(","));
    server.on(
        "GET",
        "/v1/me/player/recently-played",
        ScriptedResponse::json(200, &recent_page),
    );
    server.on(
        "GET",
        "/v1/me/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/artists",
        ScriptedResponse::json(
            200,
            r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
        ),
    );
    // O álbum (a rota do meio).
    server.on(
        "GET",
        "/v1/albums/2",
        ScriptedResponse::json(200, &album_json(2, "Album Two")),
    );
    server.on(
        "GET",
        "/v1/albums/2/tracks",
        ScriptedResponse::json(200, &tracks_json(0, 300)),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    let b = Route::Album(model::AlbumId(2));

    // A Home carrega com as seções (a página fica alta).
    until_visible(cx, window, "home-recently-section").await;
    let unscrolled_top = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("home-feed").bounds().top()
        })
        .unwrap();

    // Rola a Home pelo seam da shell (o handle da rota): 400px.
    shell.update(cx, |shell, _| {
        shell
            .scroll_handle_for_test(&Route::Home)
            .set_offset(point(px(0.), px(-400.)));
    });
    let scrolled_top = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("home-feed").bounds().top()
        })
        .unwrap();
    assert_eq!(
        scrolled_top,
        unscrolled_top - px(400.),
        "a Home está 400px acima: {scrolled_top:?}"
    );

    // Abre o álbum e volta: a rolagem da Home volta onde estava.
    router.update(cx, |router, cx| router.open(b.clone(), cx));
    until_visible(cx, window, "album-hero").await;
    router.update(cx, |router, cx| {
        router.back(cx);
    });
    until_visible(cx, window, "home-recently-section").await;
    let back_top = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("home-feed").bounds().top()
        })
        .unwrap();
    assert_eq!(
        back_top, scrolled_top,
        "voltar restaurou a rolagem da Home ({back_top:?} == {scrolled_top:?})"
    );
    // E o handle segue na posição (não zerou ao trocar de rota).
    shell.update(cx, |shell, _| {
        assert_eq!(
            shell.scroll_handle_for_test(&Route::Home).offset().y,
            px(-400.),
            "o offset da Home sobreviveu à ida ao álbum e à volta"
        );
    });

    // A rota do álbum tem rolagem PRÓPRIA: nasce no topo, não na da Home.
    shell.update(cx, |shell, _| {
        assert_eq!(
            shell.scroll_handle_for_test(&b).offset().y,
            px(0.),
            "a rota do álbum nasce no topo (não herda a rolagem da Home)"
        );
    });
}

/// `page_scrolls_with_queue_open`: com o painel da fila aberto a página
/// segue rolando (a coluna que reserva o painel não solta a altura da área).
#[gpui_kit::test]
async fn page_scrolls_with_queue_open(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/albums/2",
        ScriptedResponse::json(200, &album_json(2, "Album Two")),
    );
    server.on(
        "GET",
        "/v1/albums/2/tracks",
        ScriptedResponse::json(200, &tracks_json(0, 100)),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    let route = Route::Album(model::AlbumId(2));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    until_visible(cx, window, "album-row-0").await;

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("queue", cx);
    })
    .unwrap();
    until_visible(cx, window, "queue-panel").await;
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();

    let handle = shell.update(cx, |shell, _| shell.scroll_handle_for_test(&route));
    assert!(
        handle.max_offset().y >= px(100. * 48. - 800.),
        "a página rola com a fila aberta: {:?}",
        handle.max_offset()
    );
}

/// Abre o álbum 2 (100 faixas: a página rola) e devolve a janela, a
/// shell e a sessão. As faixas saem como tocáveis (`allowStreaming`), como
/// as dos outros testes de página.
async fn open_long_album(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Shell>, Entity<Session>) {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/albums/2",
        ScriptedResponse::json(200, &album_json(2, "Album Two")),
    );
    let items: Vec<String> = (0..100)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"Track {index}","duration":200,"allowStreaming":true}}"#,
                100_000 + index
            )
        })
        .collect();
    let tracks = format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":100,"items":[{}]}}"#,
        items.join(",")
    );
    server.on(
        "GET",
        "/v1/albums/2/tracks",
        ScriptedResponse::json(200, &tracks),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session.clone(), player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    let route = Route::Album(model::AlbumId(2));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    until_visible(cx, window, "album-row-0").await;
    (window, shell, session)
}

/// `offline_banner_pushes_page_and_sticky_bar`: com o banner offline, a
/// página nasce abaixo do overlay (o título do herói fora dele), a barra
/// fixa entra abaixo dele e o Play dela recebe o clique.
#[gpui_kit::test]
async fn offline_banner_pushes_page_and_sticky_bar(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, shell, session) = open_long_album(cx).await;
    let route = Route::Album(model::AlbumId(2));

    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    until_visible(cx, window, "offline-banner").await;

    // No topo, a página nasce abaixo do overlay (o título do herói fora
    // dele).
    let overlay_bottom = edges(cx, window, "top-bar-overlay")[3];
    let hero_top = edges(cx, window, "album-hero-title")[1];
    assert!(
        hero_top >= overlay_bottom,
        "o título do herói nasce abaixo do overlay ({hero_top} >= {overlay_bottom})"
    );

    // Rola até o fim: a barra fixa aparece abaixo do overlay.
    shell.update(cx, |shell, _| {
        let handle = shell.scroll_handle_for_test(&route);
        let max = handle.max_offset().y;
        handle.set_offset(point(px(0.), -max));
    });
    until_visible(cx, window, "sticky-bar").await;

    let overlay_bottom = edges(cx, window, "top-bar-overlay")[3];
    let sticky_top = edges(cx, window, "sticky-bar")[1];
    assert!(
        sticky_top >= overlay_bottom,
        "a barra fixa nasce abaixo do overlay ({sticky_top} >= {overlay_bottom})"
    );

    // O clique no Play da barra fixa chega ao player (não morre no
    // overlay que oclui): sem cópia guardada, o player avisa a falha em
    // vez de tocar.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-sticky-play", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // O clique ancora o contexto no player na hora (o resto da
    // resolução é assíncrono e falha sem rede — o que importa aqui é que
    // o clique chegou ao botão, e não morreu no overlay).
    shell.read_with(cx, |shell, cx| {
        let uri = shell.player_for_test().read(cx).context_uri().to_owned();
        assert!(
            uri.starts_with("tidal:album:2"),
            "o Play da barra fixa ancorou o contexto: {uri:?}"
        );
    });
}

/// `content_scrollbar_starts_below_overlay`: com página longa, o trilho
/// da rolagem do conteúdo começa abaixo do overlay (online e offline).
#[gpui_kit::test]
async fn content_scrollbar_starts_below_overlay(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, _shell, session) = open_long_album(cx).await;

    for offline in [false, true] {
        session.update(cx, |session, cx| session.set_offline_mode(offline, cx));
        cx.run_until_parked();
        let overlay_bottom = edges(cx, window, "top-bar-overlay")[3];
        let scrollbar_top = edges(cx, window, "content-scrollbar")[1];
        assert!(
            scrollbar_top >= overlay_bottom,
            "a régua começa abaixo do overlay (offline={offline}: {scrollbar_top} >= {overlay_bottom})"
        );
    }
}

/// `sticky_bar_appears_when_header_hides_under_overlay`: rolando até o
/// fim do cabeçalho ficar exatamente sob o overlay, a barra fixa entra.
#[gpui_kit::test]
async fn sticky_bar_appears_when_header_hides_under_overlay(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, shell, _session) = open_long_album(cx).await;
    let route = Route::Album(model::AlbumId(2));

    // O fim do cabeçalho (as ações) no topo, e a base do overlay.
    let actions_bottom = edges(cx, window, "album-actions")[3];
    let overlay_bottom = edges(cx, window, "top-bar-overlay")[3];
    // Vinte px além do ponto exato: visível no novo limiar (fim do
    // cabeçalho sob o overlay), ainda escondida no antigo (+56).
    let scrolled = actions_bottom - overlay_bottom + 20.0;
    shell.update(cx, |shell, _| {
        let handle = shell.scroll_handle_for_test(&route);
        handle.set_offset(point(px(0.), px(-scrolled)));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("sticky-bar").is_some(),
            "a barra fixa entra quando o cabeçalho se esconde sob o overlay"
        );
    })
    .unwrap();
}

/// Abre o menu Mais do cabeçalho da página e afirma a capa 38 no lugar
/// do glifo.
fn check_head_cover(cx: &mut TestAppContext, window: AnyWindowHandle, more: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(more, cx);
    })
    .unwrap();
    for _ in 0..100 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("item-menu-head-cover").is_some()
            })
            .unwrap();
        if found {
            break;
        }
        cx.run_until_parked();
    }
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("item-menu-head-cover").is_some(),
            "o cabeçalho do menu mostra a capa ({more})"
        );
        assert!(
            window.try_find("item-menu-head-icon").is_none(),
            "com capa não há glifo ({more})"
        );
    })
    .unwrap();
}

/// `item_menu_head_shows_cover_for_playlist_mix_artist`: o cabeçalho do
/// menu mostra a capa 38 para playlist (a quadrada), mix e artista (a
/// foto, recortada redonda pelo `head`), em vez do glifo genérico.
#[gpui_kit::test]
async fn item_menu_head_shows_cover_for_playlist_mix_artist(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const PLAYLIST: &str = "bbbbbbbb-1111-4222-8333-444444444444";
    const SQUARE: &str = "11111111-2222-3333-4444-555566667771";
    const WIDE: &str = "22222222-2222-3333-4444-555566667772";
    const MIX_COVER: &str = "https://resources.tidal.com/images/mix/cover.jpg";
    const PHOTO: &str = "33333333-2222-3333-4444-555566667773";
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/ids",
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    // A playlist com as duas capas (a quadrada vence).
    server.on(
        "GET",
        &format!("/v1/playlists/{PLAYLIST}"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"uuid":"{PLAYLIST}","title":"Lista","squareImage":"{SQUARE}","image":"{WIDE}","numberOfTracks":2,"duration":400,"creator":{{"id":12345678,"name":"Ada"}}}}"#
            ),
        ),
    );
    let wrapped = |ids: &[u64]| {
        let items: Vec<String> = ids
            .iter()
            .map(|id| {
                format!(
                    r#"{{"type":"track","item":{{"id":{id},"title":"Faixa {id}","duration":200,"artists":[{{"id":8847,"name":"Daft Punk"}}]}}}}"#
                )
            })
            .collect();
        format!(
            r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{}]}}"#,
            ids.len(),
            items.join(",")
        )
    };
    server.on(
        "GET",
        &format!("/v1/playlists/{PLAYLIST}/items"),
        ScriptedResponse::json(200, &wrapped(&[1, 2])),
    );
    server.on(
        "GET",
        &format!("/v1/playlists/{PLAYLIST}/recommendations/items"),
        ScriptedResponse::json(200, &wrapped(&[3, 4])),
    );
    // O mix com a capa na página.
    server.on(
        "GET",
        "/v1/pages/mix",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"rows":[{{"modules":[{{"type":"MIX_HEADER","mix":{{"id":"m-1","title":"Mix","subTitle":"S","mixType":"DISCOVERY_MIX","mixImages":[{{"url":"{MIX_COVER}","width":640}}]}}}}]}}]}}"#
            ),
        ),
    );
    server.on(
        "GET",
        "/v1/mixes/m-1/items",
        ScriptedResponse::json(200, &wrapped(&[5, 6])),
    );
    // O artista com foto.
    server.on(
        "GET",
        "/v1/artists/6",
        ScriptedResponse::json(
            200,
            &format!(r#"{{"id":6,"name":"Yara","picture":"{PHOTO}"}}"#),
        ),
    );
    server.on(
        "GET",
        "/v1/artists/6/bio",
        ScriptedResponse::json(200, r#"{"text":"Curta."}"#),
    );
    let tracks = r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":1,"title":"Uma","duration":100,"allowStreaming":true,"artists":[{"id":6,"name":"Yara"}],"album":{"id":8,"title":"Longo"}},{"id":2,"title":"Duas","duration":100,"allowStreaming":true,"artists":[{"id":6,"name":"Yara"}],"album":{"id":8,"title":"Longo"}}]}"#;
    for path in ["/v1/artists/6/toptracks", "/v1/artists/6/radio"] {
        server.on("GET", path, ScriptedResponse::json(200, tracks));
    }
    server.on(
        "GET",
        "/openapi/artists/6/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[],"included":[],"links":{"meta":{"total":0}}}"#,
        ),
    );

    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    router.update(cx, |router, cx| {
        router.open(Route::Playlist(model::PlaylistId(PLAYLIST.to_string())), cx)
    });
    until_visible(cx, window, "playlist-more").await;
    check_head_cover(cx, window, "playlist-more");

    router.update(cx, |router, cx| {
        router.open(Route::Mix(model::MixId("m-1".to_string())), cx)
    });
    until_visible(cx, window, "mix-more").await;
    // O herói do mix empurra as ações para baixo da dobra: rola antes.
    shell.update(cx, |shell, _| {
        let route = Route::Mix(model::MixId("m-1".to_string()));
        shell
            .scroll_handle_for_test(&route)
            .set_offset(point(px(0.), px(-300.)));
    });
    check_head_cover(cx, window, "mix-more");

    router.update(cx, |router, cx| {
        router.open(Route::Artist(model::ArtistId(6)), cx)
    });
    until_visible(cx, window, "artist-more").await;
    check_head_cover(cx, window, "artist-more");
}

/// O rótulo do item `index` do menu aberto, ou `None` sem item.
fn popup_label(cx: &mut TestAppContext, window: AnyWindowHandle, index: usize) -> Option<String> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .try_find(index)
            .and_then(|item| item.label().map(str::to_string))
    })
    .unwrap()
}

/// `about_bio_curta_nao_prende_rolagem`: com a bio de 1 linha e sem
/// similares, o *Bio* do menu é consumido em poucos quadros (mesmo sem
/// alcançar o alvo) e a rolagem volta a obedecer.
#[gpui_kit::test]
async fn about_bio_curta_nao_prende_rolagem(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/favorites/ids",
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/artists/5",
        ScriptedResponse::json(200, r#"{"id":5,"name":"Daft Punk"}"#),
    );
    // A bio de 1 linha.
    server.on(
        "GET",
        "/v1/artists/5/bio",
        ScriptedResponse::json(200, r#"{"text":"Curta."}"#),
    );
    let tracks = r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":1,"title":"Uma","duration":100,"allowStreaming":true,"artists":[{"id":5,"name":"Daft Punk"}],"album":{"id":8,"title":"Longo"}},{"id":2,"title":"Duas","duration":100,"allowStreaming":true,"artists":[{"id":5,"name":"Daft Punk"}],"album":{"id":8,"title":"Longo"}}]}"#;
    for path in ["/v1/artists/5/toptracks", "/v1/artists/5/radio"] {
        server.on("GET", path, ScriptedResponse::json(200, tracks));
    }
    // Sem similares: só a bio na aba.
    server.on(
        "GET",
        "/openapi/artists/5/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[],"included":[],"links":{"meta":{"total":0}}}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    let route = Route::Artist(model::ArtistId(5));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    until_visible(cx, window, "artist-actions").await;

    // Pelo menu *Bio*: abre a aba Sobre com o pedido de rolagem.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let bio = crate::messages::BIO.text().to_string();
    let index = (0..32)
        .find(|index| popup_label(cx, window, *index).as_deref() == Some(bio.as_str()))
        .expect("Bio no menu do artista");
    cx.update_window(window, |_, window, cx| {
        window.within("popup-menu").click(index, cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Alguns quadros depois, o pedido foi consumido (a bio curta nunca
    // alcança o alvo exato).
    for _ in 0..10 {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    shell.read_with(cx, |shell, cx| {
        assert!(
            !shell.about_pending_for_test(model::ArtistId(5), cx),
            "o pedido do Bio foi consumido"
        );
    });

    // Rolar para cima obedece: o offset fica em 0 (não é reescrito).
    shell.update(cx, |shell, _| {
        let handle = shell.scroll_handle_for_test(&route);
        handle.set_offset(point(px(0.), px(0.)));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    shell.update(cx, |shell, _| {
        assert_eq!(
            shell.scroll_handle_for_test(&route).offset().y,
            px(0.),
            "a rolagem para cima fica em 0"
        );
    });
}

/// Onde o elemento `id` está na janela: `(esquerda, topo, direita, base)`.
fn edges(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> [f32; 4] {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window
            .try_find(id.clone())
            .unwrap_or_else(|| panic!("falta o elemento {id}"))
            .bounds();
        [
            f32::from(bounds.left()),
            f32::from(bounds.top()),
            f32::from(bounds.right()),
            f32::from(bounds.bottom()),
        ]
    })
    .unwrap()
}

/// Abaixo de 900 a sidebar vira o rail sozinha (sem gravar a preferência), a
/// player bar cabe sem sobrepor os blocos e o painel da fila abre inteiro,
/// ao lado da página.
#[gpui_kit::test]
async fn narrow_layout_keeps_queue_reachable(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, shell) =
        open_shell_with(cx, session, player, Settings::default(), dirs, (899., 600.));
    cx.update(|cx| {
        let min = main_window_options(None, true, cx)
            .window_min_size
            .expect("a principal tem mínimo");
        assert!(
            min.width < px(900.),
            "o layout estreito precisa ser alcançável: mínimo {min:?}"
        );
    });
    let min_width = cx.update(|cx| {
        f32::from(
            main_window_options(None, true, cx)
                .window_min_size
                .expect("mínimo")
                .width,
        )
    });

    for width in [899., min_width] {
        cx.simulate_window_resize(window, size(px(width), px(600.)));
        cx.run_until_parked();

        let rail = edges(cx, window, "sidebar-rail");
        assert_eq!(rail[2] - rail[0], 72.0, "rail em {width}");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("sidebar-panel").is_none(), "em {width}");
        })
        .unwrap();

        let track = edges(cx, window, "player-track");
        let transport = edges(cx, window, "player-transport");
        let utilities = edges(cx, window, "player-utilities");
        assert!(track[0] >= 0.0, "{track:?} em {width}");
        assert!(
            track[2] <= transport[0],
            "{track:?} {transport:?} em {width}"
        );
        assert!(
            transport[2] <= utilities[0],
            "{transport:?} {utilities:?} em {width}"
        );
        assert!(utilities[2] <= width, "{utilities:?} em {width}");
        for inside in ["previous", "next", "seek-bar"] {
            let found = edges(cx, window, inside);
            assert!(
                found[0] >= transport[0] && found[2] <= transport[2],
                "{inside} sai do transporte em {width}: {found:?} {transport:?}"
            );
        }
        let queue = edges(cx, window, "queue");
        assert!(
            queue[0] >= utilities[0] && queue[2] <= width,
            "o botão da fila fica à vista em {width}: {queue:?}"
        );

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("queue", cx);
        })
        .unwrap();
        until_visible(cx, window, "queue-panel").await;
        let panel = edges(cx, window, "queue-panel");
        let page = edges(cx, window, "page-column");
        let rail = edges(cx, window, "sidebar-rail");
        assert!(panel[2] <= width, "{panel:?} em {width}");
        assert!(panel[0] >= rail[2], "o painel não cobre o rail: {panel:?}");
        assert!(
            page[2] <= panel[0],
            "a página termina antes do painel em {width}: {page:?} {panel:?}"
        );
        assert!(
            page[2] - page[0] >= 340.0,
            "sobra página com a fila aberta em {width}: {page:?}"
        );
        assert!(panel[1] >= 56.0 && panel[3] <= 600.0 - 88.0, "{panel:?}");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("queue-close", cx);
            window.render_frame(cx);
            assert!(window.try_find("queue-panel").is_none(), "o X alcança");
        })
        .unwrap();
    }

    // O Ctrl+B no estreito não mexe na preferência da janela larga.
    cx.dispatch_keystroke(window, Keystroke::parse("ctrl-b").unwrap());
    cx.run_until_parked();
    cx.update(|cx| assert!(!settings_of(&shell, cx).sidebar_collapsed));

    // Alargar devolve o painel, e os blocos da barra seguem separados.
    for width in [900., 1200.] {
        cx.simulate_window_resize(window, size(px(width), px(600.)));
        cx.run_until_parked();
        let panel = edges(cx, window, "sidebar-panel");
        assert_eq!(panel[2] - panel[0], 240.0, "em {width}");
        let track = edges(cx, window, "player-track");
        let transport = edges(cx, window, "player-transport");
        let utilities = edges(cx, window, "player-utilities");
        assert!(
            track[2] <= transport[0],
            "{track:?} {transport:?} em {width}"
        );
        assert!(
            transport[2] <= utilities[0] && utilities[2] <= width,
            "{transport:?} {utilities:?} em {width}"
        );
        let seek = edges(cx, window, "seek-bar");
        assert!(
            seek[0] >= transport[0] && seek[2] <= transport[2],
            "{seek:?} {transport:?} em {width}"
        );
    }
}

/// `go_online_retries_page_load`: sem rede (o offline automático), o
/// estado vazio offline da página tem o "Go online" — desliga o modo
/// offline, sonda a rede e pede a página de novo.
#[gpui_kit::test]
async fn go_online_retries_page_load(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on("GET", "/v2/search/", ScriptedResponse::json(200, "{}"));
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session.clone(), player);
    session.update(cx, |session, cx| {
        for _ in 0..3 {
            session.note_network_error();
        }
        cx.notify();
    });
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Search { query: "x".into() }, cx)
    });
    until_visible(cx, window, "search-offline").await;
    assert!(gets_to(&server, "/v2/search/").is_empty());

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("search-offline-go-online", cx);
    })
    .unwrap();
    until(cx, Duration::from_secs(3), || {
        !gets_to(&server, "/v2/search/").is_empty()
    })
    .await;
    cx.update(|cx| assert!(!settings_of(&shell, cx).offline_mode, "o modo offline saiu"));
    session.read_with(cx, |session, _| {
        assert!(!session.is_offline(), "online de novo")
    });
}
