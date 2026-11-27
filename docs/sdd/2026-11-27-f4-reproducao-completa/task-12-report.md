# Task 12 — letras sincronizadas com LRCLIB + página de rádio: relatório

Status: **implemented** (2 commits em `main`). Verificação final `check.sh` em curso ao redigir; resultado abaixo.

## Commits

- `3e1208d` `feat(app): letras sincronizadas com LRCLIB`
- `7eae32c` `feat(app): página de rádio`

## O que foi entregue (lei do brief)

**`crates/app/src/lyrics.rs` (novo, 1231 linhas)** — módulo autocontido, nenhum tipo GPUI na camada de fetch (só dados + async):
- `LyricsService`: TIDAL primeiro (`TidalApi::lyrics`), depois LRCLIB `/get` exato → `/search` com o score da referência (título solto obrigatório, artista +1000, deriva ≤30 s senão rejeita, proximidade +≤300, sincronizada +200/corrida +50).
- Cache em disco de 30 dias, chave `sha1(artist|title|album|duration_ms)` (crate `sha1`, já no lock — adicionado às deps do workspace/app, nenhuma crate nova na árvore), escrita atômica via `desktop_platform::fs::write_atomic`. `read_cache_at`/`is_expired` recebem o relógio (fake clock nos testes); `with_retry_delays` curto nos testes.
- Retry transitório [2 s, 5 s] honrando `Retry-After` ≤ 10 s; 429/500/502/503/504/timeout/conexão = transitório; 404/400 = sem letra; transitório nunca é cacheado. Cliente reqwest próprio, sem tokens do TIDAL; logs só com host+caminho (nunca a query).
- Ajudantes puros da UI: `active_line` (última `at_ms ≤ heard`), `heard_position` (position − atraso), `seek_secs_for_line`, `transition_lit` (.46 s após 90 ms), `LineStyle` (.9/.55 → 1/1), `FollowSpring` (ω=11, passo máx 1/30 s, para a 0.5 px/8 px·s⁻¹, mão ≥2 px), `FollowState` (following/pausa/Resume/click→seek) — o spring e a máquina de pausa da referência, sem a mecânica egui.

**Aba Lyrics sincronizada (`shell/now_playing.rs`)** — trocou o bloco estático:
- Linha ativa = última `at_ms ≤ heard` (atraso de saída 0: a posição do motor já é a ouvida); ♪ nas linhas vazias com carimbo; instrumental mostra "Instrumental" (a aba segue escondida para instrumental, como antes).
- Seguidor: `FollowState` + `ScrollHandle`; alvo = topo da linha a 25% da vista; primeira colocação imediata; `request_animation_frame` enquanto o spring desliza ou a próxima linha chega em <500 ms (o tique de 250 ms cobre o resto).
- Escala via tamanho do texto 18→20 (.9→1) + opacidade .55→1, `with_animation` de 550 ms com os 90 ms de atraso e easing de saída; penumbra por distância (0/.3/.7/1.2 px → ×0.1).
- Rolagem manual ≥2 px pausa (`on_scroll` + detetor de deriva da barra); botão "Sync Lyrics" (≥768 px de janela) retoma; clique na linha com carimbo → `Player::seek` + retoma.
- `rtl` alinha os versos à direita (o shape bidi é do text shaper).
- Painel lateral do TidalFast **não** portado: a aba cobre a necessidade (decisão registrada; o brief permitia pular com nota).

**`shell/pages/radio.rs` (novo) + `Player::play_station` + resposta ao `NeedAutoplay`:**
- Herói kind "Radio", nome "{seed name} Radio" (nome via `track`/`artist`), byline "Based on this track/artist" (artista linka `Route::Artist`; faixa não tem página — texto sem link, como a referência), capa da semente, contagem + duração; Play (pill) + Reload.
- Play toca a estação como CONTEXTO: `Command::Load { context_uri: "tidal:station:<seed>", tracks, start: Beginning }` com as faixas da página (filtro de conteúdo aplicado; manifestos resolvem na vez, pela costura `Resolver`).
- Reload mantém as antigas até a nova chegar (`RadioPageState`: `start_reload`/`apply_new` com guarda de geração; falha no refresh mantém as antigas + aviso em linha).
- **Save radio → playlist pulado**: o crate `tidal` não tem `create_playlist` nesta fase (sem botão; nota explícita).
- Auto-append: engine emite `NeedAutoplay` e o app **ignorava** (a lei dizia "o engine já continua estações" — verificado falso: `load()` desliga o autoplay e só `ContinueWith` religa). Implementado `Player::answer_autoplay`: `track_radio(seed, 50)` → `ContinueWith { station_uri: tidal:station:track:<id> }` com guarda de geração (play novo descarta a resposta) + metas para a barra. Sem API/faixas, a fila encerra como antes.

## Evidência TDD (Step 1)

8 testes do brief, todos passando (`cargo test -p tidalgpui --bin tidalgpui`):
- `lyrics::tests::lrclib_get_then_search_fallback` (fake local de lrclib.net: `/get` 404 → `/search` escolhe; `/get` cheio nem chama a busca)
- `lyrics::tests::cache_hits_and_expires` (acerta sem rede; 29 d vale, 31 d expira — relógio falso via `read_cache_at`)
- `lyrics::tests::transient_not_cached` (3×503 → `lyrics-service-busy`, 3 tentativas, nada gravado)
- `lyrics::tests::active_line_follows_position` (+ `heard_position`, sem sincronia → None)
- `lyrics::tests::manual_scroll_pauses_and_sync_resumes` (≥2 px pausa, Resume coloca imediato, deriva da barra pausa)
- `lyrics::tests::click_line_seeks` (com carimbo → seek + segue; sem → None)
- `shell::pages::radio::tests::radio_page_plays_station_context` (`play_station` → `queue_view.context_uri == tidal:station:track:7`)
- `shell::pages::radio::tests::radio_reload_keeps_old_until_new` (mantém antigas, geração velha descartada, falha mantém)
- Extras: `player::tests::need_autoplay_answers_station_context` (exaustão → estação toca a faixa 101), `lyrics::tests::line_transition_timing`, `radio::tests::station_naming_and_uri`.

## Verificação (Steps 2–4)

- `cargo test -p tidalgpui`: **153 passed, 0 failed** (todos os 9 testes da Task 12 + resto do binário).
- `cargo clippy --workspace --all-targets -- -D warnings`: limpo.
- `scripts/check.sh` (dentro de `nix develop`; fora dele o link falha por falta de `-lxcb` — ambiental): **EXIT:0 no estado comitado** (14 suítes `ok`, 0 falhas). No caminho, uma rodada deu EXIT:101 só por `queue_session::tests::missing_saved_track_skips_to_context_next` ("condição não chegou em 30s" sob carga total — flake pré-existente da Task 9, nenhum arquivo dela tocado aqui; passa isolado em 0.23 s). Vereditos: tudo da Task 12 sempre verde.
- `nix build .#default`: **EXIT:0**. Nota: o nix só copia arquivos tracked pelo git — os arquivos novos precisaram de `git add` antes do build (o E0583 inicial era isso, não código).
- Smoke `timeout 8 ./target/debug/tidalgpui`: **101** em vez de 124 — sem display/GPU no contêiner (Wayland ausente; via X11 chega a `Failed to create surface`). O app inicializa por completo até a criação da janela (runtime, sessão, player sem pânico); limitação ambiental, sem regressão.

## Arquivos

- Novo: `crates/app/src/lyrics.rs`, `crates/app/src/shell/pages/radio.rs`
- Alterados: `crates/app/src/shell/now_playing.rs` (aba Lyrics sincronizada), `crates/app/src/player.rs` (`position_secs`, `is_playing`, `play_station`, `answer_autoplay` + `AUTOPLAY_LIMIT`), `crates/app/src/player/tests.rs` (teste autoplay), `crates/app/src/shell/mod.rs` + `pages/mod.rs` (dispatch `Route::Radio`), `Cargo.toml`/`crates/app/Cargo.toml` (`sha1`), `main.rs` (`mod lyrics`), `Cargo.lock`.

## Self-review

- Geração: respostas de faixa anterior descartadas (guarda existente reutilizada no fetch de letras e no reload/refresh da rádio e no autoplay).
- Segredos: LRCLIB via reqwest sem auth; nenhum log com query/token/URL assinada (só `lrclib host+path` em transitórios e `debug` no cache).
- Strings de UI em inglês ("Radio", "Based on this artist", "Sync Lyrics", "Refreshing station…", "You're offline", avisos "the … failed/crashed"); comentários do repo em PT, como o entorno.
- Sem dependência nova na árvore (`sha1` já estava no lock).
- Divergências conscientes da referência: escala via tamanho de texto (GPUI sem transform), penumbra em vez de blur, alvo do spring aproximado por altura de linha 40 px, Sync sempre visível quando pausado (com gate 768 px), sem painel lateral, sem Save (sem `create_playlist`), autoplay respondido no app (a lei supunha o engine — corrigido com guarda de geração).

## Concerns

1. Smoke 101 vs 124: ambiental (sem superfície GL no contêiner); o binário chega intacto à criação da janela.
2. `queue_session::missing_saved_track_skips_to_context_next` flakou 1 de 4 rodadas completas ("condição não chegou em 30s" sob carga). Passa isolado (0.23 s); arquivos da Task 9 intocados aqui; o `check.sh` final no estado comitado deu EXIT:0.
3. Posição ouvida usa atraso de saída 0 (a posição do motor já é a ouvida); se o backend reportar latência no futuro, passar em `heard_position`.
4. Próxima fase (F7): `player.play_station` filtra explícito/IA mas não cinza as linhas (a tabela da rádio não consulta `row_greyed`); queixa menor de Review Focus 1.
