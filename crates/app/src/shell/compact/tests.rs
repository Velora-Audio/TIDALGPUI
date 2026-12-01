//! Testes do modo compacto com capa (C6): sem faixa, só o placeholder (sem
//! `compact-cover`); tocando faixa com capa, a compacta pinta a capa 320
//! atrás do véu.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use tidalgpui_model::TrackId;

use crate::player::{Player, PlayerState};
use crate::session::Session;
use crate::session::tests::local_server;
use crate::settings::Settings;
use crate::shell::Shell;
use crate::shell::player_bar::tests::{
    FakeFetch, TRACK, fixture_path, pacing_factory, serve_track, signed_in_player,
};

use super::*;

/// Abre a janela real com o `Shell` em modo compacto (a shell desenha a
/// `compact_view` quando as configurações pedem o compacto).
fn open_compact_shell(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    player: Entity<Player>,
) -> AnyWindowHandle {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    // Diretórios e configurações de teste (a shell guarda os dois).
    let root = tempfile::tempdir().expect("diretório temporário").keep();
    let dirs = desktop_platform::paths::AppDirs::under(&root);
    let settings = cx.update(|cx| {
        cx.new(|_| Settings {
            compact: true,
            ..Settings::default()
        })
    });
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(320.), px(320.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
        .0
    })
}

/// `compact_shows_current_cover`: sem faixa, só o placeholder (sem
/// `compact-cover`); tocando faixa com capa, a compacta pinta a capa 320.
#[gpui_kit::test]
async fn compact_shows_current_cover(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_track(&server, "HIGH");
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (session, player) = signed_in_player(
        cx,
        &server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let window = open_compact_shell(cx, session, player.clone());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("compact-cover").is_none(),
            "sem faixa, só o placeholder"
        );
    })
    .unwrap();
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    cx.condition(&player, |player, _| {
        player.current_catalog_track().is_some()
    })
    .await;
    let url = player.read_with(cx, |player, _| {
        player
            .current_catalog_track()
            .and_then(|track| track.album)
            .and_then(|album| album.cover)
            .map(|cover| cover.url(320, 320))
    });
    assert_eq!(
        url.as_deref(),
        Some("https://resources.tidal.com/images/cccc1111/2222/3333/4444/555566667780/320x320.jpg"),
        "a capa da compacta é 320x320"
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("compact-cover").is_some(),
            "tocando faixa com capa, a compacta pinta a capa"
        );
    })
    .unwrap();
}

/// As constantes medidas do CSS do TIDAL e as regras de tamanho: o padrão
/// 320×320, o mínimo 200×200, o tamanho salvo acima de 900 é desconfiado
/// e a faixa estreita (≤ 280) encolhe o título para 14.
#[test]
fn compact_geometry_matches_constants() {
    assert_eq!(COMPACT_SIZE, 320.0);
    assert_eq!(COMPACT_MIN_SIZE, 200.0);
    assert_eq!(SAVED_SIZE_LIMIT, 900.0);
    assert_eq!(compact_size(None), [320.0, 320.0]);
    assert_eq!(compact_size(Some([400.0, 360.0])), [400.0, 360.0]);
    assert_eq!(compact_size(Some([100.0, 150.0])), [200.0, 200.0]);
    assert_eq!(
        compact_size(Some([1200.0, 300.0])),
        [320.0, 320.0],
        "acima de 900 o tamanho salvo é desconfiado"
    );
    assert_eq!(compact_size(Some([900.0, 900.0])), [900.0, 900.0]);
    assert_eq!(title_size(320.0), 16.0);
    assert_eq!(title_size(281.0), 16.0);
    assert_eq!(title_size(280.0), 14.0);
    assert_eq!(title_size(200.0), 14.0);
    assert_eq!(BUTTON_SIZE, 32.0);
    assert_eq!(BUTTON_INSET, 12.0);
    assert_eq!(BUTTON_GAP, 8.0);
    assert_eq!(PROGRESS_HEIGHT, 4.0);
}
