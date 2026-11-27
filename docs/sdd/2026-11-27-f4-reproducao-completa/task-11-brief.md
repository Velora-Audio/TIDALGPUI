### Task 11: `app`: now playing com abas (N3, Mistral Large 4)

**Files:** Create `crates/app/src/shell/now_playing.rs` (+ backdrop); Modify `player_bar.rs` ("Don't play this", pill de formato `StreamFormat`).

**Interfaces:**
- Tela cheia deslizante sobre a barra; capa 720/682/572 conforme largura (constantes do recon §2), sombra, backdrop BLUR (capa 256px `blur(28px) saturate(1.3)`, giro 360°/min tocando + coast 30° na pausa, escala 1.18→1.26, fade .65s na troca) e opção COLOR do recon; abas **Similar** (cards Artist/Track Radio + "Suggested tracks" do track-radio, `Route::Radio`), **Credits** (roles + artistas como links + Released/Label), **Lyrics** (só se há palavras — abre a T12).
- [ ] **Step 1: Teste:** `now_playing_tabs_render_per_track` (com/sem letras). **Step 5: Commit** `feat(app): now playing com abas e fundo`.

