### Task 2: `engine`: shuffle, dedupe, recentes e autoplay (N4, GLM 5.3)

**Files:** Create `crates/engine/src/{dedupe.rs,recent.rs}`; Modify `queue.rs`, `player.rs`.

**Interfaces:**
- `Dedupe`: uma gravação por vez — por track id; senão ISRC; senão título normalizado + primeiro artista ± `SAME_LENGTH_MS = 2_000` (tags `[explicit|clean|…]` fora — porta dedupe.rs).
- `Recent`: memória persistida (`recent_plays.json` no dir de state passado por `EngineHandle`/factory-seam): `PER_CONTEXT=200`, `ALL=200`, `AUTOPLAY_WINDOW=100`, debounce 3 s, gravação atômica, ids+ISRCs só, arquivo corrompido → novo. Fisher-Yates inside-out nas junções de página (uniforme); janela de recentes no fim da ordem; `NO_REPEAT_WINDOW=50` no repeat-all.
- Autoplay: `advance` exaure → `NeedAutoplay`; `continue_with(tracks, station_uri)` troca o contexto p/ estação; `autoplay_fresh` (exclui bloqueadas, últimas 100 globais, duplicatas, a atual).
- [ ] **Step 1: Testes:** `shuffle_plays_each_once`, `isrc_dedupe_across_merges`, `explicit_clean_same_recording`, `new_shuffle_avoids_recent`, `repeat_all_fresh_window`, `small_context_never_repeats_immediately`, `autoplay_filters_blocked_and_recent`, `continue_with_becomes_station_context` (+ uniformidade estatística no estilo do recon 1335-1383, versão enxuta).
- [ ] **Step 5: Commits** `feat(engine): shuffle com memória de recentes` e `feat(engine): autoplay por estação`.

