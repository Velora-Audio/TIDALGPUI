# Task 1 (F4) — `engine`: fila — modelo, ordem e avanço — Report

**Status:** COMPLETE — commit `9995b40` (`feat(engine): fila com contexto e ordem`) direto na main, base `12936cf`.

## 1. O que foi implementado

A fila simples da F2 (`Vec<PlayRequest>` + índice, manifestos resolvidos de antemão) foi substituída pelo modelo real, portado da ESTRUTURA do `labs/TidalFast/src/tidal_engine/queue.rs` para os nossos tipos (egui-free), com as regras numeradas de `queue.md` citadas nos doc comments.

### Produces (nomes vinculantes, todos presentes)

`crates/engine/src/queue.rs` (reescrito, 1095 linhas):
- `pub struct Track { id: u64, title: String, artist: String, duration_secs: u32, isrc: Option<String>, artist_ids: Vec<u64> }` — leve, sem manifesto.
- `pub enum Origin { Context, Queued }`; `pub enum Start { Beginning, Track(Track), Index(usize) }`; `pub enum Advance { Track(Track, Origin), NeedAutoplay }`; `pub enum RepeatMode { Off, Context, Track }`.
- `pub struct QueueView { context_uri: String, current: Option<Track>, queued: Vec<Track>, next_up: Vec<Track> }`.
- `pub struct Queue` com os campos do recon: `context_uri: Option<String>`, `context`, `order: Vec<usize>`, `pos: Option<usize>`, `queued: VecDeque<Track>`, `current: Option<(Track, Origin)>`, `shuffle`, `repeat`, `rng: StdRng`, `seen: Dedupe` (STUB por id — T2 troca por ISRC/título±2s), `partial: Option<usize>`, `cleared: VecDeque<Track>` (≤ `CLEARED_KEPT = 500`).
- `pub struct BlockedSet { tracks: HashSet<u64>, artists: HashSet<u64> }` com `pub fn hit(&self, track: &Track, artists_of: &[u64]) -> bool`.
- Métodos com as semânticas das regras: `load(context_uri, context, start, blocked)`, `extend_context(tracks)`, `place(tracks, id, at)`, `advance(ended, blocked) -> Advance`, `peek(blocked)`, `previous() -> Option<(Track, Origin)>`, `add(Track)`, `skip_context(id, occurrence) -> bool`, `clear_queued()`, `set_shuffle(bool)`, `set_repeat`, `skip_upcoming(id)` (pub(crate), pré-carga com recusa definitiva), `known(id)` (r. 8, re-add pós-Clear), `view(limit, blocked)`, accessors (`current`, `origin`, `context_uri`, `shuffle`, `repeat`) e `Queue::seeded(seed)` para testes.

`crates/engine/src/source.rs`: `pub trait Resolver: Send + Sync { fn resolve(&self, track: &Track) -> Result<ManifestSpec, FetchError> }` — a costura que o app implementa sobre `playback_info`; `spawn_load`/`feed` agora tomam `&ManifestSpec`. **`PlayRequest` foi removido** (morre com o fluxo resolve-tudo-antes, como o ruling manda).

`crates/engine/src/player.rs`:
- `Command::Load { context_uri, tracks, start }` substitui `Play { queue, index }`; novos: `AddToQueue(Track)`, `ClearQueue`, `RemoveFromQueue { id, occurrence }`, `Shuffle(bool)`, `Repeat(RepeatMode)`, `SetBlocked(BlockedSet)`; ficam `Next/Prev/Pause/Resume/Stop/Seek/SetVolume`.
- `Event::QueueChanged(QueueView)` emitido em TODA mutação da fila (Load, AddToQueue, ClearQueue, RemoveFromQueue, Shuffle, Repeat, SetBlocked, e cada advance/previous — o painel é T10).
- `start_engine(factory, fetch, resolver, on_event)` ganha o resolver; a thread do motor toca `Advance::Track` resolvendo o manifesto NA HORA; resolução transitória segura a faixa (hold resolve de novo no backoff — `Hold.manifest: Option`), definitiva pula (mesma política do fetch de bytes). Pré-carga gapless por `queue.peek(blocked)`; adoção do slot quando é a mesma faixa (id); recusa definitiva da pré-carga consome a linha (`skip_upcoming`). `Engine.blocked: BlockedSet` guarda os bloqueios e os passa ao modelo (a fila é pura).

### Adaptação mecânica do app (mesmo commit — veredicto abaixo)

`crates/app/src/player.rs`: `play_ids` resolve metadados (catálogo + `playbackinfo` — mantém `actual_quality` visível e a política pular-e-continuar) e manda `Command::Load { context_uri: "list:<ids>", tracks, start: Start::Beginning }`; `TidalResolver` implementa `Resolver` sobre `api.playback_info` no runtime tokio da F1 (mapeia 429/5xx/Network → Transient, resto → Permanent — a mesma política do `TidalFetcher`); `apply` ignora `QueueChanged` (painel é T10). `Player::with_parts` não mudou de assinatura — o resolver é construído dentro de `start` sobre o slot da API, e todos os testes do app (82) passam sem alteração.

## 2. Evidência de TDD (RED → GREEN)

- **Passo 1 (testes primeiro):** os 11 testes vinculantes foram escritos ANTES da implementação, contra a superfície de tipos com corpos `todo!()` citando a regra. RED real em runtime (não só erro de compilação):
  - `nix develop -c cargo test -p tidalgpui-engine` → **38 falhos**, todos `panicked ... not yet implemented: regra 6/13 + §21-44...` / `regra 13/1...` (35×load, 3×view); 22 testes F2 que não tocam o modelo já passavam.
  - **GREEN:** implementados os corpos → 60/60 lib + 4 doc. Ajustes de TESTE (não de semântica) no caminho: expectativas `by(id, artists)` em dois testes de bloqueio (comparavam com `track()` sem artist_ids) e `set_shuffle(true)` faltando em `shuffle_holds_each_track_id_once`.
  - **2 bugs reais achados pelo vermelho/verde:** (a) `begin_track` não marcava `Playing` antes da resolução — hold de resolução em motor Idle nunca retomava (testado por `resolver_transient_holds_the_track`); (b) corrida do despertar do hold: `Held` era emitido ANTES de `schedule_retry`, então o teste podia adiantar o relógio sem o prazo registrado (1 flake observado; corrigido registrando o despertar antes do evento — a F2 tinha a mesma corrida latente).
  - Flakes de corrida comando-vs-fim-natural (~15 ms com pace de 1 ms) sob carga paralela: os testes novos de fila usam `SLOW_PACE` (20 ms/write, o mesmo padrão dos testes do app); 25+ execuções consecutivas verdes.

### Mapeamento regra → pino (nomes vinculantes em negrito)

| Regra queue.md | Teste | Onde |
|---|---|---|
| r. 3 (começar sai da fila) | **start_consumes_the_row** | player_tests (via `QueueChanged`) |
| r. 2/3 (fila manual 1ª; duplicatas; cópia sai) | **queued_first_and_started_leaves** | player_tests |
| r. 6/7 (load mantém manual; Clear só manual) | **load_keeps_queued_and_clear_removes_only_them** | player_tests |
| r. 4 (Next remove na hora) | **next_removes_top_row_immediately** | player_tests (ordem QueueChanged < Started provada por `seen()`) |
| r. 5 (tocar linha: de cima saem, de baixo ficam) | **skip_to_row_drains_above_keeps_below** | player_tests (via `Start::Index` — ver preocupações) |
| Previous recua / volta no Repeat all | **previous_steps_and_wraps** | player_tests |
| Repeat track só no fim natural | **repeat_track_only_on_natural_end** | player_tests |
| Repeat all dá a volta (e aparece no Next up) | **repeat_context_wraps** | player_tests |
| duplicata começa na linha clicada (§39-41) | **duplicate_starts_at_clicked_occurrence** | player_tests (`Start::Index` em [1,2,1,3]) |
| páginas juntam na ordem (§28-30) | **page_merges_in_order** | queue.rs (não há comando p/ extend_context; unitário) |
| r. 13 (sem nomeada, 1ª desbloqueada; nomeada toca; painel omite) | **unnamed_start_skips_blocked** | player_tests (SetBlocked + Load) |

Pinos extras (não vinculantes): `resolver_transient_holds_the_track` + `resolver_permanent_skips_to_next` (a costura nova), `place_puts_the_early_started_row_in_its_clicked_place` + `repeat_all_does_not_wrap_a_partial_context` (§21-44/§38-39), `skip_context_takes_one_upcoming_occurrence` (r. 11 parcial), `blocked_are_passed_over_and_omitted_but_not_removed`, `named_start_plays_even_when_blocked`, `repeat_all_skips_blocked_and_needs_autoplay_when_all_blocked` (r. 13), `shuffle_leads_with_the_playing_song_and_unshuffles_back` (r. 8), `shuffle_holds_each_track_id_once` (stub dedupe), `clear_stashes_the_songs_for_readding` (r. 7/8), `previous_from_a_queued_song_goes_back_to_the_context`. Todos os testes F2 existentes (gapless, hold, DASH, seek, volume, posição, Debug sem URL) foram portados para `Load` + `FakeResolver` e passam.

## 3. Verificação

- `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui` → **ok: 60 + 4 (engine), 82 (app); 0 falhas.**
- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt --all --check; clippy --workspace --all-targets -D warnings; cargo test --workspace inteiro verde).
- Suite executada 25+ vezes para estabilidade (após as correções de corrida): sem flakes.

## 4. Arquivos

- Reescritos: `crates/engine/src/queue.rs`, `crates/engine/src/player.rs`, `crates/engine/src/player_tests.rs`.
- Modificados: `crates/engine/src/source.rs` (Resolver + spawn_load por manifesto; PlayRequest removido), `crates/engine/src/lib.rs` (re-exports), `crates/engine/Cargo.toml` (`rand` — já era dependência do workspace), `crates/app/src/player.rs` (adaptação mecânica).

## 5. Auto-revisão (pontos que eu mudaria/olharia)

1. **`view` desvia da assinatura literal do plano** (`view(&mut self, limit)` → `view(&self, limit, blocked)`): a semântica r.13 exige filtrar bloqueadas e o modelo é puro — os bloqueios não moram na fila. Ledgerado.
2. **`partial: Option<usize>` guarda o índice no contexto** da faixa começada cedo; marcado por `load` quando o começo é NOMEADO e o contexto é só ela. Um load nomeado num contexto de uma faixa genuína + Repeat all não dá volta até um `place` — inalcançável pelo app hoje (não há UI de repeat; o app nunca nomeia começo), e o fluxo de páginas/carregamento é T3. Ledgerado.
3. **r. 5 pinnada por `Start::Index` no contexto**: o clique em linha de *Playing next* não tem comando ainda (precisa do painel, T10); `RemoveFromQueue` cobre *Next up* (r. 11 parcial) — o X da fila manual vem com o painel. Ledgerado.
4. **Duplicidade de `playbackinfo` no app** (up-front para `actual_quality` + sob demanda no resolver): placeholder documentado; a ligação completa (só catálogo no play, um playbackinfo por faixa) é tarefa posterior da fase. O `isrc` fica `None` (o catálogo não traz — "add isrc to the app's builder later").
5. `advance` no ramo da volta usa `unwrap_or(0)` como rede de segurança (paridade com o TidalFast — `next_position` já garante uma desbloqueada quando `wraps`).
6. `previous()` não considera bloqueadas (paridade TidalFast: Previous alcança uma bloqueada — "nada é removido"); regra 13 fala de "vez" de tocar, não de navegar para trás. Fica como questão para T10/T7 revisarem com o painel de pé.

## 6. Regras do queue.md: pinnadas vs. adiadas

- **Pinnadas agora (T1):** 1 (ordem/QueueChanged), 2 (add/duplicatas), 3 (começar sai; bloqueada enfileirada sai), 4 (Next na hora), 5 (núcleo — via Start::Index), 6 (load mantém manual), 7 (Clear só manual + stash), 8 (mudanças imediatas; known/re-add), 11 (parcial: skip_context de Next up, ocorrência, volta do Repeat all), 13 (bloqueios como parâmetro: começo desbloqueado, nomeada toca, passadas na vez, painel omite, tudo-bloqueado → autoplay).
- **T2:** shuffle de verdade (Fisher-Yates, cada GRAVAÇÃO uma vez — ISRC/título±2s, explicit/clean), memória de recentes, intercalar de páginas no shuffle, volta reembaralhada do Repeat all, autoplay (`continue_with`/estação), r. 12 é local (plugin — N/A).
- **T3:** r. 9 (sessão/snapshot/restore), `step_while_loading`/`hold_for_context` no motor (§33-44), hold de rede fora não pula (política F2 já vale no fetch).
- **T7/T10/T14:** r. 10 (drag reorder do painel), X de *Playing next*, r. 14 (ContentFilter), o "Playing from"/History do painel.

## 7. Preocupações

- O app faz `playbackinfo` duas vezes por faixa até a ligação completa (acima, §5.4) — custo de rede aceitável para o placeholder, já documentado no commit.
- Contexto do app é sempre `"list:<ids>"` até a tarefa que liga contextos de verdade (playlist/álbum) — "Playing from" mostrará a lista genérica.
- `Advance::NeedAutoplay` hoje termina a fila (QueueEnded); a rádio que responde é T2 — o comportamento é o da F2, sem regressão.
