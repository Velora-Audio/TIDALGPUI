//! Testes do armazenamento de páginas: voltar/avançar reusa a página
//! viva sem re-buscar, a janela do scroll fundo não duplica o pedido em
//! voo, a resposta de geração velha é descartada, cada tipo de rota
//! carrega a sua página e o despejo LRU segue as capas do TIDAL. A rede
//! é só contra o servidor HTTP local do `tidal`, no runtime real do app.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::{AppContext, Entity, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::account_cache::{AccountCache, Cache, HomeSnapshot};
use crate::i18n::Locale;
use crate::router::{ArtistSection, Route, Router};
use crate::session::tests::{USER_JSON, endpoints, local_server, until};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};

use super::{HomeData, Loadable, PageData, Pages, evict_over_cap};

/// A página de dados de uma shelf: itens crus que o app adivinha
/// (playlist pelo `uuid`), como no fixture `shelf_data` do crate `tidal`.
const SHELF_PAGE: &str = r#"{"limit":20,"offset":0,"totalNumberOfItems":2,"title":"Editor's picks","items":[{"uuid":"bbbbbbbb-0000-4000-8000-000000000001","title":"Sample One","squareImage":"cccc1111-2222-3333-4444-555566667777","numberOfTracks":30},{"uuid":"bbbbbbbb-0000-4000-8000-000000000002","title":"Sample Two","numberOfTracks":12}]}"#;

/// O feed v2 com uma shelf só: basta para a Home ficar pronta (o
/// formato é o do teste de cursor do crate `tidal`).
const FEED_ONE_SHELF: &str = r#"{"page":{"cursor":null},"items":[{"type":"HORIZONTAL_LIST","title":"One","items":[{"type":"PLAYLIST","data":{"uuid":"u-one","title":"P One"}}]}]}"#;

/// A página do cabeçalho do mix (`pages/mix`): módulo MIX_HEADER, como
/// no fixture `mix_header` do crate `tidal`.
const MIX_HEADER: &str = r#"{"rows":[{"modules":[{"type":"MIX_HEADER","mix":{"id":"mix-0001","title":"My Daily Discovery","subTitle":"Daft Punk and more","images":{"SMALL":{"url":"https://images.tidal.com/mix/s.jpg","width":320,"height":320}}}}]}]}"#;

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

/// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json())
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

/// O álbum do catálogo (`v1/albums/{id}`).
fn album_json(id: u64, title: &str) -> String {
    format!(
        r#"{{"id":{id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":300,"duration":3600}}"#
    )
}

/// A página de faixas com `total` no envelope (itens crus: álbum e top
/// tracks). A mesma resposta serve qualquer janela — o teste conta as
/// requisições; a fusão é do `WindowedList`.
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

/// A página de itens embrulhados (`{type, item}`: playlist e mix).
fn wrapped_tracks_json(offset: u32, total: u32) -> String {
    let end = (offset + 100).min(total);
    let items: Vec<String> = (offset..end)
        .map(|index| {
            format!(
                r#"{{"type":"track","item":{{"id":{},"title":"Track {index}","duration":200}}}}"#,
                100_000 + index
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
        items.join(",")
    )
}

/// O álbum inteiro no servidor: o cabeçalho e as faixas (300 no total).
fn script_album(server: &TestServer, id: u64, title: &str) {
    server.on(
        "GET",
        &format!("/v1/albums/{id}"),
        ScriptedResponse::json(200, &album_json(id, title)),
    );
    server.on(
        "GET",
        &format!("/v1/albums/{id}/tracks"),
        ScriptedResponse::json(200, &tracks_json(0, 300)),
    );
}

/// Diretórios de teste isolados por teste (o cache de conta mora neles).
fn test_dirs() -> (tempfile::TempDir, AppDirs) {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let dirs = AppDirs::under(dir.path());
    (dir, dirs)
}

/// Uma shelf mínima com título (o conteúdo não importa para o cache).
fn shelf(title: &str) -> model::Shelf {
    model::Shelf {
        title: Some(title.into()),
        layout: model::ShelfLayout::Cards,
        items: Vec::new(),
        more: None,
        header_title: None,
        header_cover: None,
    }
}

/// Os GETs de um caminho exato (a query fica de fora do casamento — as
/// faixas de `…/1/tracks` não contam para o álbum `…/1`).
fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET" && request.path.split('?').next() == Some(path))
        .map(|request| request.path)
        .collect()
}

/// Os GETs de um caminho com a query dada (ex.: `offset=100`).
fn gets_with(server: &TestServer, path: &str, query: &str) -> Vec<String> {
    gets_to(server, path)
        .into_iter()
        .filter(|full| full.contains(query))
        .collect()
}

/// O que a shell fará a cada navegação: carrega a rota corrente.
fn ensure_current(cx: &mut TestAppContext, router: &Entity<Router>, pages: &Entity<Pages>) {
    let current = router.update(cx, |router, _| router.current().clone());
    pages.update(cx, |pages, cx| pages.ensure_loaded(&current, cx));
}

/// Espera a página da rota ficar pronta.
async fn wait_ready(cx: &mut TestAppContext, pages: &Entity<Pages>, route: &Route) {
    cx.condition(pages, |pages, _| {
        matches!(pages.page(route), Some(Loadable::Ready { .. }))
    })
    .await;
}

/// Um deep link `tidal://video/{id}` (ou o top hit da busca) carrega os
/// metadados do vídeo pela rota dele — não pela de faixas — e guarda a
/// geração da busca como qualquer outra página.
#[gpui_kit::test]
async fn video_id_resolves_its_own_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/videos/113264",
        ScriptedResponse::json(
            200,
            r#"{"id":113264,"title":"Get Lucky (Video)","duration":372,"imageId":"aaaa1111-2222-3333-4444-555566667777","artists":[{"id":8847,"name":"Daft Punk"}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    let route = Route::Video(model::VideoId(113264));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    ensure_current(cx, &router, &pages);
    wait_ready(cx, &pages, &route).await;

    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Video(data),
            ..
        }) => {
            assert_eq!(data.video.id, model::VideoId(113264));
            assert_eq!(data.video.title, "Get Lucky (Video)");
            assert_eq!(data.video.duration_secs, 372);
        }
        other => panic!("página do vídeo não carregou: {other:?}"),
    });
    assert_eq!(gets_to(&server, "/v1/videos/113264").len(), 1);
    assert!(gets_to(&server, "/v1/tracks/113264").is_empty());

    // Reabrir a mesma rota reusa a página pronta: uma geração, um pedido.
    router.update(cx, |router, cx| router.open(Route::Home, cx));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    ensure_current(cx, &router, &pages);
    cx.run_until_parked();
    assert_eq!(gets_to(&server, "/v1/videos/113264").len(), 1);
}

/// Voltar/avançar restaura a página viva SEM re-buscar: o dado está no
/// armazenamento, com a geração que o buscou (Review Focus 4).
#[gpui_kit::test]
async fn back_forward_reuses_page_without_refetch(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_album(&server, 1, "Album One");
    script_album(&server, 2, "Album Two");
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let router = cx.new(|cx| Router::new(Route::Home, cx));

    let a = Route::Album(model::AlbumId(1));
    let b = Route::Album(model::AlbumId(2));

    router.update(cx, |router, cx| router.open(a.clone(), cx));
    ensure_current(cx, &router, &pages);
    wait_ready(cx, &pages, &a).await;

    router.update(cx, |router, cx| router.open(b.clone(), cx));
    ensure_current(cx, &router, &pages);
    wait_ready(cx, &pages, &b).await;

    let a_requests = gets_to(&server, "/v1/albums/1").len();
    let b_requests = gets_to(&server, "/v1/albums/2").len();

    // Voltar → A: a página viva volta na hora, sem nova requisição.
    router.update(cx, |router, cx| {
        assert_eq!(router.back(cx), Some(a.clone()))
    });
    ensure_current(cx, &router, &pages);
    pages.read_with(cx, |pages, _| {
        assert!(
            matches!(pages.page(&a), Some(Loadable::Ready { .. })),
            "A volta pronta, sem espera"
        );
    });
    assert_eq!(
        gets_to(&server, "/v1/albums/1").len(),
        a_requests,
        "voltar não buscou A de novo"
    );

    // Avançar → B: também não.
    router.update(cx, |router, cx| {
        assert_eq!(router.forward(cx), Some(b.clone()))
    });
    ensure_current(cx, &router, &pages);
    pages.read_with(cx, |pages, _| {
        assert!(
            matches!(pages.page(&b), Some(Loadable::Ready { .. })),
            "B volta pronta, sem espera"
        );
    });
    assert_eq!(
        gets_to(&server, "/v1/albums/2").len(),
        b_requests,
        "avançar não buscou B de novo"
    );
}

/// O álbum sem foto do artista cai para a foto do artista buscado: o
/// `v1/albums/{id}` a omite em vários discos, e o herói precisa dela
/// (`Hero.avatar` é `Some`, vindo da foto completada).
#[gpui_kit::test]
async fn album_byline_falls_back_to_artist_picture(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // O álbum traz o artista SEM foto, como o v1 faz em vários discos.
    script_album(&server, 1, "Album Um");
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(
            200,
            r#"{"id":8847,"name":"Daft Punk","picture":"aaaaaaaa-1111-4222-8333-444444444444"}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let router = cx.new(|cx| Router::new(Route::Home, cx));

    let route = Route::Album(model::AlbumId(1));
    router.update(cx, |router, cx| router.open(route.clone(), cx));
    ensure_current(cx, &router, &pages);
    wait_ready(cx, &pages, &route).await;

    assert!(
        !gets_to(&server, "/v1/artists/8847").is_empty(),
        "o artista foi buscado para completar a foto"
    );
    pages.read_with(cx, |pages, _| {
        let Some(Loadable::Ready {
            data: PageData::Album(data),
            ..
        }) = pages.page(&route)
        else {
            panic!("o álbum ficou pronto");
        };
        assert!(
            data.album
                .artists
                .first()
                .expect("o álbum tem artista")
                .picture
                .is_some(),
            "a foto do artista completada alimenta o Hero.avatar"
        );
    });
}

/// A troca de idioma refaz as páginas em cache já no idioma novo: a
/// pronta fica até a nova chegar, e o pedido leva o `locale` novo.
#[gpui_kit::test]
async fn refresh_all_refetches_pages_in_the_new_locale(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(200, FEED_ONE_SHELF),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session.clone(), test_dirs().1, cx));

    pages.update(cx, |pages, cx| pages.ensure_loaded(&Route::Home, cx));
    wait_ready(cx, &pages, &Route::Home).await;
    assert_eq!(gets_to(&server, "/v2/home/feed/static").len(), 1);
    let first = gets_to(&server, "/v2/home/feed/static")[0].clone();
    assert!(first.contains("locale=en_US"), "{first}");

    // A troca de idioma chega à API e o cache é refeito: o pedido
    // seguinte já leva o `locale` novo.
    session.update(cx, |session, _| {
        session.apply_locale(Locale::PortugueseBrazil)
    });
    pages.update(cx, |pages, cx| pages.refresh_all(cx));
    until(cx, Duration::from_secs(3), || {
        gets_to(&server, "/v2/home/feed/static").len() >= 2
    })
    .await;
    let last = gets_to(&server, "/v2/home/feed/static")
        .last()
        .cloned()
        .expect("refetch da Home");
    assert!(last.contains("locale=pt_BR"), "{last}");
    pages.read_with(cx, |pages, _| {
        assert!(
            matches!(pages.page(&Route::Home), Some(Loadable::Ready { .. })),
            "a Home segue pronta, agora no idioma novo"
        );
    });
}

/// O scroll fundo pede a janela que falta UMA vez: o pedido em voo cobre
/// as visões repetidas (Review Focus 2 — o `WindowedList` garante a
/// fusão; o armazenamento garante que não dispara em cascata).
#[gpui_kit::test]
async fn window_request_deduplicated(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_album(&server, 1, "Deep Cuts");
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let route = Route::Album(model::AlbumId(1));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;

    // A mesma visão pedida duas vezes antes da resposta, e uma visão
    // menor DENTRO da janela em voo.
    pages.update(cx, |pages, cx| pages.request_window(&route, 100, 100, cx));
    pages.update(cx, |pages, cx| pages.request_window(&route, 100, 100, cx));
    pages.update(cx, |pages, cx| pages.request_window(&route, 120, 50, cx));

    // A janela chega e funde; as visões já conhecidas não pedem de novo.
    until(cx, Duration::from_secs(3), || {
        pages.read_with(cx, |pages, _| {
            matches!(
                pages.page(&route),
                Some(Loadable::Ready {
                    data: PageData::Album(album),
                    ..
                }) if album.tracks.item_at(150).is_some()
            )
        })
    })
    .await;
    // Um pedido só saiu para esta janela (duplicado teria sido
    // registrado antes da resposta chegar).
    assert_eq!(
        gets_with(&server, "/v1/albums/1/tracks", "offset=100").len(),
        1,
        "a janela foi pedida uma vez só"
    );

    // Depois de absorvida, a mesma visão não pede de novo.
    pages.update(cx, |pages, cx| pages.request_window(&route, 100, 100, cx));
    pages.update(cx, |pages, cx| pages.request_window(&route, 120, 50, cx));
    assert_eq!(
        gets_with(&server, "/v1/albums/1/tracks", "offset=100").len(),
        1,
        "a janela conhecida não pede de novo"
    );
}

/// A resposta atrasada de uma geração velha é descartada: quem manda é a
/// navegação mais recente (a geração de cada fluxo por página).
#[gpui_kit::test]
async fn stale_generation_discarded(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A primeira resposta do álbum demora 400 ms; a re-emissão chega na
    // hora e vence.
    server.on(
        "GET",
        "/v1/albums/7",
        ScriptedResponse::json(200, &album_json(7, "Resposta Lenta"))
            .with_delay(Duration::from_millis(400)),
    );
    server.on(
        "GET",
        "/v1/albums/7",
        ScriptedResponse::json(200, &album_json(7, "Resposta Viva")),
    );
    server.on(
        "GET",
        "/v1/albums/7/tracks",
        ScriptedResponse::json(200, &tracks_json(0, 300)),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let route = Route::Album(model::AlbumId(7));
    // Primeira carga (geração 1, lenta)…
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    until(cx, Duration::from_secs(2), || {
        !gets_to(&server, "/v1/albums/7").is_empty()
    })
    .await;
    // …e a re-emissão enquanto carrega: geração 2 vence.
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;

    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => assert_eq!(album.album.title, "Resposta Viva", "a geração viva venceu"),
        other => panic!("a página não ficou pronta: {other:?}"),
    });

    // A resposta lenta da geração 1 chega agora — e é descartada.
    cx.executor().timer(Duration::from_millis(700)).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => assert_eq!(
            album.album.title, "Resposta Viva",
            "a resposta atrasada não sobrescreveu"
        ),
        other => panic!("a página sumiu: {other:?}"),
    });
    // Uma re-emissão só: sem cascata de recargas.
    assert_eq!(
        gets_to(&server, "/v1/albums/7").len(),
        2,
        "duas cargas: a original e a re-emissão"
    );
}

/// A página que falha fica `Failed` com o aviso legível — sem URL e sem
/// segredo — e a revisita da rota tenta de novo: novo pedido, e o
/// sucesso substitui o aviso (a tela pode mostrar o erro e o "tentar de
/// novo" é voltar/revistar).
#[gpui_kit::test]
async fn failed_page_shows_notice_and_refetches(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A primeira resposta do álbum falha (404 — sem tentativa automática
    // da API, que o 429/5xx tem); a re-emissão (a última do script)
    // funciona.
    server.on("GET", "/v1/albums/9", ScriptedResponse::json(404, "{}"));
    server.on(
        "GET",
        "/v1/albums/9",
        ScriptedResponse::json(200, &album_json(9, "Album Nine")),
    );
    server.on(
        "GET",
        "/v1/albums/9/tracks",
        ScriptedResponse::json(200, &tracks_json(0, 300)),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let route = Route::Album(model::AlbumId(9));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));

    // Falhou: `Failed` com aviso legível, sem URL vazar.
    until(cx, Duration::from_secs(3), || {
        pages.read_with(cx, |pages, _| {
            matches!(pages.page(&route), Some(Loadable::Failed { .. }))
        })
    })
    .await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Failed { notice, .. }) => {
            assert!(!notice.is_empty(), "o aviso é legível");
            assert!(!notice.contains("http"), "o aviso não vaza URL: {notice}");
        }
        other => panic!("a página não falhou com aviso: {other:?}"),
    });

    // A revisita tenta de novo: novo pedido ao álbum…
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    // …e o sucesso substitui o aviso.
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => assert_eq!(
            album.album.title, "Album Nine",
            "o sucesso da tentativa substituiu o aviso"
        ),
        other => panic!("a revisita não recarregou: {other:?}"),
    });
    assert_eq!(
        gets_to(&server, "/v1/albums/9").len(),
        2,
        "uma carga que falhou e uma tentativa de novo"
    );
}

/// A falha atrasada de uma geração velha nunca sobrescreve a página
/// pronta mais nova — o guarda de geração vale para o aviso também.
#[gpui_kit::test]
async fn stale_failure_does_not_overwrite_ready(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A primeira resposta do álbum falha LENTA (404 com atraso — sem a
    // tentativa automática que o 429/5xx tem); a re-emissão (a última do
    // script) funciona na hora.
    server.on(
        "GET",
        "/v1/albums/8",
        ScriptedResponse::json(404, "{}").with_delay(Duration::from_millis(400)),
    );
    server.on(
        "GET",
        "/v1/albums/8",
        ScriptedResponse::json(200, &album_json(8, "Album Eight")),
    );
    server.on(
        "GET",
        "/v1/albums/8/tracks",
        ScriptedResponse::json(200, &tracks_json(0, 300)),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let route = Route::Album(model::AlbumId(8));
    // Primeira carga (geração 1, falha lenta)…
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    until(cx, Duration::from_secs(2), || {
        !gets_to(&server, "/v1/albums/8").is_empty()
    })
    .await;
    // …e a re-emissão enquanto carrega: geração 2 vence com o sucesso.
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => assert_eq!(album.album.title, "Album Eight"),
        other => panic!("a geração viva venceu: {other:?}"),
    });

    // A falha atrasada da geração 1 chega agora — e é descartada: a
    // página pronta segue pronta, sem aviso por cima.
    cx.executor().timer(Duration::from_millis(700)).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => assert_eq!(
            album.album.title, "Album Eight",
            "a falha atrasada não sobrescreveu a página pronta"
        ),
        other => panic!("a falha atrasada sobrescreveu a página: {other:?}"),
    });
    assert_eq!(
        gets_to(&server, "/v1/albums/8").len(),
        2,
        "uma carga lenta e uma re-emissão"
    );
}

/// Cada tipo de rota carrega a sua página: artista (herói + top tracks),
/// top tracks completas, mix (cabeçalho + faixas) e shelf (a página de
/// dados do "View all").
#[gpui_kit::test]
async fn each_route_kind_loads_its_page(cx: &mut TestAppContext) {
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
        ScriptedResponse::json(200, &tracks_json(0, 100)),
    );
    server.on(
        "GET",
        "/v1/mixes/mix-0001/items",
        ScriptedResponse::json(200, &wrapped_tracks_json(0, 100)),
    );
    server.on(
        "GET",
        "/v1/pages/mix",
        ScriptedResponse::json(200, MIX_HEADER),
    );
    server.on(
        "GET",
        "/v1/pages/data/aaaaaaaa-0000-4000-8000-000000000001",
        ScriptedResponse::json(200, SHELF_PAGE),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    // Artista: o herói e a primeira janela das top tracks.
    let artist = Route::Artist(model::ArtistId(5));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&artist, cx));
    wait_ready(cx, &pages, &artist).await;
    pages.read_with(cx, |pages, _| match pages.page(&artist) {
        Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) => {
            assert_eq!(data.artist.name, "Daft Punk");
            assert!(
                data.top_tracks.item_at(0).is_some(),
                "a primeira janela das top tracks chegou"
            );
        }
        other => panic!("a página do artista não ficou pronta: {other:?}"),
    });

    // Top tracks completas (a rota do "show all").
    let top = Route::ArtistTopTracks(model::ArtistId(5));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&top, cx));
    wait_ready(cx, &pages, &top).await;
    pages.read_with(cx, |pages, _| match pages.page(&top) {
        Some(Loadable::Ready {
            data: PageData::ArtistTopTracks(data),
            ..
        }) => {
            assert_eq!(data.artist.name, "Daft Punk");
            assert!(data.tracks.item_at(0).is_some());
        }
        other => panic!("a página de top tracks não ficou pronta: {other:?}"),
    });

    // Mix: o cabeçalho (`pages/mix`) e as faixas de `mix_items`.
    let mix = Route::Mix(model::MixId("mix-0001".into()));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&mix, cx));
    wait_ready(cx, &pages, &mix).await;
    pages.read_with(cx, |pages, _| match pages.page(&mix) {
        Some(Loadable::Ready {
            data: PageData::Mix(data),
            ..
        }) => {
            let mix = data.mix.as_ref().expect("o cabeçalho do mix chegou");
            assert_eq!(mix.title, "My Daily Discovery");
            assert!(data.tracks.item_at(0).is_some());
        }
        other => panic!("a página do mix não ficou pronta: {other:?}"),
    });

    // Shelf: a página de dados vira uma shelf de cards.
    let shelf = Route::Shelf {
        title: "Para você".into(),
        path: "pages/data/aaaaaaaa-0000-4000-8000-000000000001".into(),
    };
    pages.update(cx, |pages, cx| pages.ensure_loaded(&shelf, cx));
    wait_ready(cx, &pages, &shelf).await;
    pages.read_with(cx, |pages, _| match pages.page(&shelf) {
        Some(Loadable::Ready {
            data: PageData::Shelf(data),
            ..
        }) => {
            assert_eq!(data.shelves.len(), 1);
            assert_eq!(data.shelves[0].title.as_deref(), Some("Editor's picks"));
            assert_eq!(data.shelves[0].items.len(), 2);
        }
        other => panic!("a página da shelf não ficou pronta: {other:?}"),
    });
}

/// A Home offline mostra o cache da conta (Review Focus 5): o snapshot
/// pinta a página NA HORA, sem rede; a resposta viva que não vem (aqui,
/// 404 no feed e na página v1) não deixa a tela sem nada — e não há
/// refetch em cascata.
#[gpui_kit::test]
async fn home_cache_renders_offline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    // SÓ o usuário da sessão: os endpoints de Home não existem no
    // servidor — a resposta viva não vem.
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let (dir, dirs) = test_dirs();

    // O snapshot da conta 12345678, gravado na sessão anterior (o
    // envelope é o que o cache lê — gravado direto, sem runtime).
    let snapshot = HomeSnapshot {
        shelves: vec![shelf("Offline shelf")],
    };
    let path = AccountCache::home_dir(&dirs, "12345678");
    std::fs::create_dir_all(path.parent().expect("diretório do snapshot"))
        .expect("cria o diretório do cache");
    std::fs::write(
        &path,
        serde_json::to_vec(&Cache::new("12345678", snapshot.clone())).expect("serializa"),
    )
    .expect("grava o snapshot de Home");

    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, dirs, cx));

    pages.update(cx, |pages, cx| pages.ensure_loaded(&Route::Home, cx));
    // O snapshot é lido NO FUNDO (nada de disco na thread da UI): a
    // leitura pinta a Home — sem rede nenhuma. Se a resposta viva
    // chegar, vem por cima (mesma geração); se NÃO chegar (offline), é
    // isto que a tela mostra.
    until(cx, Duration::from_secs(3), || {
        pages.read_with(cx, |pages, _| {
            matches!(
                pages.page(&Route::Home),
                Some(Loadable::Ready {
                    data: PageData::Home(home),
                    ..
                }) if home.shelves == snapshot.shelves
            )
        })
    })
    .await;
    pages.read_with(cx, |pages, _| {
        assert!(
            pages.home_snapshot().is_some(),
            "o snapshot do disco ficou na memória"
        );
    });

    // A resposta viva foi tentada e falhou (404 no feed v2, 404 na
    // página v1) — o cache fica na tela.
    until(cx, Duration::from_secs(3), || {
        !gets_to(&server, "/v2/home/feed/static").is_empty()
    })
    .await;
    cx.executor().timer(Duration::from_millis(200)).await;
    pages.read_with(cx, |pages, _| match pages.page(&Route::Home) {
        Some(Loadable::Ready {
            data: PageData::Home(home),
            ..
        }) => assert_eq!(
            home.shelves, snapshot.shelves,
            "sem resposta viva, o cache fica na tela"
        ),
        other => panic!("a Home sumiu: {other:?}"),
    });
    // Uma tentativa só, sem cascata de recargas.
    assert_eq!(
        gets_to(&server, "/v2/home/feed/static").len(),
        1,
        "a resposta viva foi tentada uma vez"
    );
    drop(dir);
}

/// `artist_page_sections_render`: a página do artista carrega o
/// herói (artista, seguidores, bio) e as seções — a discografia pelos
/// TRÊS filtros que o v1 tem (`ALBUMS`, `EPSANDSINGLES` e `COMPILATIONS`;
/// o v1 NÃO tem `APPEARS_ON` e o `COMPILATIONS` é a lista "Appears On"),
/// os similares e os vídeos.
#[gpui_kit::test]
async fn artist_page_sections_render(cx: &mut TestAppContext) {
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
        ScriptedResponse::json(200, &tracks_json(0, 100)),
    );
    // A discografia: o servidor repete a última resposta para cada um
    // dos filtros — o que o teste confere é QUAIS filtros a página
    // pediu (os três do v1, cada um uma vez) e que os grupos da
    // discografia chegaram preenchidos.
    server.on(
        "GET",
        "/v1/artists/5/albums",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":10,"title":"Homework","artists":[{"id":5,"name":"Daft Punk"}]},{"id":11,"title":"Discovery","artists":[{"id":5,"name":"Daft Punk"}]}]}"#,
        ),
    );
    // Os seguidores (openapi `artists/{id}`, `numberOfFollowers`).
    server.on(
        "GET",
        "/openapi/artists/5",
        ScriptedResponse::json(
            200,
            r#"{"data":{"id":"5","type":"artists","attributes":{"name":"Daft Punk","numberOfFollowers":1951000}}}"#,
        ),
    );
    // A bio: a marcação do TIDAL vira texto corrido.
    server.on(
        "GET",
        "/v1/artists/5/bio",
        ScriptedResponse::json(
            200,
            r#"{"source":"TiVo","text":"Daft Punk is a French duo by [wimpLink artistId=\"8847\"]Thomas Bangalter[/wimpLink]."}"#,
        ),
    );
    // Os similares (JSON:API: `data` na ordem, `included` resolve).
    server.on(
        "GET",
        "/openapi/artists/5/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"77","type":"artists"}],"included":[{"id":"77","type":"artists","attributes":{"name":"Air"}}],"links":{"meta":{"total":1}}}"#,
        ),
    );
    // Os vídeos (sem botão de tocar — vídeo é F8).
    server.on(
        "GET",
        "/v1/artists/5/videos",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"id":9000001,"title":"Around the World (Video)","duration":245,"imageId":"dddd0001-0000-4000-8000-000000000001","artists":[{"id":5,"name":"Daft Punk"}]}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let artist = Route::Artist(model::ArtistId(5));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&artist, cx));
    wait_ready(cx, &pages, &artist).await;

    pages.read_with(cx, |pages, _| match pages.page(&artist) {
        Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) => {
            // O herói: artista, seguidores e bio (a marcação virou texto).
            assert_eq!(data.artist.name, "Daft Punk");
            assert_eq!(data.followers, Some(1_951_000), "os seguidores do herói");
            let bio = data.bio.as_deref().expect("a bio chegou");
            assert!(
                bio.contains("Thomas Bangalter"),
                "o rótulo do link veio: {bio}"
            );
            assert!(!bio.contains("wimpLink"), "sem marcação crua: {bio}");
            assert!(data.top_tracks.item_at(0).is_some());
            // A discografia: os três grupos preenchidos.
            assert_eq!(data.discography.albums.len(), 2, "os álbuns");
            assert_eq!(data.discography.ep_singles.len(), 2, "os EPs e singles");
            assert_eq!(data.discography.compilations.len(), 2, "as compilações");
            assert_eq!(data.discography.albums[0].title, "Homework");
            // Os similares e os vídeos.
            assert_eq!(data.similar.len(), 1);
            assert_eq!(data.similar[0].name, "Air");
            assert_eq!(data.videos.len(), 1);
            assert_eq!(data.videos[0].title, "Around the World (Video)");
        }
        other => panic!("a página do artista não ficou pronta: {other:?}"),
    });

    // Os TRÊS filtros do v1, cada um pedido uma vez — e nenhum
    // `APPEARS_ON` (não existe no v1; o `COMPILATIONS` é o "Appears On").
    assert_eq!(
        gets_with(&server, "/v1/artists/5/albums", "filter=ALBUMS").len(),
        1,
        "o filtro de álbuns"
    );
    assert_eq!(
        gets_with(&server, "/v1/artists/5/albums", "filter=EPSANDSINGLES").len(),
        1,
        "o filtro de EPs e singles"
    );
    assert_eq!(
        gets_with(&server, "/v1/artists/5/albums", "filter=COMPILATIONS").len(),
        1,
        "o filtro de compilações (o Appears On do v1)"
    );
    assert_eq!(
        gets_to(&server, "/v1/artists/5/albums").len(),
        3,
        "só os três filtros, sem quarto pedido"
    );
    assert!(
        !gets_to(&server, "/v1/artists/5/albums")
            .iter()
            .any(|path| path.contains("APPEARS_ON")),
        "o v1 não tem filtro APPEARS_ON"
    );
}

/// Os módulos da página do artista (`pages/artist`) que alimentam as
/// seções de tipo: ao vivo, coletâneas, aparece-em e playlists —
/// cada tipo no seu módulo (`ARTIST_*` no `more`).
fn artist_modules_json() -> String {
    let live = r#"{"type":"ALBUM_LIST","title":"Live albums","showMore":{"title":"View all","apiPath":"v2/artist/ARTIST_LIVE_ALBUMS/view-all?artistId=5&limit=50&offset=0"},"pagedList":{"limit":10,"offset":0,"totalNumberOfItems":1,"items":[{"id":20,"title":"Alive 2007","artists":[{"id":5,"name":"Daft Punk"}]}]}}"#;
    let compilations = r#"{"type":"ALBUM_LIST","title":"Compilations","showMore":{"title":"View all","apiPath":"v2/artist/ARTIST_COMPILATIONS/view-all?artistId=5&limit=50&offset=0"},"pagedList":{"limit":10,"offset":0,"totalNumberOfItems":1,"items":[{"id":21,"title":"Musique Vol. 1","artists":[{"id":5,"name":"Daft Punk"}]}]}}"#;
    let appears = r#"{"type":"ALBUM_LIST","title":"Appears on","showMore":{"title":"View all","apiPath":"v2/artist/ARTIST_APPEARS_ON/view-all?artistId=5&limit=50&offset=0"},"pagedList":{"limit":10,"offset":0,"totalNumberOfItems":1,"items":[{"id":22,"title":"Guest Mix","artists":[{"id":5,"name":"Daft Punk"}]}]}}"#;
    let playlists = r#"{"type":"PLAYLIST_LIST","title":"Playlists","pagedList":{"limit":10,"offset":0,"totalNumberOfItems":1,"items":[{"uuid":"aaaaaaaa-0000-4000-8000-000000000009","title":"Daft Essentials","squareImage":"cccc1111-2222-3333-4444-555566667780","numberOfTracks":30}]}}"#;
    format!(
        "{{\"rows\":[{{\"modules\":[{live}]}},{{\"modules\":[{compilations}]}},{{\"modules\":[{appears}]}},{{\"modules\":[{playlists}]}}]}}"
    )
}

/// Os stubs do núcleo da página do artista (herói, top tracks, os três
/// filtros do v1, seguidores, bio, similares e vídeos).
fn script_artist_core(server: &TestServer) {
    server.on(
        "GET",
        "/v1/artists/5",
        ScriptedResponse::json(200, r#"{"id":5,"name":"Daft Punk"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/5/toptracks",
        ScriptedResponse::json(200, &tracks_json(0, 100)),
    );
    server.on(
        "GET",
        "/v1/artists/5/albums",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":10,"title":"Homework","artists":[{"id":5,"name":"Daft Punk"}]},{"id":11,"title":"Discovery","artists":[{"id":5,"name":"Daft Punk"}]}]}"#,
        ),
    );
    server.on(
        "GET",
        "/openapi/artists/5",
        ScriptedResponse::json(
            200,
            r#"{"data":{"id":"5","type":"artists","attributes":{"name":"Daft Punk","numberOfFollowers":1951000}}}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/artists/5/bio",
        ScriptedResponse::json(
            200,
            r#"{"source":"TiVo","text":"Daft Punk is a French duo."}"#,
        ),
    );
    server.on(
        "GET",
        "/openapi/artists/5/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"77","type":"artists"}],"included":[{"id":"77","type":"artists","attributes":{"name":"Air"}}],"links":{"meta":{"total":1}}}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/artists/5/videos",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"id":9000001,"title":"Around the World (Video)","duration":245,"imageId":"dddd0001-0000-4000-8000-000000000001","artists":[{"id":5,"name":"Daft Punk"}]}]}"#,
        ),
    );
}

/// `artist_page_modules_feed_sections`: as playlists vêm dos módulos
/// da página do artista (`artist_page()`), e o ao vivo, as coletâneas e o
/// aparece-em saem cada um do seu módulo (`ARTIST_*` no `more`) — a seção
/// sem módulo some (lista vazia).
#[gpui_kit::test]
async fn artist_page_modules_feed_sections(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_artist_core(&server);
    server.on(
        "GET",
        "/v1/pages/artist",
        ScriptedResponse::json(200, &artist_modules_json()),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let artist = Route::Artist(model::ArtistId(5));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&artist, cx));
    wait_ready(cx, &pages, &artist).await;

    pages.read_with(cx, |pages, _| match pages.page(&artist) {
        Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) => {
            // As playlists dos módulos.
            assert_eq!(data.playlists.len(), 1, "as playlists dos módulos");
            assert_eq!(data.playlists[0].title, "Daft Essentials");
            // Cada tipo de lançamento no seu módulo.
            assert_eq!(data.live_albums.len(), 1, "o ao vivo do módulo");
            assert_eq!(data.live_albums[0].title, "Alive 2007");
            assert_eq!(data.module_compilations.len(), 1, "as coletâneas do módulo");
            assert_eq!(data.module_compilations[0].title, "Musique Vol. 1");
            assert_eq!(data.appears_on.len(), 1, "o aparece-em do módulo");
            assert_eq!(data.appears_on[0].title, "Guest Mix");
            // O núcleo do v1 segue intacto.
            assert_eq!(data.discography.albums.len(), 2);
            assert_eq!(data.similar.len(), 1);
            assert_eq!(data.videos.len(), 1);
        }
        other => panic!("a página do artista não ficou pronta: {other:?}"),
    });
}

/// Sem os módulos (o `pages/artist` falha), a página segue só com o v1:
/// sem playlists, sem ao vivo e sem coletâneas de módulo — e o aparece-em
/// cai para o grupo COMPILATIONS do v1 (o v1 não tem `APPEARS_ON`).
#[gpui_kit::test]
async fn artist_page_without_modules_falls_back(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_artist_core(&server);
    server.on("GET", "/v1/pages/artist", ScriptedResponse::json(404, "{}"));
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let artist = Route::Artist(model::ArtistId(5));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&artist, cx));
    wait_ready(cx, &pages, &artist).await;

    pages.read_with(cx, |pages, _| match pages.page(&artist) {
        Some(Loadable::Ready {
            data: PageData::Artist(data),
            ..
        }) => {
            assert!(data.playlists.is_empty(), "sem módulos, sem playlists");
            assert!(data.live_albums.is_empty(), "sem módulos, sem ao vivo");
            assert!(
                data.module_compilations.is_empty(),
                "sem módulos, sem coletâneas"
            );
            // O aparece-em cai para o COMPILATIONS do v1.
            assert_eq!(data.appears_on.len(), 2, "o aparece-em do v1");
            assert_eq!(data.appears_on[0].title, "Homework");
        }
        other => panic!("a página do artista não ficou pronta: {other:?}"),
    });
}

/// A página de uma seção do artista: cada variante renderiza os seus
/// itens, e o fim da grade pede a janela seguinte (álbuns e vídeos).
#[gpui_kit::test]
async fn artist_section_pages_paginate(cx: &mut TestAppContext) {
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
    // As seções paginadas respondem 150 itens (duas janelas); a mesma
    // resposta serve qualquer janela — o teste conta as requisições.
    server.on(
        "GET",
        "/v1/artists/5/albums",
        ScriptedResponse::json(200, &albums_json(0, 150)),
    );
    server.on(
        "GET",
        "/v1/artists/5/videos",
        ScriptedResponse::json(200, &videos_json(0, 120)),
    );
    server.on(
        "GET",
        "/openapi/artists/5/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"77","type":"artists"}],"included":[{"id":"77","type":"artists","attributes":{"name":"Air"}}],"links":{"meta":{"total":1}}}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/pages/artist",
        ScriptedResponse::json(200, &artist_modules_json()),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    // Álbuns: a primeira janela e o pedido da seguinte.
    let albums = Route::ArtistSection(model::ArtistId(5), ArtistSection::Albums);
    pages.update(cx, |pages, cx| pages.ensure_loaded(&albums, cx));
    wait_ready(cx, &pages, &albums).await;
    pages.read_with(cx, |pages, _| match pages.page(&albums) {
        Some(Loadable::Ready {
            data: PageData::ArtistSection(data),
            ..
        }) => {
            assert_eq!(data.artist.name, "Daft Punk");
            assert_eq!(data.section, ArtistSection::Albums);
            assert_eq!(data.albums.total(), 150);
            assert!(data.albums.item_at(0).is_some());
            assert!(data.albums.item_at(149).is_none(), "a segunda janela falta");
        }
        other => panic!("a seção de álbuns não ficou pronta: {other:?}"),
    });
    // O fim da grade pede a página seguinte (uma vez só).
    pages.update(cx, |pages, cx| {
        pages.request_window(&albums, 100, 100, cx);
        pages.request_window(&albums, 100, 100, cx);
    });
    cx.condition(&pages, |_pages, _| {
        gets_with(&server, "/v1/artists/5/albums", "offset=100").len() == 1
    })
    .await;

    // Vídeos: a mesma paginação.
    let videos = Route::ArtistSection(model::ArtistId(5), ArtistSection::Videos);
    pages.update(cx, |pages, cx| pages.ensure_loaded(&videos, cx));
    wait_ready(cx, &pages, &videos).await;
    pages.read_with(cx, |pages, _| match pages.page(&videos) {
        Some(Loadable::Ready {
            data: PageData::ArtistSection(data),
            ..
        }) => assert_eq!(data.videos.total(), 120, "os vídeos da seção"),
        other => panic!("a seção de vídeos não ficou pronta: {other:?}"),
    });
    pages.update(cx, |pages, cx| {
        pages.request_window(&videos, 100, 100, cx);
    });
    cx.condition(&pages, |_pages, _| {
        gets_with(&server, "/v1/artists/5/videos", "offset=100").len() == 1
    })
    .await;

    // As demais variantes renderizam de uma vez (módulos e similares).
    for section in [
        ArtistSection::SinglesEps,
        ArtistSection::Compilations,
        ArtistSection::LiveAlbums,
        ArtistSection::AppearsOn,
        ArtistSection::Playlists,
        ArtistSection::Related,
    ] {
        let route = Route::ArtistSection(model::ArtistId(5), section);
        pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
        wait_ready(cx, &pages, &route).await;
        pages.read_with(cx, |pages, _| {
            assert!(
                matches!(
                    pages.page(&route),
                    Some(Loadable::Ready {
                        data: PageData::ArtistSection(_),
                        ..
                    })
                ),
                "a seção {section:?} não renderiza"
            );
        });
    }
    // O ao vivo, as playlists e os similares vieram dos módulos.
    pages.read_with(cx, |pages, _| {
        match pages.page(&Route::ArtistSection(
            model::ArtistId(5),
            ArtistSection::Playlists,
        )) {
            Some(Loadable::Ready {
                data: PageData::ArtistSection(data),
                ..
            }) => assert_eq!(data.playlists.len(), 1, "as playlists da seção"),
            other => panic!("a seção de playlists não ficou pronta: {other:?}"),
        }
    });
}

/// Uma página de álbuns com `total` no envelope (a mesma resposta serve
/// qualquer janela — o teste conta as requisições).
fn albums_json(offset: u32, total: u32) -> String {
    let end = (offset + 100).min(total);
    let items: Vec<String> = (offset..end)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"Album {index}","artists":[{{"id":5,"name":"Daft Punk"}}]}}"#,
                10_000 + index
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
        items.join(",")
    )
}

/// Uma página de vídeos com `total` no envelope.
fn videos_json(offset: u32, total: u32) -> String {
    let end = (offset + 100).min(total);
    let items: Vec<String> = (offset..end)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"Video {index}","duration":245,"artists":[{{"id":5,"name":"Daft Punk"}}]}}"#,
                90_000 + index
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":{total},"items":[{}]}}"#,
        items.join(",")
    )
}

/// Uma página pronta tocada com o carimbo de uso dado (o relógio do LRU).
fn visit(
    pages: &mut HashMap<Route, Loadable<PageData>>,
    used: &mut HashMap<Route, u64>,
    route: &Route,
    stamp: u64,
) {
    pages.insert(
        route.clone(),
        Loadable::Ready {
            data: PageData::Home(HomeData {
                shelves: Vec::new(),
                editorial: None,
                uploads: None,
            }),
            generation: 1,
        },
    );
    used.insert(route.clone(), stamp);
}

/// Quantas páginas do tipo dado estão guardadas.
fn count(pages: &HashMap<Route, Loadable<PageData>>, of_kind: impl Fn(&Route) -> bool) -> usize {
    pages.keys().filter(|route| of_kind(route)).count()
}

/// O despejo LRU segue as capas do desktop do TIDAL — 12 playlists, 16
/// álbuns, 10 artistas, 8 mixes, 8 shelves — e é pelo USO, não pela
/// ordem de chegada (Review Focus: páginas vivas ficam).
#[test]
fn eviction_caps_hold() {
    let mut pages: HashMap<Route, Loadable<PageData>> = HashMap::new();
    let mut used: HashMap<Route, u64> = HashMap::new();

    let playlist = |i: u32| Route::Playlist(model::PlaylistId(format!("playlist-{i}")));
    let album = |i: u32| Route::Album(model::AlbumId(u64::from(i)));
    let artist = |i: u32| Route::Artist(model::ArtistId(u64::from(i)));
    let top = |i: u32| Route::ArtistTopTracks(model::ArtistId(u64::from(i)));
    let mix = |i: u32| Route::Mix(model::MixId(format!("mix-{i}")));
    let shelf = |i: u32| Route::Shelf {
        title: format!("Shelf {i}"),
        path: format!("pages/data/{i}"),
    };
    let is_playlist = |route: &Route| matches!(route, Route::Playlist(_));
    let is_album = |route: &Route| matches!(route, Route::Album(_));
    let is_artist_kind =
        |route: &Route| matches!(route, Route::Artist(_) | Route::ArtistTopTracks(_));
    let is_mix = |route: &Route| matches!(route, Route::Mix(_));
    let is_shelf = |route: &Route| matches!(route, Route::Shelf { .. });

    // 13 playlists tocadas em ordem: além da capa, a menos usada cai.
    for i in 0..13u32 {
        visit(&mut pages, &mut used, &playlist(i), u64::from(i));
    }
    let evicted = evict_over_cap(&mut pages, &mut used);
    assert_eq!(evicted, vec![playlist(0)], "a playlist menos usada caiu");
    assert_eq!(count(&pages, is_playlist), 12);
    assert!(!pages.contains_key(&playlist(0)));
    assert!(pages.contains_key(&playlist(12)));

    // 17 álbuns → 16.
    for i in 0..17u32 {
        visit(&mut pages, &mut used, &album(i), 100 + u64::from(i));
    }
    evict_over_cap(&mut pages, &mut used);
    assert_eq!(count(&pages, is_album), 16);
    assert!(!pages.contains_key(&album(0)));
    assert!(pages.contains_key(&album(16)));

    // Artistas: `Artist` e `ArtistTopTracks` contam no mesmo balde (11 → 10).
    for i in 0..6u32 {
        visit(&mut pages, &mut used, &artist(i), 200 + u64::from(i));
    }
    for i in 0..5u32 {
        visit(&mut pages, &mut used, &top(i), 300 + u64::from(i));
    }
    evict_over_cap(&mut pages, &mut used);
    assert_eq!(count(&pages, is_artist_kind), 10);
    assert!(
        !pages.contains_key(&artist(0)),
        "o artista menos usado caiu"
    );
    assert!(pages.contains_key(&top(4)));

    // 9 mixes → 8; 9 shelves → 8.
    for i in 0..9u32 {
        visit(&mut pages, &mut used, &mix(i), 400 + u64::from(i));
    }
    for i in 0..9u32 {
        visit(&mut pages, &mut used, &shelf(i), 500 + u64::from(i));
    }
    evict_over_cap(&mut pages, &mut used);
    assert_eq!(count(&pages, is_mix), 8);
    assert!(!pages.contains_key(&mix(0)));
    assert_eq!(count(&pages, is_shelf), 8);
    assert!(!pages.contains_key(&shelf(0)));

    // Home não tem capa: nunca cai.
    visit(&mut pages, &mut used, &Route::Home, 1);
    evict_over_cap(&mut pages, &mut used);
    assert!(pages.contains_key(&Route::Home));

    // Pelo USO, não pela ordem: tornar a usar a mais antiga muda quem
    // cai — a retocada sobrevive e a seguinte menos usada vai em vez dela.
    visit(&mut pages, &mut used, &playlist(1), 999);
    visit(&mut pages, &mut used, &playlist(13), 1000);
    let evicted = evict_over_cap(&mut pages, &mut used);
    assert_eq!(
        evicted,
        vec![playlist(2)],
        "a menos usada agora é a playlist 2"
    );
    assert!(pages.contains_key(&playlist(1)), "a retocada sobreviveu");
}

/// As shelves do rodapé do álbum, vindas de `pages/album`.
fn album_shelves_json() -> String {
    r#"{"rows":[{"modules":[
        {"type":"ALBUM_LIST","title":"More Albums","pagedList":{"items":[{"id":11,"title":"Onze","artists":[{"id":8847,"name":"Ana"}],"duration":100,"numberOfTracks":1}],"totalNumberOfItems":1}},
        {"type":"ARTIST_LIST","title":"Related Artists","pagedList":{"items":[{"id":8847,"name":"Ana"}],"totalNumberOfItems":1}}
    ]}]}"#
    .into()
}

/// As três faixas do álbum 21, com os ids que os créditos por faixa usam.
fn credit_tracks_json() -> String {
    let items: Vec<String> = [101u64, 102, 103]
        .iter()
        .enumerate()
        .map(|(index, id)| {
            format!(
                r#"{{"id":{id},"title":"Faixa {}","duration":200,"trackNumber":{},"volumeNumber":1,"artists":[{{"id":8847,"name":"Ana"}}],"album":{{"id":21,"title":"Vinte Um"}}}}"#,
                index + 1,
                index + 1,
            )
        })
        .collect();
    format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":3,"items":[{}]}}"#,
        items.join(",")
    )
}

/// Os créditos por faixa do álbum 21: três faixas com papéis.
fn album_items_credits_json() -> String {
    r#"{"limit":100,"offset":0,"totalNumberOfItems":3,"items":[
        {"type":"track","credits":[{"type":"Producer","contributors":[{"id":8847,"name":"Ana"}]}],"item":{"id":101,"title":"Faixa 1"}},
        {"type":"track","credits":[{"type":"Composer","contributors":[{"name":"Bo"}]}],"item":{"id":102,"title":"Faixa 2"}},
        {"type":"track","credits":[],"item":{"id":103,"title":"Faixa 3"}}
    ]}"#
    .into()
}

/// O álbum 21 com resenha, créditos gerais, por faixa e shelves.
fn script_credits_album(server: &TestServer, review: ScriptedResponse) {
    server.on(
        "GET",
        "/v1/albums/21",
        ScriptedResponse::json(200, &album_json(21, "Vinte Um")),
    );
    server.on(
        "GET",
        "/v1/albums/21/tracks",
        ScriptedResponse::json(200, &credit_tracks_json()),
    );
    server.on("GET", "/v1/albums/21/review", review);
    server.on(
        "GET",
        "/v1/albums/21/credits",
        ScriptedResponse::json(
            200,
            r#"[{"type":"Producer","contributors":[{"id":8847,"name":"Ana"}]}]"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/21/items/credits",
        ScriptedResponse::json(200, &album_items_credits_json()),
    );
    server.on(
        "GET",
        "/v1/pages/album",
        ScriptedResponse::json(200, &album_shelves_json()),
    );
}

/// O rodapé do álbum traz as shelves de `pages/album`.
#[gpui_kit::test]
async fn album_footer_shelves_come_from_album_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_album(&server, 1, "Album One");
    server.on(
        "GET",
        "/v1/pages/album",
        ScriptedResponse::json(200, &album_shelves_json()),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let route = Route::Album(model::AlbumId(1));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => {
            assert_eq!(album.shelves.len(), 2, "as duas shelves do rodapé");
            assert_eq!(
                album.shelves[0].title.as_deref(),
                Some("More Albums"),
                "o título do módulo"
            );
        }
        other => panic!("a página do álbum não carregou: {other:?}"),
    });
    assert_eq!(gets_to(&server, "/v1/pages/album").len(), 1);
}

/// A `album_page` que falha não derruba a página do álbum.
#[gpui_kit::test]
async fn album_page_error_keeps_album_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_album(&server, 1, "Album One");
    server.on("GET", "/v1/pages/album", ScriptedResponse::json(500, "{}"));
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let route = Route::Album(model::AlbumId(1));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::Album(album),
            ..
        }) => {
            assert_eq!(album.album.title, "Album One");
            assert!(album.shelves.is_empty(), "sem shelves, com a página viva");
        }
        other => panic!("o erro da album_page derrubou a página: {other:?}"),
    });
}

/// A página de créditos junta a resenha, os créditos gerais e um
/// card por faixa (três na fixture).
#[gpui_kit::test]
async fn album_credits_loads_review_and_track_cards(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_credits_album(
        &server,
        ScriptedResponse::json(200, r#"{"text":"Um disco diário.","source":"TiVo"}"#),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let route = Route::AlbumCredits(model::AlbumId(21));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::AlbumCredits(credits),
            ..
        }) => {
            assert_eq!(credits.album.title, "Vinte Um");
            assert_eq!(credits.review.as_deref(), Some("Um disco diário."));
            assert_eq!(credits.credits.len(), 1, "os créditos gerais");
            assert_eq!(credits.tracks.len(), 3, "as três faixas do disco");
            assert_eq!(credits.track_credits.len(), 3, "um card por faixa");
        }
        other => panic!("a página de créditos não carregou: {other:?}"),
    });
}

/// A resenha que falta (404) deixa a Info só com os créditos gerais.
#[gpui_kit::test]
async fn album_credits_review_404_keeps_general_credits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_credits_album(&server, ScriptedResponse::json(404, "{}"));
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));
    let route = Route::AlbumCredits(model::AlbumId(21));
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;
    pages.read_with(cx, |pages, _| match pages.page(&route) {
        Some(Loadable::Ready {
            data: PageData::AlbumCredits(credits),
            ..
        }) => {
            assert!(credits.review.is_none(), "sem resenha, sem seção dela");
            assert_eq!(credits.credits.len(), 1, "só os créditos gerais");
        }
        other => panic!("o 404 da resenha derrubou a página: {other:?}"),
    });
}

/// O "Show all" das top tracks completa em 300: além do teto, o
/// total é cortado e os itens fora dele caem; abaixo dele, nada muda.
#[test]
fn artist_top_tracks_window_stops_at_three_hundred() {
    use super::{ARTIST_TOP_TRACKS_CAP, cap_artist_top_tracks};
    assert_eq!(ARTIST_TOP_TRACKS_CAP, 300);
    let window = |offset: u32, len: usize, total: u32| model::Page {
        items: vec![0u8; len],
        offset,
        limit: 100,
        total,
        scanned: len as u32,
    };
    let capped = cap_artist_top_tracks(window(0, 100, 500), 0);
    assert_eq!((capped.total, capped.items.len()), (300, 100));
    let capped = cap_artist_top_tracks(window(200, 100, 500), 200);
    assert_eq!((capped.total, capped.items.len()), (300, 100));
    let capped = cap_artist_top_tracks(window(300, 50, 500), 300);
    assert_eq!((capped.total, capped.items.len()), (300, 0));
    let small = cap_artist_top_tracks(window(0, 42, 42), 0);
    assert_eq!((small.total, small.items.len()), (42, 42));
}

/// A variante de busca mora no `Box`: o enum carrega a maior página sem
/// pagar os 480 bytes dela em cada `PageData` guardado (`large_enum_variant`).
#[test]
fn search_variant_stays_boxed() {
    use super::SearchData;
    assert!(
        std::mem::size_of::<PageData>() < std::mem::size_of::<SearchData>(),
        "PageData {} deveria caber sem o SearchData {} inline",
        std::mem::size_of::<PageData>(),
        std::mem::size_of::<SearchData>(),
    );
}

/// As linhas `tidalgpui::perf` capturadas pelo registrador de teste: o
/// `log` aceita um registrador global por processo, então ele é instalado
/// uma vez e guarda tudo — cada teste filtra o que é seu.
static PERF_LINES: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();

/// O registrador de teste: só guarda o que mira `tidalgpui::perf`.
struct PerfCapture;

impl log::Log for PerfCapture {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == "tidalgpui::perf"
    }

    fn log(&self, record: &log::Record) {
        if record.target() == "tidalgpui::perf"
            && let Some(lines) = PERF_LINES.get()
        {
            lines
                .lock()
                .expect("linhas de perf")
                .push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

/// Instala o capturador (uma vez por processo) e limpa as linhas: cada
/// teste parte do zero (o `let _` evita o pânico quando outro teste já
/// instalou o registrador global).
fn install_perf_capture() {
    PERF_LINES.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let _ = log::set_boxed_logger(Box::new(PerfCapture));
    log::set_max_level(log::LevelFilter::Info);
    PERF_LINES
        .get()
        .expect("o capturador existe")
        .lock()
        .expect("limpa as linhas")
        .clear();
}

/// As linhas `tidalgpui::perf` capturadas até aqui.
fn perf_lines() -> Vec<String> {
    PERF_LINES
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .expect("lê as linhas")
        .clone()
}

/// A carga da página deixa linhas `tidalgpui::perf` com a rota, o estágio
/// e os milissegundos: o total no ponto de entrada de `load_page` e os
/// estágios (`header-join`, `artist-photo` no álbum, `home-tab` nas abas
/// da Home) — medir antes de otimizar.
#[gpui_kit::test]
async fn load_page_logs_elapsed_under_perf_target(cx: &mut TestAppContext) {
    install_perf_capture();
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    script_album(&server, 1, "Album One");
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(
            200,
            r#"{"page":{"cursor":null},"items":[{"type":"HORIZONTAL_LIST","title":"Live shelf","items":[{"type":"PLAYLIST","data":{"uuid":"bbbbbbbb-0000-4000-8000-000000000004","title":"Sample Pick","squareImage":"cccc1111-2222-3333-4444-555566667780","numberOfTracks":30,"duration":1800}}]}]}"#,
        ),
    );
    server.on("GET", "/v1/pages/home", ScriptedResponse::json(404, "{}"));
    server.on(
        "GET",
        "/v2/home/feed/editorial",
        ScriptedResponse::json(200, r#"{"page":{"cursor":null},"items":[]}"#),
    );
    let session = signed_in_session(cx, &server).await;
    let pages = cx.new(|cx| Pages::new(session, test_dirs().1, cx));

    let route = Route::Album(model::AlbumId(1));
    let key = super::log_key(&route);
    pages.update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    wait_ready(cx, &pages, &route).await;

    let lines = perf_lines();
    assert!(
        lines
            .iter()
            .any(|line| line.contains(&key) && line.contains("ms")),
        "a carga logou a rota com os ms em tidalgpui::perf: {lines:?}"
    );
    for stage in ["header-join", "artist-photo"] {
        assert!(
            lines
                .iter()
                .any(|line| line.contains(&key) && line.contains(stage)),
            "a carga do álbum logou o estágio {stage}: {lines:?}"
        );
    }

    // A aba Seleções loga a sua linha de estágio.
    let home = Route::Home;
    pages.update(cx, |pages, cx| pages.ensure_loaded(&home, cx));
    wait_ready(cx, &pages, &home).await;
    pages.update(cx, |pages, cx| {
        pages.ensure_home_tab(tidalgpui_tidal::pages::HomeFeed::Editorial, cx);
    });
    until(cx, std::time::Duration::from_secs(3), || {
        pages.read_with(cx, |pages, _| {
            matches!(
                pages.page(&home),
                Some(Loadable::Ready {
                    data: PageData::Home(home),
                    ..
                }) if home.editorial.is_some()
            )
        })
    })
    .await;
    let lines = perf_lines();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("home-tab") && line.contains("editorial")),
        "a aba Seleções logou a sua linha de estágio: {lines:?}"
    );
}
