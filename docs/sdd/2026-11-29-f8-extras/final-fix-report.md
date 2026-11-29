# Final fix report — F8 Task 1 (vídeo: resolver o stream)

Contexto: `task-1-report.md` (trilha de vídeo + tela + PiP + cards com play).
Faltava: tocar um vídeo não resolvia stream algum — sem `video_playbackinfo`.

## Fix T1 (Muse)

### O que foi feito
Portado `video_playback_info` do TidalFast (reescrito, nunca copiado) para
`crates/tidal`: `TidalApi::video_playbackinfo(&VideoId) -> VideoStream` (GET v1
`videos/{id}/playbackinfopostpaywall`, `videoQuality=HIGH`, `playbackMode=STREAM`,
`assetPresentation=FULL`). O DTO (`VideoPlaybackInfoDto::into_stream`) espelha o
`into_manifest` do áudio: EMU/BTS vira `{urls do mestre HLS, container "hls",
codec}`, DASH vira `{container "mp4", codec do MPD, mpd}`; `encryptionType != NONE`,
`keyId` ou `drmData` → `StreamProtected` ANTES de qualquer URL; DASH com
`ContentProtection` → `StreamProtected`. `model::VideoStream` com `Debug` que
redige URLs assinadas e o MPD, como o `PlaybackManifest`.

Desvio documentado da referência: ela recusava todo DASH de vídeo; aqui o DASH
limpo passa, porque a trilha de vídeo do engine o toca (com a própria recusa de
`ContentProtection`).

Fio no app (`Player::play_video`, geração-guarda como o áudio): marca o vídeo,
resolve o manifesto; DASH limpo carrega `ManifestSpec::Video{mpd}` no motor num
contexto `tidal:video:{id}` de uma faixa (meta/título/capa, `Loading`, report
`Loading`); HLS resolvido avisa `Couldn't play {título}` (som TS não decodifica
nesta fase — limite honesto, tela/PiP seguem); protegido avisa sem baixar nada;
sem sessão avisa. `LibraryResolver` ganhou o conjunto de ids de vídeo: resolve
pela rota de vídeo (inclusive nas retentativas do hold), nunca pela de faixas
nem pela loja; o id sai do conjunto no `Finished`/`Skipped`. Report usa URI
`tidal:video:{id}` (guarda `is_video_uri` já cobre: sem upload, sem biblioteca).

### Testes (vermelho antes)
Vermelho gravado: `video_playbackinfo` inexistente (E0599 ×3) no tidal;
`condition timed out` no app (motor nunca recebia `Load`).
- `video_playbackinfo_maps_url_and_container` (tidal, test_server): EMU mapeia
  URL + `hls`/`hls`, query params do player, `Debug` sem token/host; DASH mapeia
  `mp4` + codec do MPD, `mpd` presente, `urls` vazio.
- `video_drm_refused_without_url` (tidal): EMU FAIRPLAY e MPD com
  `ContentProtection` → `StreamProtected`, erro sem URL/host, 2 requisições
  (nada baixado).
- `video_card_play_resolves_and_starts` (app): MPD falso (init + 25 segmentos
  do `frag.mp4` via fetch em memória) → dois plays seguidos, o segundo vence
  (guarda de geração); `Playing{id do vídeo 2}`, `position_secs() > 0`,
  fetch com init + segmentos, `current_video` no vídeo 2.
Totais: tidal 218 ok; engine 154 ok; app 412 ok; `check.sh` → 0 (14 suítes);
clippy `-D warnings` → 0; `nix build` → 0 (após 1 flake de timing em
`session::tests::restore_with_valid_grant_signs_in` no sandbox — passa local e
no rebuild, sem relação com o fix); fumaça isolada → 124.

### Limites e fumaça
- HLS real resolve + valida DRM, mas o som não toca (sem demux TS→AAC no
  engine): `Couldn't play {título}`. Próximo passo seria a trilha TS do engine.
- Fumaça: mesa Wayland real; `XDG_RUNTIME_DIR` real (o temp escondia o socket
  `wayland-0` → panic 101, como no T1); dados/config/cache/state em temp; slot
  `tidalgpui` sem colisão → 124. Apenas warnings benignos (desktop-database,
  fonte do sistema).

## Fix B — round B da revisão final (F4, F5, F7, F10, F8)

Escopo respeitado: `player.rs`, `shell/pages/video.rs` e suas provas ficaram
com o agente paralelo. Nenhum token, URL assinada ou caminho de usuário foi
registrado nos logs ou nas mensagens.

### F4 — `video(id)` e a rota própria (865e9e3, 44fb037, b0f595a)
`TidalApi::video(VideoId)` faz `GET v1/videos/{id}` e devolve `model::Video`
(título, artistas para o subtítulo, capa, duração e data) — espelha o
`convert::video` do TidalFast sem copiar. No armazenamento de páginas,
`Route::Video(id)` entrou em `has_page`/`fetch_page`, virou
`PageData::Video(VideoData)` e é buscado por `api.video(id)` com a geração
usual da loja: resposta velha é descartada e reabrir a rota pronta não refaz
o pedido. Nenhuma chamada à rota de faixas acontece. Dois `match` exaustivos
de lista de faixas ganharam o braço `Video` só para compilar.
**Não implementados, como follow-ups documentados:** seleção de qualidade de
vídeo (`engine::VideoQuality`/`choose` seguem sem uso em runtime e sem
ajustes) e `similar_videos` (aba "Similar videos"). Desvio mantido: manifesto
não-base64 cai em texto cru (`dto/playback.rs:192`); DASH limpo é aceito.

### F5 — URL de update squattable (31ace86)
`RELEASES_URL` foi removido: o endereço vem só de `update_url` das
configurações (padrão `None`). `install(None, cx)` não publica o global
`updates::shared`, então os controles de Ajustes e do What's New somem;
`Updates::check` também devolve sem sair de `Idle` se não há URL. Nada é
chamado automaticamente: a única checagem continua sendo o clique, e o teste
existente `update_check_reports_new_version` revalida que nenhum GET sai na
abertura. Segue pendente documentar o endereço real em `docs/packaging.md`
(que ainda cita o símbolo removido) quando o repositório existir.

### F7 — HLS limpo (3539049)
`MediaPlaylist.encrypted` (nunca escrito) e a checagem morta saíram;
`Variant`/`HlsSegment` têm `Debug` manual que redige a URL assinada;
`parse_master` agora devolve `Result` e recusa qualquer
`EXT-X-SESSION-KEY` com `VideoError::Protected` antes de devolver variantes.

### F10 — uploads fora das pastas do app (63bafdf)
`add_files` passa a usar `acceptable_upload`: extensão aceita pelo TIDAL **e**
caminho (canônico, com `..`/`.` resolvidos e symlinks quando o arquivo
existe) fora de `AppDirs::state` e `AppDirs::cache`. Um `<sha>.bin` baixado e
renomeado para `.flac` dentro dessas pastas é recusado pela origem, não pela
extensão.

### F8 — AppRun (dc8aab5)
Removido o `export LD_LIBRARY_PATH`; o binário já tem `RUNPATH $ORIGIN/../lib`
e o export não vaza mais wayland/X11/dbus para `xdg-open` e afins.

### Testes — vermelho antes, verde depois
- `video_id_resolves_its_own_page_metadata`: E0599 `video()` inexistente
  (`/tmp/opencode/fixb-red-tidal.log`) → ok.
- `video_id_resolves_its_own_page`: E0599 `PageData::Video` inexistente
  (`/tmp/opencode/fixb-red-app.log`) → ok.
- `hls_session_key_refused` / `hls_debug_redacts_signed_urls`: E0599
  `expect_err` em `Vec<Variant>` (`/tmp/opencode/fixb-red-engine.log`) → ok.
- `update_check_hidden_without_url`: antes o global era publicado com `None`
  e o botão aparecia → ok.
- `uploads_refuse_app_dirs`: E0425 `acceptable_upload` inexistente
  (`/tmp/opencode/fixb-red-app.log`) → ok.

Verificação: `cargo test -p tidalgpui-tidal -p tidalgpui-engine -p tidalgpui`
→ 849 ok / 0 falhas (3 ignorados, soma das suítes); clippy
`--workspace --all-targets -D warnings` → 0; `scripts/check.sh` → 0 (após
`cargo fmt` separado em b0f595a); `nix build .#default -L` → 0; fumaça
isolada (XDG data/config/cache/state em temp, `XDG_RUNTIME_DIR` temp com
socket Wayland emprestado e slot próprio) → 124.

### Preocupações
- A tela `VideoView` continua lendo só `player.current_video_full()`; o
  `PageData::Video` recém-carregado ainda precisa ser consumido pela página
  (arquivo reservado ao agente paralelo). Sem isso, o deep link já busca os
  metadados na loja, mas a tela pode seguir vazia.
- `docs/packaging.md`, `crates/app/src/settings.rs` e relatórios antigos ainda
  citam `RELEASES_URL` (símbolo removido) — apenas texto, sem efeito em runtime.
- HLS/TS continuam sem demux e quadro: o vídeo segue como andaime, conforme
  F3; `parse_master` ainda não é chamado em runtime.

## Fix A (revisão final F8: F1, F2, F6, F9)

Commits: `93b1bc0` (F1), `196e9bd` (F2), `0d106a0` (F9), `d4c1212` (F6).

- **F1**: HLS/protegido/erro em `apply_video_resolved` mandam `Command::Stop`
  ao motor quando algo tocava (espelha `apply_resolved`) e só então avisam.
  HLS tem mensagem própria `player.video-not-supported` ("Video playback isn't
  supported yet" / "A reprodução de vídeo ainda não é suportada").
- **F2**: `clear_video` em todo play de áudio (ids, contexto, estação,
  autoplay, restore) — a tela de vídeo esvazia e o PiP fecha pela guarda de
  geração. Escolha: `current_track()` devolve `None` enquanto o id tocando é
  de vídeo (sem variante nova), então coração, atalho de like, faixa/letras do
  now playing e menu não agem sobre uma faixa do catálogo. A sessão de fila
  pula contextos `tidal:video:`.
- **F9**: com algo tocando, o vídeo entra na cabeça da fila manual
  (play-next) e o play pula para ele; o contexto do usuário fica intacto e
  retoma no fim — o mais próximo do "video + followers" do TidalFast sem fila
  própria de vídeos. Motor parado: carrega sozinho como antes.
- **F6**: PiP abre 400×225 centrado, `titlebar: None`, no topo; controles
  play/pause (comandos do player), voltar ao app e fechar; fecha quando áudio
  começa (via F2).

### Vermelho antes (reproduzido)
Worktree em `28a27ff` com só os testes novos (+ stubs de compilação: a chave
i18n e a assinatura `pip_window_options(cx)`): os 7 falham por asserção —
`video_refusal_stops_old_audio` (aviso genérico "Couldn't play…"),
`video_id_does_not_leak_into_track_namespace` (`Some(TrackId(113264))`),
`starting_audio_clears_video_and_closes_pip` (`Some(VideoId(113264))`),
`queue_save_skips_video_context` (contexto de vídeo salvo),
`video_play_keeps_queue` (`next_up` vazio, contexto `tidal:video:`),
`pip_window_is_small_and_on_top` (sem bounds/barra de título),
`pip_closes_when_audio_starts` (timeout: PiP preso).

### Verde (em worktree limpa no `d4c1212`)
`cargo test -p tidalgpui -p tidalgpui-engine`: app 449 ok (3 ignorados),
engine 154 ok; clippy `-D warnings` → 0; `scripts/check.sh` → 0;
`nix build .#default -L` → 0; fumaça isolada (XDG data/config/cache/state em
temp, nenhuma outra instância no slot `tidalgpui`) → 124.
