### Task 5: `app`: play report (N3, Mistral Large 4)

**Files:** Create `crates/app/src/play_report.rs`; Settings ganha `report_plays: bool` (`#[serde(default)]` = true — ruling).

**Interfaces:**
- Porta o modelo do recon §6: eventos `playback_session` v2 (payload + MessageBody + Headers por lá; `app-name: TidalGPUI`); `POST ec.tidal.com/api/event-batch` form SQS ≤10; 401 → 1 refresh; lote com falha segura tudo 30 s→30 min; fila em disco (`play-reports.json` + `listens.jsonl` local sempre), backoff por evento 30 s→6 h ≤16 tentativas, idade máx 14 dias; flush 30 s e no quit; per-conta (troca de conta não mistura); regra de stream ≥30 s ou metade; `completed` com a folga do crossfade; setting OFF descarta a fila não enviada; token nunca logado; vídeos fora.
- Endpoint via `TidalApi` (novo `post_form` interno no crate tidal — sem URLs em log).
- [ ] **Step 1: Testes (server local):** `events_batched_max_ten`, `thirty_second_rule_counts`, `seek_creates_stop_start`, `setting_off_drops_queue`, `per_account_queue`, `video_never_reported`. **Step 5: Commit** `feat(app): play report com fila em disco`.

