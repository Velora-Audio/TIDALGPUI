//! Testes do roteador: o histórico voltar/avançar (teto de 60, truncar o
//! futuro ao abrir), a chave estável de cada rota e os deep links do
//! TIDAL — parse local, sem rede e sem janela.

use gpui_kit::{AppContext, TestAppContext};
use tidalgpui_model::{AlbumId, ArtistId, MixId, PlaylistId, TrackId};

use super::{
    ArtistSection, Back, Forward, RadioSeed, Route, Router, init, parse_tidal_uri,
    wire_global_actions,
};

#[gpui_kit::test]
async fn open_pushes_and_truncates_forward(cx: &mut TestAppContext) {
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    router.update(cx, |router, cx| {
        router.open(Route::Album(AlbumId(1)), cx);
        router.open(Route::Artist(ArtistId(2)), cx);
        assert_eq!(router.current(), &Route::Artist(ArtistId(2)));
        // Voltar e abrir outra rota trunca o futuro (Artist some).
        assert_eq!(router.back(cx), Some(Route::Album(AlbumId(1))));
        router.open(
            Route::Search {
                query: "duster".into(),
            },
            cx,
        );
        assert_eq!(
            router.current(),
            &Route::Search {
                query: "duster".into()
            }
        );
        assert!(!router.can_forward(), "abrir truncou o avanço");
        // O histórico virou [Home, Álbum 1, Busca].
        assert_eq!(router.back(cx), Some(Route::Album(AlbumId(1))));
        assert_eq!(router.back(cx), Some(Route::Home));
        assert!(!router.can_back(), "início do histórico");
    });
}

#[gpui_kit::test]
async fn cap_60_drops_oldest(cx: &mut TestAppContext) {
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    router.update(cx, |router, cx| {
        for id in 1..=60 {
            router.open(Route::Album(AlbumId(id)), cx);
        }
        // 61 entradas viraram 60: a Home inicial caiu pelo começo.
        let mut backs = 0;
        while router.back(cx).is_some() {
            backs += 1;
        }
        assert_eq!(backs, 59, "o teto de 60 derrubou a rota inicial");
        assert_eq!(router.current(), &Route::Album(AlbumId(1)));
        // E o avanço segue inteiro de volta até a rota corrente.
        let mut forwards = 0;
        while router.forward(cx).is_some() {
            forwards += 1;
        }
        assert_eq!(forwards, 59);
        assert_eq!(router.current(), &Route::Album(AlbumId(60)));
    });
}

#[gpui_kit::test]
async fn back_forward_restore(cx: &mut TestAppContext) {
    let playlist = Route::Playlist(PlaylistId("34ec7ef6-6ce3-4cad-bc9f-e4f8b3b1dbe2".into()));
    let mix = Route::Mix(MixId("00000000-0000-0000-0000-00000000d3ad".into()));
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    router.update(cx, |router, cx| {
        router.open(playlist.clone(), cx);
        router.open(mix.clone(), cx);
    });
    // Voltar restaura a rota anterior intacta (mesma chave de rolagem).
    router.update(cx, |router, cx| {
        assert_eq!(router.back(cx), Some(playlist.clone()));
        assert_eq!(router.current(), &playlist);
        assert!(router.can_forward());
    });
    // Avançar restaura a rota seguinte e para no fim; voltar até o começo.
    router.update(cx, |router, cx| {
        assert_eq!(router.forward(cx), Some(mix.clone()));
        assert_eq!(router.current(), &mix);
        assert_eq!(router.forward(cx), None, "fim do histórico");
        assert_eq!(router.back(cx), Some(playlist.clone()));
        assert_eq!(router.back(cx), Some(Route::Home));
        assert_eq!(router.back(cx), None, "início do histórico");
        assert_eq!(router.current(), &Route::Home);
    });
}

/// Reabrir a rota CORRENTE fica no lugar: sem push, o histórico não
/// enche de duplicatas (60 cliques no mesmo item seguem sendo uma
/// entrada) — e o armazenamento de páginas nunca re-busca uma página
/// `Ready`, então reabrir também não recarrega (a rolagem, guardada por
/// rota, segue onde estava).
#[gpui_kit::test]
async fn reopen_current_does_not_push(cx: &mut TestAppContext) {
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    router.update(cx, |router, cx| {
        router.open(Route::Album(AlbumId(7)), cx);
        router.open(Route::Album(AlbumId(7)), cx);
    });
    router.update(cx, |router, cx| {
        // Uma entrada do álbum só: reabrir não empurrou duplicata —
        // voltar cai DIRETO na Home, sem o degrau repetido no meio.
        assert_eq!(
            router.back(cx),
            Some(Route::Home),
            "sem duplicata: uma entrada do álbum"
        );
        assert!(!router.can_back(), "o histórico segue mínimo");
    });
}

/// A chave de cada rota é estável e única: é o sal da rolagem
/// restaurada ao voltar/avançar (T8+).
#[test]
fn encode_is_a_stable_unique_key_per_route() {
    let routes = vec![
        Route::Home,
        Route::Search {
            query: "duster".into(),
        },
        Route::Collection,
        Route::Album(AlbumId(123)),
        Route::AlbumCredits(AlbumId(123)),
        Route::Artist(ArtistId(5)),
        Route::ArtistTopTracks(ArtistId(5)),
        Route::ArtistSection(ArtistId(5), ArtistSection::Albums),
        Route::ArtistSection(ArtistId(5), ArtistSection::AppearsOn),
        Route::Playlist(PlaylistId("uuid-1".into())),
        Route::Mix(MixId("mix-1".into())),
        Route::Shelf {
            title: "Dançantes".into(),
            path: "pages/data/x".into(),
        },
        Route::LikedSongs,
        Route::Radio(RadioSeed::Track(TrackId(77))),
        Route::Radio(RadioSeed::Artist(ArtistId(77))),
    ];
    let keys = [
        "home",
        "search:duster",
        "collection",
        "album:123",
        "album-credits:123",
        "artist:5",
        "toptracks:5",
        "artist-section:5:albums",
        "artist-section:5:appears-on",
        "playlist:uuid-1",
        "mix:mix-1",
        "shelf:pages/data/x",
        "liked",
        "radio:track:77",
        "radio:artist:77",
    ];
    for (route, key) in routes.iter().zip(keys) {
        assert_eq!(route.encode(), key);
    }
    // Rotas distintas têm chaves distintas.
    for (i, a) in routes.iter().enumerate() {
        for b in &routes[i + 1..] {
            assert_ne!(a.encode(), b.encode(), "{a:?} e {b:?} colidem");
        }
    }
    // O título da prateleira não entra na chave: a página é o caminho.
    assert_eq!(
        Route::Shelf {
            title: "Outro título".into(),
            path: "pages/data/x".into(),
        }
        .encode(),
        "shelf:pages/data/x"
    );
}

/// Os deep links do TIDAL: o esquema `tidal://` e os endereços da web
/// (`tidal.com/browse/…`), com e sem o degrau `browse`.
#[test]
fn deep_link_parses_browse_and_scheme() {
    assert_eq!(
        parse_tidal_uri("tidal://album/77646168"),
        Some(Route::Album(AlbumId(77_646_168)))
    );
    assert_eq!(
        parse_tidal_uri("https://tidal.com/browse/album/77646168"),
        Some(Route::Album(AlbumId(77_646_168)))
    );
    assert_eq!(
        parse_tidal_uri("http://listen.tidal.com/artist/8847"),
        Some(Route::Artist(ArtistId(8847)))
    );
    assert_eq!(
        parse_tidal_uri("tidal://browse/playlist/34ec7ef6-6ce3-4cad-bc9f-e4f8b3b1dbe2"),
        Some(Route::Playlist(PlaylistId(
            "34ec7ef6-6ce3-4cad-bc9f-e4f8b3b1dbe2".into()
        )))
    );
    assert_eq!(
        parse_tidal_uri("tidal://mix/00000000-0000-0000-0000-0123456789ab"),
        Some(Route::Mix(MixId(
            "00000000-0000-0000-0000-0123456789ab".into()
        )))
    );
    // A forma canônica `tidal:kind:id` (a que o TIDAL reporta como contexto).
    assert_eq!(
        parse_tidal_uri("tidal:album:77646168"),
        Some(Route::Album(AlbumId(77_646_168)))
    );
    // Faixa dentro do álbum: o álbum vem no caminho e é o que abre.
    assert_eq!(
        parse_tidal_uri("https://tidal.com/browse/album/123/track/456"),
        Some(Route::Album(AlbumId(123)))
    );
    // Query e fragmento não estragam o parse.
    assert_eq!(
        parse_tidal_uri("https://tidal.com/album/123?u=x#cover"),
        Some(Route::Album(AlbumId(123)))
    );
}

/// O que não é link do TIDAL (ou não tem rota — a faixa, que exigiria
/// rede para achar o álbum dela) volta `None`, nunca pânico.
#[test]
fn deep_link_rejects_unknown_and_malformed() {
    assert_eq!(
        parse_tidal_uri("tidal://track/77646168"),
        None,
        "faixa não tem rota própria"
    );
    assert_eq!(parse_tidal_uri("tidal://album/not-a-number"), None);
    assert_eq!(parse_tidal_uri("tidal://album/"), None);
    assert_eq!(parse_tidal_uri("https://example.com/album/123"), None);
    assert_eq!(parse_tidal_uri("https://tidal.com/browse/artist/1/2"), None);
    assert_eq!(parse_tidal_uri("tidal://"), None);
    assert_eq!(parse_tidal_uri("tidal:album"), None);
    assert_eq!(parse_tidal_uri("não é um link"), None);
    assert_eq!(parse_tidal_uri(""), None);
}

/// `deep_link_search_decodes_percent` (carry-forward do T7, feito no
/// T12): o deep link da busca (`tidal://search/<q>` e a forma canônica
/// `tidal:search:<q>`) abre a rota de busca com a consulta
/// **decodificada** de `%XX` — a mesma decodificação à mão dos cursores
/// do crate `tidal`, sem dependência nova.
#[test]
fn deep_link_search_decodes_percent() {
    assert_eq!(
        parse_tidal_uri("tidal://search/daft%20punk"),
        Some(Route::Search {
            query: "daft punk".into()
        }),
        "o %20 virou espaço"
    );
    assert_eq!(
        parse_tidal_uri("tidal:search:daft%20punk"),
        Some(Route::Search {
            query: "daft punk".into()
        }),
        "a forma canônica também"
    );
    // O que decodifica para caracteres de pontuação segue na consulta.
    assert_eq!(
        parse_tidal_uri("tidal://search/AC%2FDC%20%3A%20back"),
        Some(Route::Search {
            query: "AC/DC : back".into()
        }),
        "%2F e %3A decodificados"
    );
    // O que não é %XX válido segue como veio.
    assert_eq!(
        parse_tidal_uri("tidal://search/50%off"),
        Some(Route::Search {
            query: "50%off".into()
        }),
        "%of não é escape hexa: fica como veio"
    );
    // Consulta em branco não é rota de busca.
    assert_eq!(parse_tidal_uri("tidal://search/"), None);
    assert_eq!(parse_tidal_uri("tidal://search"), None);
}

/// O wiring da shell: `init` liga Alt+←/→ (sem contexto de teclado — vale
/// em qualquer foco) e os handlers globais apontam ao roteador. O teste
/// despacha as ações como a janela faria (sem janela ativa, os handlers
/// globais recebem direto).
#[gpui_kit::test]
async fn global_actions_drive_the_router(cx: &mut TestAppContext) {
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    cx.update(|cx| {
        init(cx);
        wire_global_actions(&router, cx);
    });
    router.update(cx, |router, cx| router.open(Route::Album(AlbumId(9)), cx));
    cx.update(|cx| cx.dispatch_action(&Back));
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Home, "Back voltou");
    });
    cx.update(|cx| cx.dispatch_action(&Forward));
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Album(AlbumId(9)),
            "Forward avançou"
        );
    });
    // Sem futuro: avançar de novo não faz nada.
    cx.update(|cx| cx.dispatch_action(&Forward));
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Album(AlbumId(9)));
    });
}
