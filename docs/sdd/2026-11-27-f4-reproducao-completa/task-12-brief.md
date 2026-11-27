### Task 12: `app`: letras com sincronização + página de rádio (N4, GLM 5.3)

**Files:** Create `crates/app/src/lyrics.rs` (LRCLIB + cache 30 dias) + `shell/pages/radio.rs`; Modify `now_playing.rs`.

**Interfaces:**
- LRCLIB: `/get` exato → `/search` (score: título solto + artista+1000 + drift ≤30 s +200 synced), cache sha1 30 dias, retry transitório [2,5] s com Retry-After ≤10, nunca cacheia transitório.
- UI: linha ativa = última `at_ms ≤ position_ms`; escala .9/op .55 → 1/1 (.46s após 90 ms); spring ω=11; linha ativa a 25% do topo; scroll manual ≥2px pausa + botão Sync retoma; clique em linha → seek; ♪ em linha vazia; instrumental → "Instrumental"; side panel + aba fullscreen; `rtl` respeitado.
- Rádio: `Route::Radio(TrackId|ArtistId)` — hero "{name} Radio", byline "Based on this track/artist" linkando a semente, Play toca a estação como contexto, reload mantém as antigas até a nova chegar, Save radio → playlist.
- [ ] **Step 1: Testes:** `lrclib_get_then_search_fallback`, `cache_hits_and_expires`, `active_line_follows_position`, `manual_scroll_pauses_and_sync_resumes`, `click_line_seeks`, `radio_page_plays_station_context`. **Step 5: Commits** `feat(app): letras sincronizadas com LRCLIB` + `feat(app): página de rádio`.

## Saída da F4 (verificação do épico)

- `scripts/check.sh` → 0; testes de fila: TODAS as 14 regras com teste nomeado (mapear regra→teste no ledger).
- Fumaça ao vivo (autor): fila do `queue.md` (add-to-queue, skip, clear, shuffle, repeat, rádio na exaustão); now playing com letras seguindo; créditos; crossfade audível entre faixas de mesma taxa; bloquear uma faixa pula; play report chega ao ec.tidal.com (verificar com ajuste desligado por padrão? — ruling ON com toggle); restaurar sessão pausado.
- Revisão final com revisor fresco; veredito no ledger; apagar workspace SDD.
