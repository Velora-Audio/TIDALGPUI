//! Os cabeçalhos de página, o filtro, a ordem e os volumes: as regras puras
//! (filtro, ordem, títulos de volume) e os caminhos numa janela real da
//! shell — o Shuffle, o Refresh do More e a faixa tocando que sobrevive ao
//! filtro — contra o servidor HTTP local do `tidal`.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, AlbumRef, ArtistId, ArtistRef, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::pages::store::{Loadable, Pages};
use crate::player::{Player, PlayerState};
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server, until};
use crate::shell::Shell;
use crate::shell::pages::track_table::{
    Item, SortColumn, SortDir, TrackTable, build_items, matches_filter, next_sort,
};
use crate::shell::tests::{gated_player, open_shell, signed_in_session};

const IDS: &str = "/v1/users/12345678/favorites/ids";

fn track(id: u64, title: &str, artist: &str, album: &str, secs: u32, volume: u32) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: title.into(),
        version: None,
        duration_secs: secs,
        track_number: 1,
        volume_number: volume,
        explicit: false,
        ai: false,
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: artist.into(),
            picture: None,
        }],
        album: Some(AlbumRef {
            id: AlbumId(1),
            title: album.into(),
            cover: None,
        }),
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// Quatro faixas em dois volumes, de durações diferentes.
fn rows() -> Vec<(usize, model::Track)> {
    vec![
        track(71, "Alpha", "Ana", "Primeiro", 300, 1),
        track(72, "Bravo", "Beto", "Primeiro", 100, 1),
        track(73, "Charlie", "Ana", "Segundo", 200, 2),
        track(74, "Delta", "Caio", "Segundo", 50, 2),
    ]
    .into_iter()
    .enumerate()
    .collect()
}

fn sources(items: &[Item]) -> Vec<usize> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Track { source, .. } => Some(*source),
            Item::Heading(_) => None,
        })
        .collect()
}

/// O filtro casa título, artista e álbum, sem distinguir caixa.
#[test]
fn filter_matches_title_artist_album() {
    let all = rows();
    let matching = |needle: &str| -> Vec<usize> {
        let items = build_items(all.clone(), needle, None, false).expect("filtro ativo");
        sources(&items)
    };
    assert_eq!(matching("brav"), vec![1], "título");
    assert_eq!(matching("ANA"), vec![0, 2], "artista, sem caixa");
    assert_eq!(matching("segundo"), vec![2, 3], "álbum");
    assert!(matching("zzz").is_empty(), "nada casa");
    assert!(matches_filter(&all[0].1, ""), "vazio casa tudo");
    // Os espaços das pontas não contam e a numeração é da vista.
    let items = build_items(all, "  ana ", None, false).unwrap();
    assert_eq!(
        items,
        vec![
            Item::Track {
                source: 0,
                number: 1
            },
            Item::Track {
                source: 2,
                number: 2
            },
        ]
    );
}

/// Dois volumes viram dois títulos, cada um com a numeração própria; uma
/// ordem ativa ou um álbum de um volume só não os mostram.
#[test]
fn disc_headings_split_multi_disc() {
    let items = build_items(rows(), "", None, true).expect("dois volumes");
    assert_eq!(
        items,
        vec![
            Item::Heading(1),
            Item::Track {
                source: 0,
                number: 1
            },
            Item::Track {
                source: 1,
                number: 2
            },
            Item::Heading(2),
            Item::Track {
                source: 2,
                number: 1
            },
            Item::Track {
                source: 3,
                number: 2
            },
        ]
    );
    let sorted = build_items(rows(), "", Some((SortColumn::Title, SortDir::Asc)), true).unwrap();
    assert!(
        sorted.iter().all(|item| matches!(item, Item::Track { .. })),
        "ordenado não tem títulos de volume"
    );
    let single: Vec<_> = rows()
        .into_iter()
        .map(|(index, mut track)| {
            track.volume_number = 1;
            (index, track)
        })
        .collect();
    assert_eq!(build_items(single, "", None, true), None, "um volume só");
    assert_eq!(
        build_items(rows(), "", None, false),
        None,
        "álbum incompleto não divide"
    );
}

struct Harness {
    /// O servidor vive até o fim do teste.
    server: TestServer,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    player: Entity<Player>,
    /// O stream preso do player: cai com o teste.
    _gate: std::sync::mpsc::Sender<()>,
}

fn bts_playbackinfo(id: u64) -> String {
    let manifest = format!(
        r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["https://cdn-teste/{id}.mp4?token=t"]}}"#
    );
    let escaped = manifest.replace('"', "\\\"");
    format!(
        r#"{{"trackId":{id},"assetPresentation":"FULL","audioQuality":"HIGH","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
    )
}

fn album_script(server: &TestServer) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/albums/7",
        ScriptedResponse::json(
            200,
            r#"{"id":7,"title":"Dois Discos","artists":[{"id":8847,"name":"Ana"}],"numberOfTracks":4,"duration":650,"audioQuality":"HI_RES_LOSSLESS"}"#,
        ),
    );
    let item = |id: u64, title: &str, secs: u32, volume: u32| {
        format!(
            r#"{{"id":{id},"title":"{title}","duration":{secs},"volumeNumber":{volume},"trackNumber":1,"allowStreaming":{},"artists":[{{"id":8847,"name":"Ana"}}],"album":{{"id":7,"title":"Dois Discos"}}}}"#,
            // "Alpha" é indisponível: fica fora do play das vistas.
            id != 71
        )
    };
    let items = [
        item(71, "Alpha", 300, 1),
        item(72, "Bravo", 100, 1),
        item(73, "Charlie", 200, 2),
        item(74, "Delta", 50, 2),
    ]
    .join(",");
    server.on(
        "GET",
        "/v1/albums/7/tracks",
        ScriptedResponse::json(
            200,
            &format!(r#"{{"limit":100,"offset":0,"totalNumberOfItems":4,"items":[{items}]}}"#),
        ),
    );
    server.on(
        "GET",
        "/v1/albums/7/review",
        ScriptedResponse::json(404, "{}"),
    );
    server.on(
        "GET",
        "/v1/albums/7/credits",
        ScriptedResponse::json(200, "[]"),
    );
    for (id, title, secs, volume) in [
        (71, "Alpha", 300, 1),
        (72, "Bravo", 100, 1),
        (73, "Charlie", 200, 2),
        (74, "Delta", 50, 2),
    ] {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &item(id, title, secs, volume)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(200, &bts_playbackinfo(id)),
        );
    }
}

/// A shell logada na página do álbum de dois volumes, com as linhas prontas.
async fn on_album_page(cx: &mut TestAppContext) -> Harness {
    on_album_page_from(cx, local_server()).await
}

/// O mesmo, num servidor que já tem respostas próprias (servidas primeiro).
async fn on_album_page_from(cx: &mut TestAppContext, server: TestServer) -> Harness {
    cx.executor().allow_parking();
    album_script(&server);
    let session = signed_in_session(cx, &server).await;
    let (player, gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Album(AlbumId(7)), cx));
    for _ in 0..500 {
        cx.run_until_parked();
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("album-row-1").is_some()
            })
            .unwrap();
        if found {
            return Harness {
                server,
                window,
                shell,
                player,
                _gate: gate,
            };
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("a tabela do álbum não apareceu");
}

fn table(cx: &mut TestAppContext, app: &Harness) -> Entity<TrackTable> {
    let view = app
        .shell
        .read_with(cx, |shell, _| shell.album_view().clone());
    view.read_with(cx, |view, _| view.table().clone())
}

fn titles(cx: &mut TestAppContext, table: &Entity<TrackTable>) -> Vec<String> {
    table.read_with(cx, |table, cx| {
        table
            .displayed_tracks(cx)
            .into_iter()
            .map(|track| track.title)
            .collect()
    })
}

fn render(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id.to_string()).is_some()
    })
    .unwrap()
}

/// Espera o elemento aparecer (sinal de conclusão, não relógio): a página
/// pode ainda estar em `Loading` quando a fileira de ações já existe (a
/// rádio mostra `radio-actions` antes de `Ready`), e a barra fixa só
/// existe em `Ready` — o `assert!(visible(...))` imediato após a rolagem
/// perdia 1/20 sob carga (`sticky_bar_on_radio_page`).
async fn wait_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    for _ in 0..500 {
        cx.run_until_parked();
        if visible(cx, window, id) {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o elemento {id} não apareceu na janela");
}

/// O player carrega ou toca a faixa `id`.
fn on_track(player: &Player, id: u64) -> bool {
    matches!(
        player.state(),
        PlayerState::Loading { id: now } | PlayerState::Playing { id: now, .. } if now.0 == id
    )
}

fn album_gets(server: &TestServer) -> usize {
    server
        .requests()
        .into_iter()
        .filter(|request| {
            request.method == "GET" && request.path.split('?').next() == Some("/v1/albums/7")
        })
        .count()
}

/// O álbum de dois volumes mostra os dois títulos na janela.
/// O cabeçalho do álbum traz Shuffle, coração, Share e More ao lado do Play.
#[gpui_kit::test]
async fn header_has_shuffle_like_share_more(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    for id in [
        "album-play",
        "album-shuffle",
        "album-like",
        "album-share",
        "album-more",
    ] {
        assert!(visible(cx, app.window, id), "falta {id}");
    }
}

/// O selo do herói mostra a qualidade que o catálogo resolveu para o álbum
/// (MAX), não a pedida nos ajustes (Lossless por padrão): ele fecha a
/// última meta do herói.
#[gpui_kit::test]
async fn quality_badge_shows_actual_quality(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    render(cx, app.window);
    let label = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find("album-hero-badge")
                .and_then(|found| found.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(label.as_deref(), Some("MAX"));
}

#[gpui_kit::test]
async fn album_page_shows_volume_headings(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    render(cx, app.window);
    assert!(visible(cx, app.window, "album-volume-1"));
    assert!(visible(cx, app.window, "album-volume-2"));
}

/// Clicar no cabeçalho Time ordena ascendente, de novo descendente, e uma
/// terceira vez volta à ordem da lista (e aos títulos de volume).
#[gpui_kit::test]
async fn sort_by_duration_toggles_direction(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    let table = table(cx, &app);
    let click = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-sort-duration", cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    click(cx);
    assert_eq!(
        titles(cx, &table),
        ["Delta", "Bravo", "Charlie", "Alpha"],
        "ascendente"
    );
    assert_eq!(
        table.read_with(cx, |table, _| table.sort()),
        Some((SortColumn::Duration, SortDir::Asc))
    );
    click(cx);
    assert_eq!(
        titles(cx, &table),
        ["Alpha", "Charlie", "Bravo", "Delta"],
        "descendente"
    );
    click(cx);
    assert_eq!(
        titles(cx, &table),
        ["Alpha", "Bravo", "Charlie", "Delta"],
        "a ordem da lista"
    );
    assert_eq!(table.read_with(cx, |table, _| table.sort()), None);
    // A regra pura: outra coluna recomeça ascendente.
    assert_eq!(
        next_sort(
            Some((SortColumn::Duration, SortDir::Desc)),
            SortColumn::Title
        ),
        Some((SortColumn::Title, SortDir::Asc))
    );
}

/// Shuffle liga o modo aleatório do player e toca o contexto do álbum.
#[gpui_kit::test]
async fn shuffle_button_plays_context_shuffled(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    assert!(!app.player.read_with(cx, |player, _| player.shuffle()));
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-shuffle", cx);
    })
    .unwrap();
    cx.run_until_parked();
    until(cx, Duration::from_secs(10), || {
        app.player.read_with(cx, |player, _| {
            player.shuffle()
                && matches!(
                    player.state(),
                    PlayerState::Loading { .. } | PlayerState::Playing { .. }
                )
        })
    })
    .await;
}

/// More → Refresh relê a página UMA vez, e a página fica pronta.
#[gpui_kit::test]
async fn refresh_reloads_page_once(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    assert_eq!(album_gets(&app.server), 1, "a abertura leu a página");
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let label = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .within("popup-menu")
                .try_find(0usize)
                .and_then(|item| item.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(label.as_deref(), Some("Refresh"));
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").click(0usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    until(cx, Duration::from_secs(3), || album_gets(&app.server) >= 2).await;
    cx.executor().timer(Duration::from_millis(200)).await;
    cx.run_until_parked();
    assert_eq!(album_gets(&app.server), 2, "uma releitura só");
    let pages: Entity<Pages> = app.shell.read_with(cx, |shell, _| shell.pages().clone());
    pages.read_with(cx, |pages, _| {
        assert!(matches!(
            pages.page(&Route::Album(AlbumId(7))),
            Some(Loadable::Ready { .. })
        ));
    });
}

/// A faixa tocando continua marcada quando o filtro a mantém na vista, e
/// o play da vista toca na ordem exibida.
#[gpui_kit::test]
async fn playing_row_survives_filter(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    let table = table(cx, &app);
    // Toca "Charlie" (linha 4: título do volume 1, 2 faixas, título do 2).
    table.update(cx, |table, cx| table.play_from(4, cx));
    until(cx, Duration::from_secs(10), || {
        app.player.read_with(cx, |player, _| on_track(player, 73))
    })
    .await;
    render(cx, app.window);
    assert!(visible(cx, app.window, "album-row-4-playing"));
    // Um filtro que exclui os vizinhos mas mantém a tocando.
    table.update(cx, |table, cx| table.set_filter("charl", cx));
    render(cx, app.window);
    assert_eq!(titles(cx, &table), ["Charlie"]);
    assert_eq!(
        table.read_with(cx, |table, cx| table.playing_row(cx)),
        Some(0)
    );
    assert!(visible(cx, app.window, "album-row-0-playing"));
    // Um filtro que a exclui tira a marca; limpar o filtro a devolve.
    table.update(cx, |table, cx| table.set_filter("delta", cx));
    assert_eq!(table.read_with(cx, |table, cx| table.playing_row(cx)), None);
    table.update(cx, |table, cx| table.set_filter("", cx));
    render(cx, app.window);
    assert!(visible(cx, app.window, "album-row-4-playing"));
    // Filtrada, a linha clicada toca na ordem exibida: "ana" casa as
    // quatro; ordenadas por duração desc (Alpha, Charlie, Bravo, Delta) a
    // linha 2 é "Bravo". "Alpha" está indisponível e fica fora do pedido:
    // Bravo é o 2º tocável, não o 3º.
    assert!(
        table.read_with(cx, |table, cx| table.can_play(cx)),
        "a vista toda tem faixa tocável"
    );
    table.update(cx, |table, cx| {
        table.set_filter("ana", cx);
        table.sort_by(SortColumn::Duration, cx);
        table.sort_by(SortColumn::Duration, cx);
        table.play_from(2, cx);
    });
    until(cx, Duration::from_secs(10), || {
        app.player.read_with(cx, |player, _| on_track(player, 72))
    })
    .await;
}

/// O More do cabeçalho de um álbum: o Refresh e, abaixo dele, o MESMO menu
/// do card do álbum.
#[gpui_kit::test]
async fn header_more_shows_item_menu(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let labels = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            (0..40)
                .filter_map(|index| menu.try_find(index))
                .filter_map(|item| item.label().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        labels,
        [
            "Refresh",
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
    // O Share do menu abre a folha de compartilhar.
    let share = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            let menu = window.within("popup-menu");
            (0..40).find(|index| {
                menu.try_find(*index)
                    .and_then(|item| item.label().map(str::to_string))
                    .as_deref()
                    == Some("Share")
            })
        })
        .unwrap()
        .expect("Share no menu");
    cx.update_window(app.window, |_, window, cx| {
        window.within("popup-menu").click(share, cx);
    })
    .unwrap();
    cx.run_until_parked();
    render(cx, app.window);
    assert!(
        visible(cx, app.window, "share-sheet"),
        "o Share do menu abre a folha de compartilhar"
    );
}

/// A barra fixa nasce quando o cabeçalho sai da vista (e some ao voltar):
/// traz o título e os mesmos controles — o Play dela toca a vista, como o
/// do cabeçalho.
#[gpui_kit::test]
async fn sticky_bar_appears_after_header_scrolls(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    // Uma janela baixa: a página das quatro faixas passa a ter o que rolar
    // (o GPUI limita o offset ao que transborda).
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(300.)),
    );
    render(cx, app.window);
    assert!(
        !visible(cx, app.window, "sticky-bar"),
        "no topo o cabeçalho está à vista"
    );
    assert!(visible(cx, app.window, "album-play"));

    let route = Route::Album(AlbumId(7));
    let scroll = |cx: &mut TestAppContext, offset: f32| {
        app.shell.update(cx, |shell, cx| {
            shell
                .scroll_handle_for_test(&route)
                .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-offset)));
            cx.notify();
        });
        render(cx, app.window);
    };
    // Um pouco de rolagem: o cabeçalho ainda aparece em parte.
    scroll(cx, 100.0);
    assert!(!visible(cx, app.window, "sticky-bar"));
    // Além do cabeçalho: a barra fixa entra.
    scroll(cx, 600.0);
    assert!(visible(cx, app.window, "sticky-bar"));
    let title = cx
        .update_window(app.window, |_, window, _| {
            window
                .try_find("sticky-title")
                .and_then(|title| title.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(title.as_deref(), Some("Dois Discos"));
    for id in [
        "album-sticky-play",
        "album-sticky-shuffle",
        "album-sticky-like",
        "album-sticky-more",
    ] {
        assert!(visible(cx, app.window, id), "falta {id}");
    }
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-sticky-play", cx);
    })
    .unwrap();
    cx.run_until_parked();
    until(cx, Duration::from_secs(10), || {
        app.player.read_with(cx, |player, _| {
            matches!(
                player.state(),
                PlayerState::Loading { .. } | PlayerState::Playing { .. }
            )
        })
    })
    .await;
    // De volta ao topo, a barra sai.
    scroll(cx, 0.0);
    assert!(!visible(cx, app.window, "sticky-bar"));
}

/// A T18: depois de rolar, a barra fixa do álbum mostra a capa (64) com
/// o título — e mede 88 de altura.
#[gpui_kit::test]
async fn sticky_bar_shows_cover_after_scrolling(cx: &mut TestAppContext) {
    use crate::shell::pages::header::STICKY_HEIGHT;
    assert_eq!(STICKY_HEIGHT, 88.0, "a altura da barra fixa");
    let app = on_album_page(cx).await;
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(300.)),
    );
    render(cx, app.window);
    assert!(
        !visible(cx, app.window, "sticky-bar"),
        "no topo o cabeçalho está à vista"
    );
    let route = Route::Album(AlbumId(7));
    app.shell.update(cx, |shell, cx| {
        shell
            .scroll_handle_for_test(&route)
            .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-600.)));
        cx.notify();
    });
    render(cx, app.window);
    wait_visible(cx, app.window, "sticky-bar").await;
    assert!(
        visible(cx, app.window, "sticky-cover"),
        "a capa da barra fixa"
    );
    let height = cx
        .update_window(app.window, |_, window, _| {
            window
                .try_find("sticky-bar")
                .map(|bar| f32::from(bar.bounds().size.height))
        })
        .unwrap();
    assert!(
        height.is_some_and(|height| (height - 88.0).abs() < 1.0),
        "a barra mede 88, mediu {height:?}"
    );
}

/// A T17: o rodapé do álbum traz a data por extenso e as shelves de
/// `pages/album` — e a data longa do herói dos créditos sai dela.
#[gpui_kit::test]
async fn album_footer_shows_long_date_and_shelves(cx: &mut TestAppContext) {
    use crate::shell::pages::album::long_date;
    assert_eq!(long_date("2026-02-05"), "February 5, 2026");
    assert_eq!(long_date("2026-02"), "2026-02", "sem dia, a data crua");

    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/albums/22",
        ScriptedResponse::json(
            200,
            r#"{"id":22,"title":"Vinte e Dois","artists":[{"id":8847,"name":"Ana"}],"numberOfTracks":3,"duration":600,"releaseDate":"2026-02-05","copyright":"(P) 2026 Daft Life"}"#,
        ),
    );
    let items = [101u64, 102, 103]
        .iter()
        .enumerate()
        .map(|(index, id)| {
            format!(
                r#"{{"id":{id},"title":"Faixa {}","duration":200,"trackNumber":{},"allowStreaming":true,"artists":[{{"id":8847,"name":"Ana"}}]}}"#,
                index + 1,
                index + 1,
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    server.on(
        "GET",
        "/v1/albums/22/tracks",
        ScriptedResponse::json(
            200,
            &format!(r#"{{"limit":100,"offset":0,"totalNumberOfItems":3,"items":[{items}]}}"#),
        ),
    );
    server.on(
        "GET",
        "/v1/pages/album",
        ScriptedResponse::json(
            200,
            r#"{"rows":[{"modules":[
                {"type":"ALBUM_LIST","title":"More Albums","pagedList":{"items":[{"id":11,"title":"Onze","artists":[{"id":8847,"name":"Ana"}],"duration":100,"numberOfTracks":1}],"totalNumberOfItems":1}}
            ]}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (player, gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Album(AlbumId(22)), cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if visible(cx, window, "album-shelf-0-more-albums") {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    for id in ["album-footer", "album-footer-date"] {
        assert!(visible(cx, window, id), "falta {id}");
    }
    drop(gate);
}

/// A faixa `id` do álbum 8, como a API a entrega.
fn long_track(id: u64) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":100,"allowStreaming":true,"artists":[{{"id":8847,"name":"Ana"}}],"album":{{"id":8,"title":"Longo"}}}}"#
    )
}

/// O Play da página toca o álbum inteiro, mesmo sem rolar até as janelas
/// seguintes.
#[gpui_kit::test]
async fn page_play_feeds_unscrolled_pages(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/albums/8",
        ScriptedResponse::json(
            200,
            r#"{"id":8,"title":"Longo","artists":[{"id":8847,"name":"Ana"}],"numberOfTracks":250,"duration":25000}"#,
        ),
    );
    for (offset, ids) in [(0, 1..=100u64), (100, 101..=200), (200, 201..=250)] {
        let items = ids.map(long_track).collect::<Vec<_>>().join(",");
        server.on(
            "GET",
            "/v1/albums/8/tracks",
            ScriptedResponse::json(
                200,
                &format!(
                    r#"{{"limit":100,"offset":{offset},"totalNumberOfItems":250,"items":[{items}]}}"#
                ),
            ),
        );
    }
    for id in 1..=250u64 {
        server.on(
            "GET",
            &format!("/v1/tracks/{id}"),
            ScriptedResponse::json(200, &long_track(id)),
        );
        server.on(
            "GET",
            &format!("/v1/tracks/{id}/playbackinfopostpaywall"),
            ScriptedResponse::json(200, &bts_playbackinfo(id)),
        );
    }
    let session = signed_in_session(cx, &server).await;
    let (player, _gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Album(AlbumId(8)), cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if visible(cx, window, "album-row-1") {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    let view = shell.read_with(cx, |shell, _| shell.album_view().clone());
    let table = view.read_with(cx, |view, _| view.table().clone());
    table.update(cx, |table, cx| table.play_all(cx));
    // Sair da página não corta o que falta.
    router.update(cx, |router, cx| router.open(Route::Home, cx));
    // O retrato exato do motor: a ordem de tocar inteira.
    let queued =
        |cx: &mut TestAppContext| player.read_with(cx, |player, _| player.snapshot().order.len());
    for _ in 0..1500 {
        cx.run_until_parked();
        if queued(cx) == 250 {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    for _ in 0..30 {
        cx.run_until_parked();
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert_eq!(queued(cx), 250);
}

/// O primeiro clique em `#` inverte a lista, o segundo volta à ordem dela, e
/// de outra ordem `#` também volta.
#[gpui_kit::test]
async fn hash_header_first_click_reverses(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    let table = table(cx, &app);
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let list = ["Alpha", "Bravo", "Charlie", "Delta"];
    click(cx, "album-sort-index");
    assert_eq!(titles(cx, &table), ["Delta", "Charlie", "Bravo", "Alpha"]);
    click(cx, "album-sort-index");
    assert_eq!(titles(cx, &table), list);
    click(cx, "album-sort-duration");
    assert_ne!(titles(cx, &table), list);
    click(cx, "album-sort-index");
    assert_eq!(titles(cx, &table), list);
    // A página de álbum não tem coluna de álbum.
    assert!(!visible(cx, app.window, "album-sort-album"));
}

/// Rola a página da rota até `offset` e redesenha.
fn scroll_page(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    shell: &Entity<Shell>,
    route: &Route,
    offset: f32,
) {
    render(cx, window);
    shell.update(cx, |shell, cx| {
        shell
            .scroll_handle_for_test(route)
            .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-offset)));
        cx.notify();
    });
    render(cx, window);
}

/// A borda de cima e a de baixo do elemento.
fn edges(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> (f32, f32) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find(id).bounds();
        (f32::from(bounds.top()), f32::from(bounds.bottom()))
    })
    .unwrap()
}

/// A barra fixa entra quando o fim MEDIDO do cabeçalho some sob o
/// overlay da barra superior: o limiar é o cabeçalho medido menos a
/// altura do overlay.
#[gpui_kit::test]
async fn sticky_bar_follows_measured_header(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(300.)),
    );
    render(cx, app.window);
    let (top, _) = edges(cx, app.window, "page-column");
    let (_, bottom) = edges(cx, app.window, "album-actions");
    let header = bottom - top;
    // Online, o overlay é só a barra superior.
    let threshold = header - crate::theme::tokens::layout::HEADER_HEIGHT;
    let route = Route::Album(AlbumId(7));
    scroll_page(cx, app.window, &app.shell, &route, threshold - 3.0);
    assert!(
        !visible(cx, app.window, "sticky-bar"),
        "as ações ainda aparecem sob o overlay ({header})"
    );
    scroll_page(cx, app.window, &app.shell, &route, threshold + 3.0);
    assert!(
        visible(cx, app.window, "sticky-bar"),
        "o cabeçalho sumiu sob o overlay ({header})"
    );
}

/// A shell logada numa página do artista 8847 (a dele ou a rádio), numa
/// janela baixa, com `ready` já visível.
async fn on_artist_route(cx: &mut TestAppContext, route: Route, ready: &str) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(200, r#"{"id":8847,"name":"Ana"}"#),
    );
    let bio = "Uma história comprida. ".repeat(60);
    server.on(
        "GET",
        "/v1/artists/8847/bio",
        ScriptedResponse::json(200, &format!(r#"{{"text":"{bio}"}}"#)),
    );
    let tracks = (1..=6).map(long_track).collect::<Vec<_>>().join(",");
    let page = format!(r#"{{"limit":100,"offset":0,"totalNumberOfItems":6,"items":[{tracks}]}}"#);
    server.on(
        "GET",
        "/v1/artists/8847/toptracks",
        ScriptedResponse::json(200, &page),
    );
    server.on(
        "GET",
        "/v1/artists/8847/radio",
        ScriptedResponse::json(200, &page),
    );
    // O similar (JSON:API): a aba Sobre mostra o "Fãs também curtem".
    server.on(
        "GET",
        "/openapi/artists/8847/relationships/similarArtists",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"77","type":"artists"}],"included":[{"id":"77","type":"artists","attributes":{"name":"Air"}}],"links":{"meta":{"total":1}}}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (player, gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(300.)),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(route, cx));
    for _ in 0..500 {
        cx.run_until_parked();
        if visible(cx, window, ready) {
            // A rádio mostra `radio-actions` ainda em `Loading` (sem a
            // barra fixa, que só existe em `Ready`): só volta com as
            // fileiras na tela, o sinal de página pronta.
            if ready == "radio-actions" && !visible(cx, window, "radio-row-0") {
                cx.executor().timer(Duration::from_millis(10)).await;
                continue;
            }
            return Harness {
                server,
                window,
                shell,
                player,
                _gate: gate,
            };
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("{ready} não apareceu");
}

/// As páginas de artista e de rádio têm a barra fixa, com as ações delas.
#[gpui_kit::test]
async fn sticky_bar_on_artist_page(cx: &mut TestAppContext) {
    let route = Route::Artist(ArtistId(8847));
    let app = on_artist_route(cx, route.clone(), "artist-actions").await;
    scroll_page(cx, app.window, &app.shell, &route, 0.0);
    assert!(!visible(cx, app.window, "sticky-bar"));
    scroll_page(cx, app.window, &app.shell, &route, 600.0);
    wait_visible(cx, app.window, "sticky-bar").await;
    // A T21: os mesmos 4 redondos do cabeçalho (o Aleatório e o Rádio
    // moram no Mais).
    for id in [
        "artist-sticky-play",
        "artist-sticky-follow",
        "artist-sticky-share",
        "artist-sticky-more",
    ] {
        assert!(visible(cx, app.window, id), "falta {id}");
    }
}

/// A seção de top tracks tem exato 5 linhas com capa: a 6ª faixa
/// da fixture não vira linha, e a linha não tem o número (a capa toca).
#[gpui_kit::test]
async fn artist_top_tracks_section_shows_five_with_covers(cx: &mut TestAppContext) {
    let route = Route::Artist(ArtistId(8847));
    let app = on_artist_route(cx, route, "artist-actions").await;
    wait_visible(cx, app.window, "artist-top-row-4").await;
    assert!(
        !visible(cx, app.window, "artist-top-row-5"),
        "a 6ª faixa não vira linha"
    );
    assert!(
        !visible(cx, app.window, "artist-top-row-0-play"),
        "com capa, sem número"
    );
}

/// O Aleatório do artista mora no Mais: abrindo o menu, o Shuffle
/// está lá (o Rádio já morava nele).
#[gpui_kit::test]
async fn artist_more_menu_holds_shuffle(cx: &mut TestAppContext) {
    let route = Route::Artist(ArtistId(8847));
    let app = on_artist_route(cx, route, "artist-actions").await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let found = (0..40).any(|index| {
            window
                .within("popup-menu")
                .try_find(index)
                .is_some_and(|item| item.label() == Some("Shuffle"))
        });
        assert!(found, "o Mais tem o Aleatório");
    })
    .unwrap();
}

#[gpui_kit::test]
async fn sticky_bar_on_radio_page(cx: &mut TestAppContext) {
    let route = Route::Radio(crate::router::RadioSeed::Artist(ArtistId(8847)));
    let app = on_artist_route(cx, route.clone(), "radio-actions").await;
    scroll_page(cx, app.window, &app.shell, &route, 0.0);
    assert!(!visible(cx, app.window, "sticky-bar"));
    scroll_page(cx, app.window, &app.shell, &route, 600.0);
    wait_visible(cx, app.window, "sticky-bar").await;
    for id in ["radio-sticky-play", "radio-sticky-save"] {
        assert!(visible(cx, app.window, id), "falta {id}");
    }
}

/// *Bio* do menu do artista abre a aba Sobre com o "About" inteiro e o
/// traz para a vista.
#[gpui_kit::test]
async fn artist_bio_item_shows_about(cx: &mut TestAppContext) {
    let route = Route::Artist(ArtistId(8847));
    let app = on_artist_route(cx, route, "artist-actions").await;
    // Alta o bastante para o More aparecer, baixa o bastante para rolar.
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(700.)),
    );
    assert!(
        !visible(cx, app.window, "artist-bio"),
        "a bio mora na aba Sobre, não na Visão geral"
    );
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let index = (0..40)
            .find(|index| {
                window
                    .within("popup-menu")
                    .try_find(*index)
                    .is_some_and(|item| item.label() == Some("Bio"))
            })
            .expect("o item Bio");
        window.within("popup-menu").click(index, cx);
    })
    .unwrap();
    for _ in 0..5 {
        cx.run_until_parked();
        render(cx, app.window);
    }
    assert!(
        visible(cx, app.window, "artist-bio"),
        "a Sobre mostra a bio"
    );
    assert!(
        !visible(cx, app.window, "artist-bio-more"),
        "a bio da Sobre é inteira, sem clamp"
    );
    let (top, _) = edges(cx, app.window, "artist-bio");
    assert!(top < 200.0, "o About vem à vista: {top}");
}

/// No layout estreito, com a fila aberta, o cabeçalho e as linhas cabem na
/// coluna: nenhum botão fica cortado nem sob o painel.
#[gpui_kit::test]
async fn narrow_album_keeps_header_and_row_actions_visible(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(800.), gpui_kit::px(900.)),
    );
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("queue", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let column = window.find("page-column").bounds();
        let panel = window.find("queue-panel").bounds();
        assert!(column.right() <= panel.left());
        for id in [
            "album-hero",
            "album-play",
            "album-shuffle",
            "album-like",
            "album-share",
            "album-more",
            "album-header",
            "album-row-1",
            "album-row-1-menu-button",
        ] {
            let bounds = window.find(id).bounds();
            assert!(
                bounds.left() >= column.left() && bounds.right() <= column.right(),
                "{id} sai da coluna: {bounds:?} em {column:?}"
            );
        }
    })
    .unwrap();
}

/// A página do álbum não traz resenha nem lista de créditos no corpo, mesmo
/// com o servidor tendo as duas.
#[gpui_kit::test]
async fn album_page_has_no_inline_credits(cx: &mut TestAppContext) {
    let server = local_server();
    server.on(
        "GET",
        "/v1/albums/7/review",
        ScriptedResponse::json(200, r#"{"text":"Uma resenha."}"#),
    );
    server.on(
        "GET",
        "/v1/albums/7/credits",
        ScriptedResponse::json(
            200,
            r#"[{"type":"Producer","contributors":[{"name":"Bia"}]}]"#,
        ),
    );
    let app = on_album_page_from(cx, server).await;
    for _ in 0..50 {
        cx.run_until_parked();
        for id in ["album-review", "album-credits-section", "album-credits"] {
            assert!(!visible(cx, app.window, id), "{id} no corpo do álbum");
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
}

/// A T13: os pills medem 160×48 e os botões da direita 80×48 com a legenda
/// sob o ícone, o grupo direito encosta na borda da coluna e a ordem é
/// Reproduzir, Aleatório, Adicionar, Créditos, Compartilhar e Mais. A
/// 500 px de janela, só Reproduzir e Mais ficam à vista.
#[gpui_kit::test]
async fn album_action_row_measures_orders_and_narrows(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        // Sem o campo de filtro de faixas na página do álbum.
        assert!(window.try_find("album-filter").is_none());
        assert!(window.try_find("album-filter-input").is_none());
        for (id, width) in [
            ("album-play", 160.0),
            ("album-shuffle", 160.0),
            ("album-like", 80.0),
            ("album-show-credits", 80.0),
            ("album-share", 80.0),
            ("album-more", 80.0),
        ] {
            let bounds = window.find(id).bounds();
            let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            assert!(
                (size.0 - width).abs() < 1.0 && (size.1 - 48.0).abs() < 1.0,
                "{id} mede {size:?}, esperado {width}x48"
            );
        }
        // A ordem da esquerda para a direita.
        let mut lefts = ["album-play", "album-shuffle", "album-like"]
            .into_iter()
            .map(|id| f32::from(window.find(id).bounds().left()));
        let mut ordered = vec![lefts.next().unwrap()];
        for left in lefts {
            assert!(left > *ordered.last().unwrap());
            ordered.push(left);
        }
        let mut rights = [
            "album-like",
            "album-show-credits",
            "album-share",
            "album-more",
        ]
        .into_iter()
        .map(|id| f32::from(window.find(id).bounds().left()));
        let mut ordered = vec![rights.next().unwrap()];
        for left in rights {
            assert!(left > *ordered.last().unwrap());
            ordered.push(left);
        }
        // Os grupos encostam nas bordas da linha de ações.
        let row = window.find("album-actions").bounds();
        let play = window.find("album-play").bounds();
        let more = window.find("album-more").bounds();
        assert!(
            (f32::from(row.left()) - f32::from(play.left())).abs() < 2.0,
            "o Play encosta na borda esquerda: linha {row:?}, play {play:?}"
        );
        assert!(
            (f32::from(row.right()) - f32::from(more.right())).abs() < 2.0,
            "o Mais encosta na borda direita: linha {row:?}, mais {more:?}"
        );
    })
    .unwrap();
    // Estreito (500 px): só Reproduzir e Mais.
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(500.), gpui_kit::px(900.)),
    );
    for _ in 0..50 {
        cx.run_until_parked();
        render(cx, app.window);
    }
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("album-play").is_some());
        assert!(window.try_find("album-more").is_some());
        for id in [
            "album-shuffle",
            "album-like",
            "album-show-credits",
            "album-share",
        ] {
            assert!(window.try_find(id).is_none(), "{id} some no estreito");
        }
    })
    .unwrap();
}

/// A T14: o botão Créditos e o item Créditos do menu do álbum abrem a rota
/// `Route::AlbumCredits` (o esqueleto da T19).
#[gpui_kit::test]
async fn album_credits_opens_route(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    // O botão Créditos da linha de ações.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-show-credits", cx);
    })
    .unwrap();
    cx.run_until_parked();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::AlbumCredits(AlbumId(7)));
    });
    // O esqueleto da página de créditos abre na rota.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("album-credits").is_some());
    })
    .unwrap();
    router.update(cx, |router, cx| router.back(cx));
    // O item Créditos do menu do álbum abre a mesma rota.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-more", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        let index = (0..40)
            .find(|index| {
                window
                    .within("popup-menu")
                    .try_find(*index)
                    .is_some_and(|item| item.label() == Some("Credits"))
            })
            .expect("o item Credits");
        window.within("popup-menu").click(index, cx);
    })
    .unwrap();
    cx.run_until_parked();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::AlbumCredits(AlbumId(7)));
    });
}

/// A T30 pura: a data de 1970 (o carimbo do TIDAL sem registro) some, a
/// real mostra o dia, e as colunas seguem os dados.
#[test]
fn added_date_hides_1970_and_columns_follow_data() {
    use super::super::track_table::{display_added, show_added_columns};

    assert_eq!(display_added(None), None, "sem data, sem célula");
    assert_eq!(display_added(Some("")), None, "vazia some");
    assert_eq!(
        display_added(Some("1970-01-01T00:00:00.000+0000")),
        None,
        "o carimbo de 1970 fica escondido"
    );
    assert_eq!(
        display_added(Some("2026-09-01T10:00:00.000+0000")),
        Some("2026-09-01".to_string()),
        "a data real mostra o dia"
    );

    let mut dated = track(71, "Alpha", "Ana", "Primeiro", 300, 1);
    dated.date_added = Some("2026-09-01T10:00:00.000+0000".into());
    let mut epoch = track(72, "Bravo", "Beto", "Primeiro", 100, 1);
    epoch.date_added = Some("1970-01-01T00:00:00.000+0000".into());
    let plain = track(73, "Charlie", "Ana", "Segundo", 200, 2);
    assert_eq!(
        show_added_columns(&[dated.clone(), epoch.clone(), plain.clone()]),
        (true, false),
        "a data real acende a coluna; sem adder, sem a dele"
    );
    assert_eq!(
        show_added_columns(&[epoch, plain]),
        (false, false),
        "só 1970 e nada: sem colunas"
    );
    let mut by = dated;
    by.added_by = Some("Ada".into());
    assert_eq!(
        show_added_columns(&[by]),
        (true, true),
        "com adder, as duas colunas"
    );
}

/// A shell logada na página do artista com um álbum só na discografia: a
/// shelf "Álbuns" rende um card, sem transbordo para rolar.
async fn on_artist_page_with_album(cx: &mut TestAppContext) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        IDS,
        ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(200, r#"{"id":8847,"name":"Artista"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":42,"title":"Rosewood","duration":200,"explicit":true,"artists":[{"id":8847,"name":"Artista"}]},{"id":43,"title":"Limpa","duration":200,"allowStreaming":true,"artists":[{"id":8847,"name":"Artista"}]}]}"#,
        ),
    );
    // Um álbum só: a shelf "Álbuns" nasce com um card, sem para onde rolar.
    server.on(
        "GET",
        "/v1/artists/8847/albums",
        ScriptedResponse::json(
            200,
            r#"{"limit":10,"offset":0,"totalNumberOfItems":1,"items":[{"id":1,"title":"Album Um","artists":[{"id":8847,"name":"Artista"}],"numberOfTracks":2,"duration":500}]}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let (player, gate) = gated_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| {
        router.open(Route::Artist(ArtistId(8847)), cx)
    });
    for _ in 0..500 {
        cx.run_until_parked();
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("artist-top-row-0").is_some()
            })
            .unwrap();
        if found {
            return Harness {
                server,
                window,
                shell,
                player,
                _gate: gate,
            };
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("a tabela do artista não apareceu");
}

/// O corpo da função `marker` na fonte, até o `}` que a fecha na coluna
/// zero.
fn fn_body(source: &str, marker: &str) -> String {
    let start = source.find(marker).expect("a função existe na fonte");
    let rest = &source[start..];
    let end = rest
        .lines()
        .position(|line| line == "}")
        .expect("a função fecha na coluna zero");
    rest.lines().take(end + 1).collect::<Vec<_>>().join("\n")
}

/// Os botões do artista são compactos e semitransparentes: menores que os
/// 48 de antes, quadrados com o ícone centralizado, com o fundo vindo de
/// um token com alfa e sem o círculo cheio — e os ícones ficam entre 16
/// e 20.
#[gpui_kit::test]
async fn artist_action_buttons_are_small_translucent(cx: &mut TestAppContext) {
    let app = on_artist_page_with_album(cx).await;
    for id in [
        "artist-play",
        "artist-follow",
        "artist-share",
        "artist-more",
    ] {
        let (width, height) = cx
            .update_window(app.window, |_, window, cx| {
                window.render_frame(cx);
                let found = window.find(id.to_string());
                let size = found.bounds().size;
                (f32::from(size.width), f32::from(size.height))
            })
            .unwrap();
        assert!(
            width < 48.0 && height < 48.0,
            "{id} compacto, mediu {width}x{height}"
        );
        assert!(
            (width - height).abs() < 1.0,
            "{id} quadrado com o ícone centralizado, mediu {width}x{height}"
        );
    }
    // O contrato da fonte: a pastilha translúcida vem de um token, sem o
    // círculo cheio — e os tamanhos do botão e do ícone seguem os limites.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/pages");
    let header = std::fs::read_to_string(dir.join("header.rs")).expect("fonte do header");
    let body = fn_body(&header, "pub fn round_button");
    assert!(body.contains(".bg(tidal."), "o botão tem fundo de token");
    assert!(!body.contains("rounded_full"), "sem círculo cheio");
    const {
        assert!(
            crate::shell::pages::header::ROUND_BUTTON < 48.0,
            "o botão compacto é menor que 48"
        )
    }
    assert!(
        (16.0..=20.0).contains(&crate::shell::pages::header::ACTION_ICON),
        "o ícone das ações fica entre 16 e 20"
    );
}

/// O carrossel sem transbordo mostra as duas setas, desligadas: sem para
/// onde voltar nem para onde ir.
#[gpui_kit::test]
async fn shelf_arrows_disabled_without_overflow(cx: &mut TestAppContext) {
    let app = on_artist_page_with_album(cx).await;
    let slug = crate::shell::pages::cards::slugify(crate::messages::ALBUMS_TITLE.text());
    let row = format!("artist-shelf-cards-0-{slug}");
    let route = Route::Artist(ArtistId(8847));
    // A shelf nasce abaixo da dobra: desce até as setas aparecerem.
    for step in 0..10 {
        let found = cx
            .update_window(app.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(format!("{row}-previous")).is_some()
                    && window.try_find(format!("{row}-next")).is_some()
            })
            .unwrap();
        if found {
            break;
        }
        app.shell.update(cx, |shell, cx| {
            shell
                .scroll_handle_for_test(&route)
                .set_offset(gpui_kit::point(
                    gpui_kit::px(0.),
                    gpui_kit::px(-400. * (step + 1) as f32),
                ));
            cx.notify();
        });
        cx.run_until_parked();
    }
    let (previous, next) = cx
        .update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            (
                window.find(format!("{row}-previous")),
                window.find(format!("{row}-next")),
            )
        })
        .unwrap();
    assert_eq!(
        previous.disabled(),
        Some(true),
        "sem para onde voltar, a seta desliga"
    );
    assert_eq!(
        next.disabled(),
        Some(true),
        "sem para onde ir, a seta desliga"
    );
}

/// O Compartilhar do artista abre o modal de compartilhar, em vez de só
/// copiar o link.
#[gpui_kit::test]
async fn artist_share_opens_share_sheet(cx: &mut TestAppContext) {
    let app = on_artist_page_with_album(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("artist-share", cx);
    })
    .unwrap();
    cx.run_until_parked();
    render(cx, app.window);
    assert!(
        visible(cx, app.window, "share-sheet"),
        "o compartilhar abre o modal"
    );
}

/// O Compartilhar do álbum abre o modal de compartilhar: nada vai para o
/// clipboard até clicar Copiar.
#[gpui_kit::test]
async fn album_header_share_opens_sheet(cx: &mut TestAppContext) {
    let app = on_album_page(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("album-share", cx);
    })
    .unwrap();
    cx.run_until_parked();
    render(cx, app.window);
    assert!(
        visible(cx, app.window, "share-sheet"),
        "o compartilhar do álbum abre o modal"
    );
    let copied = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(
        copied, None,
        "nada no clipboard até clicar Copiar: {copied:?}"
    );
}

/// O lápis do botão de editar existe nos assets do app.
#[test]
fn edit_button_resolves_existing_icon() {
    use gpui_kit::AssetSource as _;
    let bytes = crate::theme::AppAssets
        .load("tidal/icons/pencil.svg")
        .expect("lê o asset");
    assert!(bytes.is_some(), "o lápis do editar existe no app");
}
