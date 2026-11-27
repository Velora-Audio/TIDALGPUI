### Task 4: `tidal`: rádio, letras e créditos (N2, GLM Flash)

**Files:** Modify `catalog.rs`/`search.rs`; Create `lyrics.rs`; fixtures.

**Interfaces:**
- `pub async fn track_radio(&self, id: TrackId, limit: u32) -> Result<Vec<Track>, ApiError>` (`tracks/{id}/radio?limit`); `pub async fn artist_radio(&self, id: ArtistId, limit)`; `pub async fn track_mix_id(&self, id) -> Result<Option<MixId>>` e `artist_mix_id` (`tracks/{id}/mix`) — semeá-los resolve.
- `pub async fn lyrics(&self, id: TrackId) -> Result<Option<model::Lyrics>, ApiError>` — OpenAPI `tracks/{id}/relationships/lyrics?include=lyrics`; `model::Lyrics { lines: Vec<LyricsLine { at_ms: Option<u32>, text: String }>, synced: bool, instrumental: bool, provider: Option<String>, rtl: bool }`; parse LRC (`parse_lrc` multi-carimbo, ordenado).
- `pub async fn track_credits(&self, id) -> Result<Vec<Credit>, ApiError>` (`tracks/{id}/credits`); `pub async fn album_track_credits(&self, id: AlbumId, offset, limit) -> Result<Page<TrackCredits>, ApiError>` (`albums/{id}/items/credits`; `TrackCredits { track_id, credits: Vec<Credit> }`).
- [ ] **Step 1: Testes:** `track_radio_maps`, `mix_id_resolves`, `lyrics_lrc_parses_multi_stamp`, `lyrics_404_is_none`, `instrumental_flag`, `track_credits_map`, `album_track_credits_paged`. **Step 5: Commits** `feat(tidal): rádio e mix` + `feat(tidal): letras e créditos`.

