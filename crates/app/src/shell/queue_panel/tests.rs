//! Testes binding: as regras interativas do painel. A fila é o motor de
//! verdade (`Queue`, sem áudio) e os eventos
//! de fila entram à mão (nada toca): o teste fixa o que o painel pede e
//! como a fila responde.

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Context, IntoElement, Render, TestAppContext, Window, px, size};
use tidalgpui_engine::{BlockedSet, Queue, RepeatMode, Start, Track};
use tidalgpui_model as model;

use super::{
    PanelAction, PanelInteractions, QueueDrag, QueueFollow, cover_url, playlist_tracks, queue_name,
};
use crate::player::QueueHistory;
use crate::theme::ActiveTidalTheme;

/// Uma faixa de teste: o id é a identidade (as duplicatas distinguem por
/// ocorrência).
fn track(id: u64) -> Track {
    Track {
        id,
        title: format!("Song {id}"),
        artist: "Artista".into(),
        duration_secs: 180,
        isrc: None,
        artist_ids: Vec::new(),
    }
}

fn unblocked() -> BlockedSet {
    BlockedSet::default()
}

fn ids(tracks: &[Track]) -> Vec<u64> {
    tracks.iter().map(|track| track.id).collect()
}

/// Um contexto de `count` faixas na ordem 1..=count.
fn loaded(count: u64) -> Queue {
    let mut queue = Queue::seeded(10);
    queue.load(
        "tidal:album:10".into(),
        (1..=count).map(track).collect(),
        Start::Beginning,
        &unblocked(),
    );
    queue
}

/// O realce de alvo acende só na seção do arraste (as seis combinações
/// de seção × origem, incluindo a faixa vinda de fora).
#[test]
fn highlight_accepts_only_its_section() {
    use super::{DropSection, accepts};
    let playing = QueueDrag {
        track: track(1),
        allowed: true,
        from: Some(0),
        next_up_from: None,
        cover_url: None,
    };
    let next_up = QueueDrag {
        track: track(2),
        allowed: true,
        from: None,
        next_up_from: Some(0),
        cover_url: None,
    };
    let outside = QueueDrag {
        track: track(3),
        allowed: true,
        from: None,
        next_up_from: None,
        cover_url: None,
    };
    assert!(
        accepts(DropSection::PlayingNext, &playing),
        "a linha da seção acende"
    );
    assert!(
        !accepts(DropSection::PlayingNext, &next_up),
        "a outra seção não acende"
    );
    assert!(
        !accepts(DropSection::PlayingNext, &outside),
        "a faixa de fora não acende"
    );
    assert!(
        !accepts(DropSection::NextUp, &playing),
        "a outra seção não acende"
    );
    assert!(
        accepts(DropSection::NextUp, &next_up),
        "a linha da seção acende"
    );
    assert!(
        !accepts(DropSection::NextUp, &outside),
        "a faixa de fora não acende"
    );
}

/// Um clique numa linha de *Next up* pula uma vez só: o segundo
/// clique de um duplo é ignorado (a linha já saiu e a seguinte subiu).
#[gpui_kit::test]
async fn panel_click_next_up_skips_once(_cx: &mut gpui_kit::TestAppContext) {
    let mut interactions = PanelInteractions::default();
    let now = Instant::now();
    assert_eq!(
        interactions.next_up_clicked(3, 0, now),
        Some(PanelAction::SkipToNextUp {
            id: 3,
            occurrence: 0
        }),
        "o primeiro clique pula"
    );
    assert_eq!(
        interactions.next_up_clicked(3, 0, now + Duration::from_millis(150)),
        None,
        "o segundo clique do duplo NÃO pula de novo"
    );
    assert_eq!(
        interactions.next_up_clicked(4, 0, now + Duration::from_millis(600)),
        Some(PanelAction::SkipToNextUp {
            id: 4,
            occurrence: 0
        }),
        "um clique novo, fora da janela, vale"
    );

    // a fila de verdade: pular para a 3ª linha drena as de cima
    let mut queue = loaded(5);
    queue.skip_to_next_up(3, 0, &unblocked()).expect("a linha");
    let view = queue.view(100, &unblocked());
    assert_eq!(view.current.expect("tocando").id, 3);
    assert_eq!(ids(&view.next_up), [4, 5]);
}

/// (C5) O arraste reordena dentro da própria seção; soltar na
/// outra seção é recusado.
#[gpui_kit::test]
async fn drag_reorders_only_within_its_section(_cx: &mut gpui_kit::TestAppContext) {
    let mut interactions = PanelInteractions::default();
    interactions.drag_started(0);
    assert_eq!(
        interactions.drop_on_next_up(0, 3),
        None,
        "Playing next não cai em Next up"
    );
    interactions.drag_started_next_up(1);
    assert_eq!(
        interactions.drop_on_playing_next(0, 3),
        None,
        "Next up não cai em Playing next"
    );
    interactions.drag_started(0);
    assert_eq!(
        interactions.drop_on_playing_next(2, 3),
        Some(PanelAction::ReorderQueued { from: 0, to: 2 }),
        "dentro de Playing next move"
    );
    interactions.drag_started(0);
    assert_eq!(
        interactions.drop_on_playing_next(1, 3),
        None,
        "o próprio lugar (borda de baixo) não move"
    );

    // e o motor: Playing next muda; Next up fica intacto
    let mut queue = loaded(2);
    for id in [7, 8, 9] {
        queue.add(track(id));
    }
    assert!(queue.reorder_queued(0, 2, &unblocked()));
    let view = queue.view(100, &unblocked());
    assert_eq!(ids(&view.queued), [8, 9, 7]);
    assert_eq!(ids(&view.next_up), [2]);
}

/// (C5) O arraste também reordena *Next up*: soltar a linha do item 3 no
/// espaço da posição 1 muda a ordem tocada.
#[gpui_kit::test]
async fn drag_reorders_next_up(_cx: &mut gpui_kit::TestAppContext) {
    let mut interactions = PanelInteractions::default();
    interactions.drag_started_next_up(1);
    assert_eq!(
        interactions.drop_on_next_up(0, 4),
        Some(PanelAction::ReorderNextUp { from: 1, to: 0 }),
        "dentro de Next up move"
    );
    interactions.drag_started_next_up(1);
    assert_eq!(
        interactions.drop_on_next_up(2, 4),
        None,
        "o próprio lugar (borda de baixo) não move"
    );

    // e o motor: o item 3 vai para a posição 1 do Next up
    let mut queue = loaded(4);
    assert!(queue.reorder_upcoming(1, 0, &unblocked()));
    let view = queue.view(100, &unblocked());
    assert_eq!(ids(&view.next_up), [3, 2, 4]);
}

/// Uma faixa de catálogo com a capa `cover`: o `album` que o painel usa
/// para pintar a linha.
fn catalog_track(cover: &str) -> model::Track {
    model::Track {
        id: model::TrackId(7),
        title: "Song 7".into(),
        version: None,
        duration_secs: 180,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: Vec::new(),
        album: Some(model::AlbumRef {
            id: model::AlbumId(1),
            title: "Album".into(),
            cover: Some(model::Image(cover.into())),
        }),
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// A capa 44 de uma linha isolada, para afirmar o `img` sem a shell.
struct CoverProbe {
    cover: Option<String>,
}

impl Render for CoverProbe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        super::QueuePanel::row_cover("probe-cover", &tidal, false, self.cover.clone())
    }
}

/// (C5) A linha e o fantasma do arraste mostram a capa da faixa: com
/// `album.cover`, um `img` com a URL `cover.url(160, 160)`; sem álbum, só
/// o placeholder (sem `img`).
#[gpui_kit::test]
async fn queue_row_shows_album_cover(cx: &mut TestAppContext) {
    const KNOWN: &str = "cccc1111-2222-3333-4444-555566667780";
    let url = model::Image(KNOWN.into()).url(160, 160);

    // o mapeamento: a capa 160 do álbum; nada sem álbum
    assert_eq!(cover_url(&catalog_track(KNOWN)), Some(url.clone()));
    let mut bare = catalog_track(KNOWN);
    bare.album = None;
    assert_eq!(cover_url(&bare), None);

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });

    // a linha com capa pinta o `img` 44
    let (window, _) = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| CoverProbe {
                cover: Some(url.clone()),
            })
        })
        .expect("janela de teste")
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let cover = window.find("probe-cover").bounds();
        assert_eq!(cover.size, size(px(44.), px(44.)), "{cover:?}");
    })
    .unwrap();

    // a linha sem capa não tem `img`
    let (bare_window, _) = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| CoverProbe { cover: None })
        })
        .expect("janela de teste")
    });
    cx.update_window(bare_window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("probe-cover").is_none(),
            "sem capa não há img"
        );
    })
    .unwrap();

    // o fantasma do arraste com capa pinta o `img` 32
    let (drag_window, _) = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| QueueDrag {
                track: track(7),
                allowed: true,
                from: None,
                next_up_from: Some(0),
                cover_url: Some(url.clone()),
            })
        })
        .expect("janela de teste")
    });
    cx.update_window(drag_window, |_, window, cx| {
        window.render_frame(cx);
        let ghost = window.find("queue-drag-cover").bounds();
        assert_eq!(ghost.size, size(px(32.), px(32.)), "{ghost:?}");
    })
    .unwrap();
}

/// O Clear remove SÓ os manuais: a continuação do contexto
/// segue inteira.
#[gpui_kit::test]
async fn clear_removes_only_manual(_cx: &mut gpui_kit::TestAppContext) {
    let mut queue = loaded(3);
    queue.add(track(9));
    queue.add(track(9));
    // o Clear que o cabeçalho/lixeira despacha
    queue.clear_queued();
    let view = queue.view(100, &unblocked());
    assert!(view.queued.is_empty(), "Playing next esvaziou");
    assert_eq!(ids(&view.next_up), [2, 3], "o contexto continua embaixo");
    assert_eq!(view.current.expect("tocando").id, 1);
}

/// (History) Clicar uma linha do History volta àquela faixa no MESMO
/// contexto: a posição recua e o que vem depois dela é o *Next up*.
#[gpui_kit::test]
async fn history_click_replays_that_context(_cx: &mut gpui_kit::TestAppContext) {
    let mut queue = loaded(4);
    queue.advance(false, &unblocked());
    queue.advance(false, &unblocked());
    assert_eq!(queue.view(100, &unblocked()).current.expect("3").id, 3);

    let mut history = QueueHistory::default();
    history.start_context();
    history.note_change(None, Some(&track(1)));
    history.note_change(Some(&track(1)), Some(&track(2)));
    history.note_change(Some(&track(2)), Some(&track(3)));
    assert_eq!(ids(history.tracks()), [1, 2]);

    let (id, back) = history.click(0).expect("a linha do History");
    assert_eq!(id, 1);
    assert!(history.tracks().is_empty(), "a lista corta na clicada");
    queue
        .replay_history(id, back)
        .expect("a faixa já tocou neste contexto");
    let view = queue.view(100, &unblocked());
    assert_eq!(view.current.expect("tocando").id, 1);
    assert_eq!(
        ids(&view.next_up),
        [2, 3, 4],
        "o Next up segue a partir da faixa clicada"
    );

    // a tocando que saiu NÃO entra no History depois do clique
    history.note_change(Some(&track(3)), Some(&track(1)));
    assert!(history.tracks().is_empty());
}

/// `QueueFollow`: recém-aberto, "Playing from" fica no topo nas trocas de
/// faixa; o primeiro scroll do usuário solta a âncora até reabrir.
#[gpui_kit::test]
async fn queue_follow_holds_playing_from_until_user_scrolls(_cx: &mut gpui_kit::TestAppContext) {
    let mut follow = QueueFollow::default();
    assert!(follow.keeps_playing_from(), "abre seguindo");
    assert!(follow.keeps_playing_from(), "e segue na troca de faixa");
    follow.user_scrolled();
    assert!(!follow.keeps_playing_from(), "o scroll solta a âncora");
    assert!(!follow.is_active());
    follow.reopen();
    assert!(follow.keeps_playing_from(), "reabrir re-ancora");
}

/// O X tira UMA ocorrência: a outra cópia da mesma faixa fica
/// (na fila manual e no contexto).
#[gpui_kit::test]
async fn remove_from_queue_leaves_one_occurrence(_cx: &mut gpui_kit::TestAppContext) {
    // Playing next: duas cópias de 9; o X tira uma, a outra fica.
    let mut queue = loaded(2);
    queue.add(track(9));
    queue.add(track(9));
    assert!(queue.remove_queued(9, 0, &unblocked()));
    let view = queue.view(100, &unblocked());
    assert_eq!(ids(&view.queued), [9], "a outra cópia fica");

    // Next up: a mesma faixa duas vezes no contexto; o X tira uma linha.
    let mut repeated = Queue::seeded(11);
    repeated.load(
        "tidal:album:dup".into(),
        vec![track(1), track(2), track(1), track(3)],
        Start::Beginning,
        &unblocked(),
    );
    assert!(repeated.remove_next_up(1, 0, &unblocked()));
    let view = repeated.view(100, &unblocked());
    assert_eq!(ids(&view.next_up), [2, 3], "só a ocorrência removida saiu");
    assert_eq!(view.current.expect("tocando").id, 1);
}

/// O contexto de uma lista (`list:`) não vira link; álbum/playlist/mix e
/// Liked Songs têm rota (a estação é texto, como manda o brief).
#[gpui_kit::test]
async fn playing_from_links_only_to_real_routes(_cx: &mut gpui_kit::TestAppContext) {
    assert!(super::context_info("list:1,2,3", None).is_none());
    assert!(super::context_info("tidal:station:42", None).is_some_and(|info| info.route.is_none()));
    assert!(
        super::context_info("tidal:album:9", None)
            .is_some_and(|info| matches!(info.route, Some(crate::router::Route::Album(_))))
    );
    assert!(
        super::context_info("tidal:playlist:p1", None)
            .is_some_and(|info| matches!(info.route, Some(crate::router::Route::Playlist(_))))
    );
    assert!(
        super::context_info("tidal:mix:m1", None)
            .is_some_and(|info| matches!(info.route, Some(crate::router::Route::Mix(_))))
    );
    assert!(
        super::context_info("tidal:collection", None)
            .is_some_and(|info| matches!(info.route, Some(crate::router::Route::LikedSongs)))
    );
    // O nome carregado pela página vence o rótulo genérico; uma lista
    // sem página só aparece quando ganhou nome.
    assert_eq!(
        super::context_info("tidal:album:9", Some("Abbey Road"))
            .expect("o álbum")
            .name,
        "Abbey Road"
    );
    assert_eq!(
        super::context_info("list:1,2", Some("Liked Songs"))
            .expect("a lista nomeada")
            .name,
        "Liked Songs"
    );
}

/// O Repeat all lista a volta em *Next up*; clicar uma linha da volta
/// também pula para ela (a rodada nova começa ali).
#[gpui_kit::test]
async fn next_up_wrap_rows_are_clickable(_cx: &mut gpui_kit::TestAppContext) {
    let mut queue = loaded(3);
    queue.set_repeat(RepeatMode::Context);
    for expected in [2, 3] {
        let tidalgpui_engine::Advance::Track(next, _) = queue.advance(false, &unblocked()) else {
            panic!("o contexto continua");
        };
        assert_eq!(next.id, expected);
    }
    assert_eq!(ids(&queue.view(100, &unblocked()).next_up), [1, 2, 3]);
    let jumped = queue
        .skip_to_next_up(2, 0, &unblocked())
        .expect("a linha da volta");
    assert_eq!(jumped.id, 2);
    assert_eq!(
        ids(&queue.view(100, &unblocked()).next_up),
        [3, 1, 2],
        "a volta continua a partir da clicada"
    );
}

/// Com Repeat all, as linhas da volta em *Next up* não são arrastáveis
/// nem alvo de drop: a vista marca quantas linhas são da rodada atual e
/// o arraste só reordena dentro delas (o motor recusa a volta).
#[gpui_kit::test]
async fn next_up_wrap_rows_are_not_draggable(_cx: &mut gpui_kit::TestAppContext) {
    let mut queue = loaded(4);
    queue.set_repeat(RepeatMode::Context);
    let view = queue.view(100, &unblocked());
    assert_eq!(ids(&view.next_up), [2, 3, 4, 1], "a volta vem no fim");
    assert_eq!(
        view.next_up_current, 3,
        "só as três primeiras são da rodada atual"
    );

    // Soltar com o limite da rodada atual: a linha da volta (índice 3)
    // não começa arraste válido e não recebe drop.
    let mut interactions = PanelInteractions::default();
    interactions.drag_started_next_up(3);
    assert_eq!(
        interactions.drop_on_next_up(0, view.next_up_current),
        None,
        "a linha da volta não é arrastável"
    );
    interactions.drag_started_next_up(1);
    assert_eq!(
        interactions.drop_on_next_up(0, view.next_up_current),
        Some(PanelAction::ReorderNextUp { from: 1, to: 0 }),
        "dentro da rodada atual reordena"
    );
}

/// A playlist feita da fila segue a ordem de tocar, sem repetir faixa.
#[test]
fn queue_playlist_keeps_playing_order_without_repeats() {
    let mut queue = loaded(3);
    queue.add(track(9));
    queue.add(track(2));
    let tracks: Vec<u64> = playlist_tracks(&queue.view(100, &unblocked()))
        .iter()
        .map(|id| id.0)
        .collect();
    assert_eq!(tracks, [1, 9, 2, 3]);
}

#[test]
fn queue_playlist_is_named_after_the_day() {
    let at = |secs| std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    assert_eq!(queue_name(at(0)), "Queue 1970-01-01");
    assert_eq!(queue_name(at(951_782_400)), "Queue 2000-02-29");
    assert_eq!(queue_name(at(1_795_996_799)), "Queue 2026-11-29");
}
