# F4 Reprodução completa: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Tocar como o desktop do TIDAL: fila com TODAS as regras do `queue.md`, painel de fila e now playing, letras sincronizadas (TIDAL + LRCLIB), créditos completos, rádio com auto-append, crossfade, adaptativo, limiter, play report, bloqueios, filtro de conteúdo e edição de playlist com etag.

**Architecture:** o motor de fila puro (`Queue`: contexto + ordem + fila manual + shuffle/repeat/autoplay/blocked/recent) entra no `tidalgpui-engine`, dirigido por `Command`s novos, portado da estrutura do `talune`... do `TidalFast/queue.rs` (egui — reescrever para nossos tipos; o dele é a referência de regra). `tidal` ganha rádio/letras/créditos/etag. O `app` ganha persistência de sessão de fila, play report, bloqueios otimistas, edição de playlist e as telas (painel de fila, now playing, letras, rádio).

**Tech Stack:** o que já existe. Nada de dependência nova (verificar no pre-flight).

**Spec:** `docs/superpowers/specs/2026-11-26-tidalgpui-design.md` (roteiro linha F4). **Leis:** `labs/TidalFast/docs/_reference/queue.md` (as 14 regras, NUMERADAS — citar por número) + levantamento `/tmp/opencode/f4-recon-playback.md` (file:line de tudo).

## Global Constraints

- As da F3: nix, commits atômicos PT, direção de crates, geração em cada fluxo, segredos/URLs nunca em log/Debug, testes de rede só contra `test_server`, strings EN.
- **Fila é local**: sem controle remoto/Spirc (regras 11/12 sem plugin; "remove from queue" cobre).
- **Vídeo**: nunca bloqueado, nunca semente de rádio, não entra no play report (as isenções valem; a UI de vídeo é F8).
- **Bit-perfect**: volume 1.0 sem crossfade nem limiter de ganho (só `catch_overs`); crossfade e limiter se desligam em modo bit-perfect.
- Play report: token nunca logado; eventos por conta; vídeos fora; default LIGADO (paridade TidalFast) com ajuste p/ desligar — ruling.
- Antigravity desativado: N3 → `mistral/mistral-large-4`, N4 → `mistral/zai-glm-5-3`.

## Rulings da fase

- **Resolução sob demanda (mudança de arquitetura da F2)**: a fila guarda `Track` leve (id, título, artista, duração, isrc) SEM manifest; o engine ganha um seam `trait Resolver { fn resolve(&self, id: u64) -> Result<ManifestSpec, FetchError> }` chamado ao INICIAR cada faixa; o `app` implementa sobre `playback_info` (runtime, geração na entidade). O fluxo F2 "resolve tudo antes" morre junto do `Command::Play { queue, index }`.
- EQ é F7: o `processing` desta fase é volume → limiter (catch_overs) → saída, com gancho para o EQ entrar antes na F7.
- `audio_tap` NÃO é portado (Luna-only).
- Motion/backdrop: portar CONSTANTES e curvas (spin 360°/min + coast 30°, painel 334/8/r12, linhas 60px/capas 44px, spring ω=11), não a mecânica egui.
- Fila de reprodução persistida no `state` dir (desktop-platform paths); `recent_plays.json` ids+ISRCs só.

## Review Focus

1. **Regra 3 + 5**: faixa tocada sai da fila seja como começar; pular para uma linha drena as de cima e o contexto segue embaixo. Testes T1.
2. **Regra 9**: restaurar sessão recupera música+posição pausada, ordem do shuffle exata, fila manual com duplicatas; rede fora NÃO pula (espera). Testes T3.
3. **Shuffle toca cada gravação uma vez** (ISRC; senão título+artista±2 s) e evita recentes. Testes T2.
4. **Autoplay na exaustão**: rádio semeia pela última faixa, exclui últimas 100/bloqueadas/duplicadas; estação vira o contexto. Testes T2/T6.
5. **Resposta atrasada só completa linha** (regra 8): nunca apaga, nunca desfaz ação do usuário. Testes T1/T12.

---

### Task 1: `engine`: fila — modelo, ordem e avanço (N4, GLM 5.3)

**Files:** Rewrite `crates/engine/src/queue.rs`; Modify `player.rs` (Commands), `source.rs` (se preciso).

**Interfaces:**
- Porta a ESTRUTURA do `labs/TidalFast/src/tidal_engine/queue.rs` para nossos tipos (leia o recon §1; regra por regra de queue.md §106-226 é a lei): `Queue { context_uri, context: Vec<Track>, order: Vec<usize>, pos, queued: VecDeque<Track>, current: Option<(Track, Origin)>, shuffle, repeat: RepeatMode::{Off, Context, Track}, rng, seen: Dedupe, partial, cleared }`; `enum Origin { Context, Queued }`; `Start::{Beginning, Track(Track), Index(usize)}`; `Advance::{Track(Track), NeedAutoplay}`; `QueueView { context_uri, current, queued, next_up }` para a UI.
- Métodos com as semânticas das regras: `load(context_uri, context, start)` (mantém `queued` — regra 6; começa na primeira DESBLOQUEADA se sem faixa nomeada — r. 13), `extend_context` (páginas juntam; ordem inalterada), `place()` (linha clicada cedo assume seu lugar — §21-44), `advance(ended)` (natural: repeat-track replaya; senão `queued` (r. 3); senão próxima posição pulando bloqueadas; exaustão → `NeedAutoplay`; repeat-all dá a volta), `previous()` (fila→contexto; pos−1; volta no repeat-all; None = reiniciar), `add` (r. 2: duplicatas mantidas), `skip_context(uri, occurrence)` (r. 11), `clear_queued()` (r. 7, stash `cleared` ≤500), `view(limit)` (bloqueadas omitidas do painel — r. 13), `set_shuffle` (tocando lidera a nova ordem), `start_consuming_row`.
- `Command` novos: `Load { context_uri, tracks, start }` (start com `Index` = offset_row p/ duplicata clicada), `AddToQueue(Track)`, `ClearQueue`, `RemoveFromQueue { uri, occurrence }`, `Shuffle(bool)`, `Repeat(RepeatMode)`; o `Play { queue, index }` da F2 fica p/ compat ou é removido com os callers atualizados (decida e documente).
- [x] **Step 1: Testes que falham** (nomes do recon §1 — os pinos das regras): `start_consumes_the_row`, `queued_first_and_started_leaves`, `load_keeps_queued_and_clear_removes_only_them`, `next_removes_top_row_immediately`, `skip_to_row_drains_above_keeps_below`, `previous_steps_and_wraps`, `repeat_track_only_on_natural_end`, `repeat_context_wraps`, `duplicate_starts_at_clicked_occurrence`, `page_merges_in_order`.
- [x] **Steps 2–4:** FAIL → implementar → `cargo test -p tidalgpui-engine` PASS.
- [x] **Step 5: Commit** `feat(engine): fila com contexto e ordem`.

### Task 2: `engine`: shuffle, dedupe, recentes e autoplay (N4, GLM 5.3)

**Files:** Create `crates/engine/src/{dedupe.rs,recent.rs}`; Modify `queue.rs`, `player.rs`.

**Interfaces:**
- `Dedupe`: uma gravação por vez — por track id; senão ISRC; senão título normalizado + primeiro artista ± `SAME_LENGTH_MS = 2_000` (tags `[explicit|clean|…]` fora — porta dedupe.rs).
- `Recent`: memória persistida (`recent_plays.json` no dir de state passado por `EngineHandle`/factory-seam): `PER_CONTEXT=200`, `ALL=200`, `AUTOPLAY_WINDOW=100`, debounce 3 s, gravação atômica, ids+ISRCs só, arquivo corrompido → novo. Fisher-Yates inside-out nas junções de página (uniforme); janela de recentes no fim da ordem; `NO_REPEAT_WINDOW=50` no repeat-all.
- Autoplay: `advance` exaure → `NeedAutoplay`; `continue_with(tracks, station_uri)` troca o contexto p/ estação; `autoplay_fresh` (exclui bloqueadas, últimas 100 globais, duplicatas, a atual).
- [x] **Step 1: Testes:** `shuffle_plays_each_once`, `isrc_dedupe_across_merges`, `explicit_clean_same_recording`, `new_shuffle_avoids_recent`, `repeat_all_fresh_window`, `small_context_never_repeats_immediately`, `autoplay_filters_blocked_and_recent`, `continue_with_becomes_station_context` (+ uniformidade estatística no estilo do recon 1335-1383, versão enxuta).
- [x] **Step 5: Commits** `feat(engine): shuffle com memória de recentes` e `feat(engine): autoplay por estação`.

### Task 3: `engine`: sessão de fila e integridade (N4, GLM 5.3)

**Files:** Modify `queue.rs`, `player.rs`, `EngineHandle`; `crates/app` mínimo depois.

**Interfaces:**
- Snapshot/restore (regra 9): `EngineHandle::snapshot() -> EngineSnapshot { context_uri, order, pos, queued, current, shuffle, repeat }` + `Command::Restore(snapshot)`; restaurado PAUSADO na posição; rede fora segura a faixa (política F2 de hold já vale — alinhar `failed()` do recon: inacessível NÃO pula, posição mantida).
- Play/Space durante carregamento decide a faixa carregando (§34-44): `step_while_loading` — Next/Previous durante carregamento aplicam quando o contexto chega; nunca re-toca a anterior.
- [x] **Step 1: Testes:** `restore_resumes_paused_with_exact_order`, `played_not_replayed_after_restore`, `next_while_loading_applies_when_known`, `unreachable_holds_position_not_skips`.
- [x] **Step 5: Commit** `feat(engine): sessão da fila com restauração`.

### Task 4: `tidal`: rádio, letras e créditos (N2, GLM Flash)

**Files:** Modify `catalog.rs`/`search.rs`; Create `lyrics.rs`; fixtures.

**Interfaces:**
- `pub async fn track_radio(&self, id: TrackId, limit: u32) -> Result<Vec<Track>, ApiError>` (`tracks/{id}/radio?limit`); `pub async fn artist_radio(&self, id: ArtistId, limit)`; `pub async fn track_mix_id(&self, id) -> Result<Option<MixId>>` e `artist_mix_id` (`tracks/{id}/mix`) — semeá-los resolve.
- `pub async fn lyrics(&self, id: TrackId) -> Result<Option<model::Lyrics>, ApiError>` — OpenAPI `tracks/{id}/relationships/lyrics?include=lyrics`; `model::Lyrics { lines: Vec<LyricsLine { at_ms: Option<u32>, text: String }>, synced: bool, instrumental: bool, provider: Option<String>, rtl: bool }`; parse LRC (`parse_lrc` multi-carimbo, ordenado).
- `pub async fn track_credits(&self, id) -> Result<Vec<Credit>, ApiError>` (`tracks/{id}/credits`); `pub async fn album_track_credits(&self, id: AlbumId, offset, limit) -> Result<Page<TrackCredits>, ApiError>` (`albums/{id}/items/credits`; `TrackCredits { track_id, credits: Vec<Credit> }`).
- [x] **Step 1: Testes:** `track_radio_maps`, `mix_id_resolves`, `lyrics_lrc_parses_multi_stamp`, `lyrics_404_is_none`, `instrumental_flag`, `track_credits_map`, `album_track_credits_paged`. **Step 5: Commits** `feat(tidal): rádio e mix` + `feat(tidal): letras e créditos`.

### Task 5: `app`: play report (N3, Mistral Large 4)

**Files:** Create `crates/app/src/play_report.rs`; Settings ganha `report_plays: bool` (`#[serde(default)]` = true — ruling).

**Interfaces:**
- Porta o modelo do recon §6: eventos `playback_session` v2 (payload + MessageBody + Headers por lá; `app-name: TidalGPUI`); `POST ec.tidal.com/api/event-batch` form SQS ≤10; 401 → 1 refresh; lote com falha segura tudo 30 s→30 min; fila em disco (`play-reports.json` + `listens.jsonl` local sempre), backoff por evento 30 s→6 h ≤16 tentativas, idade máx 14 dias; flush 30 s e no quit; per-conta (troca de conta não mistura); regra de stream ≥30 s ou metade; `completed` com a folga do crossfade; setting OFF descarta a fila não enviada; token nunca logado; vídeos fora.
- Endpoint via `TidalApi` (novo `post_form` interno no crate tidal — sem URLs em log).
- [x] **Step 1: Testes (server local):** `events_batched_max_ten`, `thirty_second_rule_counts`, `seek_creates_stop_start`, `setting_off_drops_queue`, `per_account_queue`, `video_never_reported`. **Step 5: Commit** `feat(app): play report com fila em disco`.

### Task 6: `engine`+`app`: crossfade, limiter e adaptativo (N4, GLM 5.3)

**Files:** Create `crates/engine/src/{crossfade.rs,limiter.rs,adaptive.rs}`; Modify `player.rs`, `crates/app/src/player.rs`.

**Interfaces:**
- Crossfade: equal-power (sin/cos), ≤ `MAX_CROSSFADE_MS = 12_000` configurável; só em fim natural com próxima pré-carregada PRONTA; taxas iguais (diferentes = gapless seco); volume 1.0/bit-perfect → 0; skip manual derruba o `outgoing` (como o recon).
- Limiter: `catch_overs` (passthrough bit-exato abaixo do full scale; só overs do crossfade clampeados); mesmo ganho nos dois canais; look-ahead 8 ms, release 100 ms. Cadeia: anel → volume → limiter → saída. Config `crossfade_secs: u32` nas Settings (default 0 = desligado, paridade TidalFast default? — ver recon; documente o default escolhido).
- Adaptativo: `Meter` no buffer do engine (janelas 8 s, `KEEP 0.95`/`UP 0.85` após 2, stall desce ≥1); o engine EMITE `Event::QualitySuggestion(quality)`; o `app` aplica na RESOLUÇÃO DA PRÓXIMA faixa (nunca acima da pedida). Nada de troca no meio da faixa.
- [x] **Step 1: Testes:** `crossfade_equal_power_and_cap`, `crossfade_only_natural_and_equal_rate`, `bit_perfect_disables_crossfade`, `limiter_passthrough_below_full_scale`, `adaptive_suggests_down_on_stall`, `suggestion_never_above_requested`. **Step 5: Commits** `feat(engine): crossfade e limiter` + `feat(app): qualidade adaptativa entre faixas`.

### Task 7: `app`+`tidal`: bloqueios e filtro de conteúdo (N3, Mistral Large 4)

**Files:** Create `crates/app/src/blocks.rs`; `tidal/src/collection.rs` (blocks CRUD); Settings `allow_explicit/allow_ai` (`#[serde(default = true)]`).

**Interfaces:**
- `tidal`: `block_track/unblock_track/block_artist/unblock_artist/blocked_lists` (`users/{id}/blocks/...`).
- `app`: state machine otimista (wanted/in_flight/confirmed; uma escrita por artista; falha restaura; leitura 1×/sessão com retry 30 s) → `BlockedSet` p/ o engine (`Command::SetBlocked`); "Don't play this" no player bar; diálogo Settings > Blocked (Artists/Songs + Unblock, linha oculta durante in-flight); vídeos nunca bloqueados.
- Filtro de conteúdo (regra 14): `ContentFilter { explicit, ai }` aplicado no que o app resolve E no que entra na fila; faixas barradas: cinza nas listas, fora do play/shuffle/queue-add.
- [x] **Step 1: Testes:** `optimistic_block_skips_and_restore_on_refusal`, `blocked_never_autoplays`, `unnamed_start_skips_blocked`, `explicit_filter_greys_and_skips`. **Step 5: Commits** `feat(app): bloqueios otimistas` + `feat(app): filtro de conteúdo`.

### Task 8: `tidal`: edição de playlist com etag (N3, Mistral Large 4)

**Files:** Create `crates/tidal/src/playlist_edit.rs`; fixtures.

**Interfaces:**
- `pub async fn playlist_etag(&self, id) -> Result<(String, u32 /*len*/), ApiError>` (`playlists/{id}/items?limit=1&order=INDEX&orderDirection=ASC`, fallback `playlists/{id}`); `pub async fn add_tracks(&self, id, &[TrackId], to_index: Option<u32>)` (form, `onArtifactNotFound=SKIP`, `onDupes=ADD`, etag fresco, **1 retry em 412**); `pub async fn remove_tracks(&self, id, positions: &[u32])` (mapear uris→índices varrendo páginas em ordem, excluir do maior p/ baixo em chunks); `pub async fn reorder(&self, id, range_start: u32, insert_before: u32)`; capa custom: `set_playlist_cover(id, bytes)` (limite 256 KB base64 pós 640/480/320×q90-60, JPEG/PNG ≤8192²) via upload assinado.
- [x] **Step 1: Testes (server roteiriza 412):** `etag_add_with_412_retry`, `remove_maps_positions_desc`, `reorder_moves_range`, `cover_downscaled_to_fit`. **Step 5: Commit** `feat(tidal): edição de playlist com etag`.

### Task 9: `app`: persistência da sessão de fila (N2, GLM Flash)

**Files:** Create `crates/app/src/queue_session.rs`.

**Interfaces:**
- Regra 9 inteira no app: salvar no quit (e a cada troca de faixa? — TidalFast salva na saída; debounced 3 s) `queue.json` no dir state: snapshot do engine + fila manual + shuffle+ordem devidas + repeat + volume + now-playing aberto; iniciar o app NÃO toca (restaura pausado na posição); faixa salva que o TIDAL não tem mais → pula p/ a próxima do contexto; offline segura; sign-out apaga; per-conta.
- [x] **Step 1: Testes:** `quit_and_restore_paused_at_position`, `missing_saved_track_skips_to_context_next`, `signout_clears_queue_session`. **Step 5: Commit** `feat(app): sessão de fila persistida`.

### Task 10: `app`: painel de fila (N3, Mistral Large 4)

**Files:** Create `crates/app/src/shell/queue_panel.rs`; Modify `player_bar.rs` (botão Queue, drop-target).

**Interfaces:**
- Painel flutuante 334px, 8 da borda, r12, opaco; UMA área de rolagem: História (≤100, por último no fim, dim 0.55) → "Playing from" + Clear → linha tocando → "Playing next" + lixeira → "Next up from <context>"; `QueueFollow` (Playing from no topo até o usuário rolar); linha 60px/capa 44px; clique em Next-up pula (duplo clique ignora o 2º); cross remove (r. 11); drag reordena SÓ em Playing next (Next up nunca é alvo); fila vazia → drop no botão Queue da barra; "Save as playlist".
- [x] **Step 1: Testes:** `panel_click_next_up_skips_once`, `drag_reorders_playing_next_only`, `clear_removes_only_manual`, `history_click_replays_that_context`. **Step 5: Commit** `feat(app): painel de fila`.

### Task 11: `app`: now playing com abas (N3, Mistral Large 4)

**Files:** Create `crates/app/src/shell/now_playing.rs` (+ backdrop); Modify `player_bar.rs` ("Don't play this", pill de formato `StreamFormat`).

**Interfaces:**
- Tela cheia deslizante sobre a barra; capa 720/682/572 conforme largura (constantes do recon §2), sombra, backdrop BLUR (capa 256px `blur(28px) saturate(1.3)`, giro 360°/min tocando + coast 30° na pausa, escala 1.18→1.26, fade .65s na troca) e opção COLOR do recon; abas **Similar** (cards Artist/Track Radio + "Suggested tracks" do track-radio, `Route::Radio`), **Credits** (roles + artistas como links + Released/Label), **Lyrics** (só se há palavras — abre a T12).
- [x] **Step 1: Teste:** `now_playing_tabs_render_per_track` (com/sem letras). **Step 5: Commit** `feat(app): now playing com abas e fundo`.

### Task 12: `app`: letras com sincronização + página de rádio (N4, GLM 5.3)

**Files:** Create `crates/app/src/lyrics.rs` (LRCLIB + cache 30 dias) + `shell/pages/radio.rs`; Modify `now_playing.rs`.

**Interfaces:**
- LRCLIB: `/get` exato → `/search` (score: título solto + artista+1000 + drift ≤30 s +200 synced), cache sha1 30 dias, retry transitório [2,5] s com Retry-After ≤10, nunca cacheia transitório.
- UI: linha ativa = última `at_ms ≤ position_ms`; escala .9/op .55 → 1/1 (.46s após 90 ms); spring ω=11; linha ativa a 25% do topo; scroll manual ≥2px pausa + botão Sync retoma; clique em linha → seek; ♪ em linha vazia; instrumental → "Instrumental"; side panel + aba fullscreen; `rtl` respeitado.
- Rádio: `Route::Radio(TrackId|ArtistId)` — hero "{name} Radio", byline "Based on this track/artist" linkando a semente, Play toca a estação como contexto, reload mantém as antigas até a nova chegar, Save radio → playlist.
- [x] **Step 1: Testes:** `lrclib_get_then_search_fallback`, `cache_hits_and_expires`, `active_line_follows_position`, `manual_scroll_pauses_and_sync_resumes`, `click_line_seeks`, `radio_page_plays_station_context`. **Step 5: Commits** `feat(app): letras sincronizadas com LRCLIB` + `feat(app): página de rádio`.

## Saída da F4 (verificação do épico)

- `scripts/check.sh` → 0; testes de fila: TODAS as 14 regras com teste nomeado (mapear regra→teste no ledger).
- Fumaça ao vivo (autor): fila do `queue.md` (add-to-queue, skip, clear, shuffle, repeat, rádio na exaustão); now playing com letras seguindo; créditos; crossfade audível entre faixas de mesma taxa; bloquear uma faixa pula; play report chega ao ec.tidal.com (verificar com ajuste desligado por padrão? — ruling ON com toggle); restaurar sessão pausado.
- Revisão final com revisor fresco; veredito no ledger; apagar workspace SDD.
- Save radio/queue → playlist adiado até create_playlist (F5/F7).
