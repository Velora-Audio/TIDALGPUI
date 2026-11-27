### Task 7: `app`+`tidal`: bloqueios e filtro de conteúdo (N3, Mistral Large 4)

**Files:** Create `crates/app/src/blocks.rs`; `tidal/src/collection.rs` (blocks CRUD); Settings `allow_explicit/allow_ai` (`#[serde(default = true)]`).

**Interfaces:**
- `tidal`: `block_track/unblock_track/block_artist/unblock_artist/blocked_lists` (`users/{id}/blocks/...`).
- `app`: state machine otimista (wanted/in_flight/confirmed; uma escrita por artista; falha restaura; leitura 1×/sessão com retry 30 s) → `BlockedSet` p/ o engine (`Command::SetBlocked`); "Don't play this" no player bar; diálogo Settings > Blocked (Artists/Songs + Unblock, linha oculta durante in-flight); vídeos nunca bloqueados.
- Filtro de conteúdo (regra 14): `ContentFilter { explicit, ai }` aplicado no que o app resolve E no que entra na fila; faixas barradas: cinza nas listas, fora do play/shuffle/queue-add.
- [ ] **Step 1: Testes:** `optimistic_block_skips_and_restore_on_refusal`, `blocked_never_autoplays`, `unnamed_start_skips_blocked`, `explicit_filter_greys_and_skips`. **Step 5: Commits** `feat(app): bloqueios otimistas` + `feat(app): filtro de conteúdo`.

