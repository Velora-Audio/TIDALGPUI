//! Testes binding da Task 10: as regras interativas de `queue.md` no
//! painel. A fila é o motor de verdade (`Queue`, sem áudio) e os eventos
//! de fila entram à mão (nada toca): o teste fixa o que o painel pede e
//! como a fila responde.

use std::time::{Duration, Instant};

use tidalgpui_engine::{BlockedSet, Queue, RepeatMode, Start, Track};

use super::{PanelAction, PanelInteractions, QueueFollow, playlist_tracks, queue_name};
use crate::player::QueueHistory;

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

/// (regra 5) Um clique numa linha de *Next up* pula uma vez só: o segundo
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

/// (regra 10) O arraste só reordena *Playing next*; soltar em *Next up* é
/// recusado (a seção nunca é alvo).
#[gpui_kit::test]
async fn drag_reorders_playing_next_only(_cx: &mut gpui_kit::TestAppContext) {
    let mut interactions = PanelInteractions::default();
    interactions.drag_started(0);
    assert_eq!(
        interactions.drop_on_next_up(),
        None,
        "Next up nunca é alvo de drop"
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

/// (regras 6/7) O Clear remove SÓ os manuais: a continuação do contexto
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
    assert_eq!(
        ids(&view.next_up),
        [2, 3],
        "o contexto continua embaixo (regra 7)"
    );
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

/// (regra 11) O X tira UMA ocorrência: a outra cópia da mesma faixa fica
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
