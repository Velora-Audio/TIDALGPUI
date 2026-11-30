# R5 — Player bar, blur, vídeo, saída de áudio, compacto/PiP, volume

Levantamento SOMENTE LEITURA dos itens 10, 13, 14, 15, 16 e 17 do pedido
(`/tmp/opencode/tidal-recon/pedido.md`). Base: capturas `..._120041.png`
(barra atual, transparente/errada), `..._120111.png` (barra certa),
`..._120313.png` (volume em popup vertical). Sem logs de runtime: em
`~/.local/state/tidalgpui/` há só `library/`, `queue/`, `offline/`,
`recent_plays.json`, `listens.jsonl.imported` — **nenhum diretório de logs**.

Convenções: "COMPROVADO" = lido no código citado; "HIPÓTESE" = inferência a
confirmar com teste manual. Todos os caminhos são relativos a
`/home/gusmunix/Developer/TidalGPUI/source`, salvo `labs/` e `/nix/store`.

---

## Item 10 — Vídeos não funcionam

### Sintoma
`Route::Video` abre a tela, mas o "quadro" é a capa estática; na maioria dos
casos aparece o aviso `VIDEO_NOT_SUPPORTED` ("Video playback isn't supported
yet", `crates/app/src/messages.rs:778`).

### Causa raiz (COMPROVADO, três camadas independentes)

1. **Sem decodificador de H.264 no workspace.** `crates/engine/src/video.rs:1-16`
   documenta o escopo: DASH-vídeo (init + segmentos), HLS (mestre/mídia) e TS
   (sincronia `0x47`/188 bytes, fatiamento) — tudo **demux/parse**, nenhuma
   função de decode, nenhum frame buffer, nenhuma dependência de
   ffmpeg/mpv/gstreamer/openh264 (`crates/app/Cargo.toml:31` só traz `image`,
   para o backdrop do now playing). O `AvClock` (`video.rs:349-374`) existe mas
   nada o alimenta com quadros.
2. **Sem apresentação de quadro.** `crates/app/src/shell/pages/video.rs:329`
   (`screen()`): *"a capa do vídeo (o GPUI não decodifica o quadro)"* — pinta
   `cards::cover_url` 960×540. Nenhum `RenderImage` de vídeo, nenhuma textura
   atualizada por relógio.
3. **HLS recusado por desenho; DASH só sai som.** Em
   `crates/app/src/player.rs:900-909` (`apply_video_resolved`): `mpd.is_none()`
   (caso HLS) → `Command::Stop` + `Notice(VIDEO_NOT_SUPPORTED)`. O mapeamento
   HLS existe no catálogo (`crates/tidal/src/playback.rs:433-460`, container
   `hls`), então a maioria dos vídeos cai exatamente aqui. O caminho DASH-mp4
   carrega init+segmentos e toca o **áudio** pelo engine (teste
   `video_card_play_resolves_and_starts`, `pages/video.rs:888-959`), sem imagem.

### Referência TidalFast (COMPROVADO)
- `labs/TidalFast/src/video_player.rs:1-31`: o engine deixa cada segmento no
  `VideoHub`; uma thread decodifica no H.264 da plataforma (MediaFoundation /
  OpenH264 / FFmpeg / GStreamer, via `video_cover.rs`) 3 quadros à frente
  (`AHEAD`), pinta o quadro devido ao relógio do som (`paint`, `:106-121`,
  `due`, `:96-101`), descarta atrasados, dorme com a vista fechada
  (`HIDDEN_AFTER`).
- `labs/TidalFast/src/ui/now_playing_video.rs:81-97` (`picture`): quadro
  ajustado (`fit`) ou thumbnail até o 1º frame; `:386-453` PiP em viewport
  próprio always-on-top; `:458-592` controles sobre a imagem.
- `tidal_engine::video::app_hub().set_fit_height` (`:388`) alimenta a qualidade
  Auto — espelho existe no motor GPUI (`choose`, `engine/video.rs:243-261`).

### Tarefas propostas (pequenas, nesta ordem)
1. `engine`:تبار teste que trava o contrato atual — HLS devolve
   `VideoError`/aviso e DASH resolve URLs (`engine/src/video.rs`, testes já
   existentes `:417-561` passam; nada a mudar, só documentar no relatório F8).
2. Decisão de arquitetura (fora do código): decodificar H.264 exige dep nova
   (ffmpeg via `ffmpeg-next`/`gstreamer`) + ponte para `RenderImage`/textura
   do GPUI a ~30fps. Estimativa: épico, não cabe em "tarefa pequena".
3. Curto prazo honesto: `pages/video.rs:329-357` — manter capa + spinner de
   "carregando quadro" removido? Não: manter como está e trocar o aviso genérico
   por texto pt-BR específico ("vídeo ainda sem imagem; só áudio"), i.e.
   `messages.rs:778` + `assets/i18n/*.po`. Teste: `pages/video.rs:1163-1192`
   (`video_screen_opens_from_route`) estendido para o aviso.

---

## Item 13 — Barra mostra o conteúdo atrás e é clicável através

### Sintoma (`..._120041.png`)
Texto e capas da página aparecem **através** da barra; cliques na região da
barra atingem as linhas da lista embaixo.

### Causa raiz (COMPROVADO, dois defeitos distintos)

1. **Fundo translúcido por desenho, sem nada embaixo.** A barra pinta
   `tidal.floating_surface` (`shell/player_bar.rs:280`), cujo token é
   `0x282828bf` no dark / `0xfafafaf2` no light (`theme/tokens.rs:32,107`) —
   alfa ≈ 0,75/0,95, com teste travando o alfa (`tokens.rs:359`). O `Shell`
   monta a barra como overlay absoluto sobre a coluna de conteúdo
   (`shell/mod.rs:1216-1220`, "flutua sobre a base, largura total";
   `player_bar.rs:267-272` `.absolute().bottom_0()...h(PLAYER_BAR_HEIGHT)` =
   88px). O que está atrás (fundo da janela + fim da página rolada) mistura nos
   25% transparentes — daí o "fantasma" da captura.
2. **Sem bloqueio de hit-test.** A raiz da barra não tem `.occlude()` nem
   handler próprio — `grep occlude player_bar.rs` = **zero ocorrências**.
   Só os filhos interativos (capa, botões, seek/volume via `on_mouse_down`,
   `:651-679,:834-855`) consomem eventos; os vãos entre eles entregam o clique
   à página embaixo (a coluna de conteúdo ocupa a altura toda da janela,
   `mod.rs:1183-1208`). Prova por contraste: o mini-player usa `.occlude()`
   explicitamente (`shell/compact.rs:228,275,295`). O padding interno da página
   (`CONTENT_BOTTOM_PADDING` 112 > 88, `mod.rs:1040`, `tokens.rs:312`) não salva,
   porque o viewport de rolagem passa por baixo da barra.

### Referência TidalFast (COMPROVADO)
`labs/TidalFast/src/ui/player_bar.rs:47-104`: fill **opaco** `rgb(30,30,30)` no
`tidal_dark`; translúcido **só** com `backdrop-filter` de tema (e aí com blur
GPU real por baixo, `super::backdrop::paint`, `:153-162`) ou barra flutuante
(`frosted`). Sem tema de vidro, nada da página aparece — e a barra egui ocupa
`Panel::bottom` no layout (não overlay), então não há click-through.

### Tarefas propostas
1. `shell/player_bar.rs:267-292` — `.occlude()` na raiz `h_flex` da barra
   (1 linha). Teste UI em `shell/player_bar/tests.rs`: clicar no vão entre
   transporte e utilitários não altera a rota/seleção da página
   (usar harness `open_shell` + `window.click` existentes).
2. `shell/player_bar.rs:280` + `theme/tokens.rs:32,107` — fundo opaco
   (`0x282828ff`, i.e. o `#1e1e1e`/`#282828` da referência) até existir blur
   real (ver item 14). Atualizar `tokens.rs:359` (`alpha_tokens_match_spec`) e
   snapshot de cor se houver. Teste unitário do alfa = 1.0.
3. (Opcional, fidelidade) `shell/mod.rs:1216-1220` — manter overlay absoluto
   (correto: TIDAL fixa a barra), só com 1+2 resolvidos.

---

## Item 14 — Blur não funciona, em todo o app

### Sintoma
Nenhuma superfície "frosted" (barra, popovers, diálogos) desfoca o que está
atrás; tudo é cor chapada (translúcida na barra, opaca no resto).

### Causa raiz (COMPROVADO)
- **O GPUI não tem `backdrop-filter`.** Busca no vendor
  (`gpui-kit/...`: só `blur_radius` de **sombra** — `base/src/styled.rs:59`,
  `theme_tokens.rs:229` — e `on_blur` de foco). O próprio código admite:
  `shell/now_playing/backdrop.rs:1-14` — *"O GPUI 0.3.14 não tem filtro de
  imagem (nada de `blur()`/`saturate()` no estilo)"*; por isso o fundo do now
  playing é pré-renderizado em CPU (`image::imageops::blur` raio 28,
  `backdrop.rs:68`) — funciona **só** para a capa estática, nunca para conteúdo
  vivo atrás de um elemento.
- O único blur do backend é **da janela inteira**:
  `WindowBackgroundAppearance::Blurred` (`gpui-pre/src/platform.rs:2751-2758`),
  implementado no Wayland via protocolo `org_kde_kwin_blur_manager`
  (`gpui-pre-linux/.../wayland/window.rs:2284`); no X11 não há blur
  (só transparência, `x11/window.rs:299`). É tudo-ou-nada da janela, inútil para
  "desfocar atrás da barra/popover".
- Onde o código escreve `blur_radius: px(40.0)` (`shell/keys.rs:423`,
  `whats_new.rs:210`, `dialogs.rs:935`, `toast.rs:328`) é **sombra**, não blur
  de fundo — confere no vendor (`window.rs:4559,4604`: `blur_radius` alimenta
  `paint_shadows`).

### Referência TidalFast (COMPROVADO)
`labs/TidalFast/src/ui/backdrop.rs:1-23`: `backdrop-filter` implementado à mão
em OpenGL (cópia dos pixels sob a caixa → gaussiana separável com metades
sucessivas → funções de cor → compõe nos cantos), atrás do fill translúcido;
só ativa com GL3+/GLES3 (`available()`, `:50-60`), com fallback estático
("fill + caixa opaca sobre a cor da janela") sem GPU. ~666 linhas + shaders —
**inportável 1:1 ao GPUI**, cujo renderer de cena não expõe callback GL por
elemento (ao contrário do `egui_glow::CallbackFn` usado em `backdrop.rs:118-128`).

### Tarefas propostas
1. Curto prazo (recomendado): superfícies **opacas** em vez de translúcidas sem
   blur — item 13/tarefa 2 (barra) + auditar `dialogs.rs:952-966`
   (`.bg(tidal.backdrop)`), `whats_new.rs:285`, `toast.rs` para opaco. Cada um:
   trocar token + teste de alfa existente.
2. Médio prazo: fidelidade via **fundo pré-renderizado** (técnica já usada em
   `now_playing/backdrop.rs:60-84`): só viável para fundos estáticos (capa);
   **não** serve para barra/popover sobre página viva. Registrar como
   "não fazer" no plano para evitar retrabalho. (HIPÓTESE de custo: n/a —
   comprovado pela natureza da técnica.)
3. Longo prazo (épico, Wayland-somente): avaliar `set_background_appearance`
   (`gpui-pre/src/window.rs:2984`) + composição interna opaca recortada — efeito
   seria da janela toda, não por elemento; quase certamente descartar após
   spike de 1 dia.

---

## Item 15 — Saída de áudio não troca pela barra

### Sintoma (relatado; captura `..._120111.png` mostra a pílula de formato)
O autor afirma que não dá para trocar a fonte pela barra.

### Achado (COMPROVADO — mecanismo **existe**; quebra não reproduzida em código)
O caminho completo está implementado e testado em unidade:
- Botão `output` sempre visível nos utilitários (`player_bar.rs:745-754`) com
  popover (`audio_output.rs:305-316` `output_button` → `Popover::trigger` +
  `on_open_change` → `refresh` + `content` → `device_list` `:321-364`).
- `Picker::select` (`audio_output.rs:145-157`) grava `audio_device`/`bit_perfect`
  e `choose` (`:276-296`) reinicia o motor com fila preservada via
  `Player::set_output_device` (`player.rs:2308-2314` → `restart_output`).
- Enumeração ALSA no Linux (`audio-out/src/linux.rs:257-287`: `default` +
  `hw:i,d` de playback).
- Testes: `Picker` (lista/ordem/seleção/rejeição de id, `audio_output.rs:414-446`),
  linhas de status bit-perfect/fallback (`:448-552`).
- Ícone existe (`assets/icons/player-output.svg`); dica "Sound output" coberta
  por teste UI (`player_bar/tests.rs:543-561`).

### Divergências reais vs TidalFast (COMPROVADO — possíveisware a origem do relato)
1. **Sem teste de UI do popover**: nenhum teste abre `output-popover` nem clica
   numa linha (só `Picker` puro). Se o `Popover` do kit falha em runtime
   (posição/foco/fechamento), nada acusa. **HIPÓTESE principal**: popover não
   abre ou fecha sozinho no Wayland — confirmar manualmente em 5 min.
2. **Popover sem switch bit-perfect**: a referência lista dispositivos **+
   switch "Bit-perfect (exclusive mode)" + status por linha**
   (`player_utility.rs:346-406`, `:477-496`, `:546-632`); o nosso
   `device_list` (`audio_output.rs:321-364`) tem linhas + 1 status global, sem
   switch e sem formato exclusivo por linha. (O switch existe nos Ajustes —
   verificar `pages/settings`.)
3. **Pílula de qualidade não clicável**: `quality_pill` (`quality_pill.rs:65-79`)
   é `div` puro, sem `on_click`; na referência o clique abre Ajustes→Playback
   (`player_bar.rs:1861-1864`). Na captura certa a pílula tem glow teal
   (sugerindo interatividade/hover que aqui não existe).

### Tarefas propostas
1. `shell/player_bar/tests.rs` — teste UI: abrir `output-popover`, clicar em
   `output-hw:1,0` (harness com `FakeFactory`, como `slider_still_commits_live`
   `:517-541`), assert em `Player::audio_device`. Se falhar, a HIPÓTESE 1 vira
   defeito comprovado com linha exata.
2. `shell/audio_output.rs:321-364` — acrescentar linha de switch bit-perfect no
   popover (espelhar `player_utility.rs:484-496`), reutilizando
   `Picker::select` + `Settings`; teste: toggle liga `bit_perfect` e marca
   `hw:` (estender `audio_output.rs:414-437`).
3. `shell/quality_pill.rs:65-79` — tornar a pílula botão (ou embrulhar em
   `output_button`-like) que abre o popover de saída / Ajustes; teste UI de
   clique. Textos novos em `assets/i18n/pt-BR.po` (verificar `msgstr` vazios —
   p.ex. "Picture in picture" está com `msgstr "Picture-in-picture"`,
   `pt-BR.po:1750-1751`, i.e. não traduzido).

---

## Item 16 — Compacto e PiP unificados (um só)

### Sintoma
Dois botões lado a lado na barra: `compact` (funciona) e `picture-in-picture`
**desabilitado** (`disabled(true)`, "Ainda sem função", `player_bar.rs:766-773`),
além de mensagens gêmeas (`messages.rs:609-610,613`: `COMPACT_MODE`,
`PICTURE_IN_PICTURE`, `BACK_TO_APP`).

### Causa raiz (COMPROVADO)
- Compacto = janela mini **separada** com troca (`set_compact` → `swap_window`,
  `compact.rs:76-93`, `window.rs:141-177`; geometria 320²/min 200,
  `compact.rs:26-27,46-54`), botão da barra (`player_bar.rs:757-764`) e atalho
  Ctrl+Shift+M (`mod.rs:127-138`). Funciona e tem teste de geometria
  (`compact.rs:345-374`).
- PiP de vídeo = **outra** janela (`VideoPip` + `pip_window_options` 400×225
  `PopUp` sem título/inativa, `pages/video.rs:52-137,123-137`), aberto **só**
  na tela de vídeo (`video.rs:224-257`, header `:270-327`), com guardas de
  geração/sessão/áudio (`:98-117`) e testes (`:961-1013`).
- O botão `picture-in-picture` da barra é um **terceiro conceito morto**: não
  abre nada. Ou seja: 2 implementações reais + 1 stub com o mesmo nome.

### Referência TidalFast (COMPROVADO)
- **Um** botão na barra: `MINI_PLAYER` → `ToggleCompactMode`
  (`player_bar.rs:1918-1942`); `app.compact_mode: bool` (`app.rs:609`),
  handler `:11760-11767`, vista em `ui/compact.rs:305`.
- PiP **só existe para vídeo**, dentro da vista de vídeo
  (`now_playing_video.rs:169-184` header, `:386-453` viewport `400×225`
  always-on-top sem decoração, `:388` fecha junto ao sair do vídeo). Nunca há
  dois botões na barra.

### Tarefas propostas
1. `shell/player_bar.rs:766-773` — remover o botão `picture-in-picture` morto
   (7 linhas) + `messages.rs:610` (`PICTURE_IN_PICTURE`) se ficar sem uso
   (checar `video.rs:296` que usa a mesma chave no header do vídeo — **manter
   a chave**, remover só o botão da barra). Teste UI: `try_find("picture-in-picture")`
   é `None` na barra e `Some` em `Route::Video`.
2. (Regra de produto, 1 linha de decisão no plano) compacto = mini-player para
   áudio; com vídeo corrente, o mesmo botão abre o PiP do vídeo? A referência
   diz **não** (compacto é um só; PiP é da vista de vídeo). Proposta: manter a
   semântica da referência; registrar no plano.
3. i18n: traduzir `msgstr` de "Picture in picture" em `pt-BR.po:1750-1751`
   ("Picture-in-picture" não é português; sugerir "Imagem em imagem").

---

## Item 17 — Volume horizontal → popup vertical

### Sintoma (`..._120313.png`)
Referência: só o ícone de alto-falante na barra; ao passar o ponteiro, popup
escuro 32×98 com slider **vertical** + cauda apontando o ícone. Atual: slider
horizontal de 80px (64px estreito) sempre visível
(`player_bar.rs:87-89,781-880`).

### Causa raiz (COMPROVADO)
`volume_control` (`player_bar.rs:781-880`) renderiza ícone + slider horizontal
inline (`VOLUME_WIDTH 80`, `COMPACT_VOLUME_WIDTH 64`, hit 16px, trilho 4px),
com `on_mouse_down/drag` no eixo X (`fraction_at`, `:910-915`). Não há popup,
`hover`, `wheel` nem teclado. Testes cobrem o comportamento atual
(`volume_icon_toggles_mute`, `slider_still_commits_live`,
`player_bar/tests.rs:492-541`) — terão de ser atualizados.

### Referência TidalFast (COMPROVADO — números exatos para portar)
`labs/TidalFast/src/ui/player_utility.rs`:
- Doc `:1-3`: "TIDAL shows its slider in a small popup above the speaker while
  the pointer is over it".
- Geometria `:16-23`: popup **32×98**, raio 8, fill `#242429`, sombra `0 5 16
  black 50%`, topo **112 acima** do botão; trilho 75×4 branco 10%, fill branco,
  thumb 12×4; cauda triangular 7pt (`paint_volume_popup`, `:180-204`).
- Abertura: hover no botão **ou** popup, linger 0,5s (`VOLUME_LINGER`, `:14`),
  foco teclado, `demo_popup("volume")` (`:118`); cores sob tema
  (`volume_popup_colors`, `:170-177`).
- Interações (`vertical_slider`, `:209-335`): click/drag no eixo Y (popup todo
  é hit), wheel ±5%, setas, `accesskit` slider (min/max/step 5, SetValue),
  ícone segue faixas 0/mid/full (`volume_icon`, `:27-33`).
- Commit: preview local contínuo, `SetVolume` no release; remoto só no release
  (`player_bar.rs:1973-1987`).

### Tarefas propostas (cada uma com teste UI no harness existente)
1. `shell/player_bar.rs:781-880` — remover slider inline; ícone `volume-mute`
   vira trigger de `Popover` (mesmo padrão de `output_button`,
   `audio_output.rs:305-316`).
2. Novo `shell/volume_popup.rs` — `VolumePopup { player, settings, dirs }` com
   `render` vertical 32×98: reaproveitar `fraction_at` no eixo Y
   (`(bottom - y)/height`), `Player::volume` ao vivo (`player.rs:2644`) +
   `toggle_mute` no ícone (`:2774`); wheel (`keys.rs:40` `VOLUME_STEP = 5` já
   existe) e setas. Constantes espelhadas da referência (`VOLUME_POPUP`,
   `RISE 112`, `TRACK 75`, `LINGER 0.5s`).
3. Testes: adaptar `volume_icon_toggles_mute` + `slider_still_commits_live`
   (abrir popup via hover/click, arrastar Y, assert `volume_level ± 0.05`);
   novo teste de geometria (32×98, acima do botão) como
   `pip_window_is_small_and_on_top` (`pages/video.rs:990-1013`).
4. i18n: "Volume (%)" (`player_utility.rs:135`) não existe em `messages.rs` —
   acrescentar chave + `pt-BR.po`.

---

## Apêndice — fontes consultadas (arquivo:linha)

- Capturas: `..._120041.png` (barra errada), `..._120111.png` (certa),
  `..._120313.png` (popup volume).
- Barra: `crates/app/src/shell/player_bar.rs:1-21` (doc/port),
  `:267-292` (raiz overlay), `:684-777` (utilitários), `:781-880` (volume),
  `:766-773` (PiP morto); testes `shell/player_bar/tests.rs:239-561`.
- Shell: `shell/mod.rs:1116-1230` (render/overlay), `:127-138` (atalhos).
- Compacto: `shell/compact.rs:65-110,158-318`; `shell/window.rs:66-177`.
- Vídeo: `shell/pages/video.rs:1-9,52-137,224-357,464-596`, testes `:604-1192`;
  `player.rs:822-996` (`play_video`, `apply_video_resolved`, `clear_video`);
  `engine/src/video.rs:1-374` + testes `:376-561`; `model/src/video.rs:17-44`;
  `tidal/src/playback.rs:16-100` + testes `:386-517`; `messages.rs:778`.
- Áudio: `shell/audio_output.rs:1-12,35-157,233-364` + testes `:366-552`;
  `player.rs:2284-2314,2569-2791`; `audio-out/src/linux.rs:257-287`.
- Blur: `shell/now_playing/backdrop.rs:1-84`; `theme/tokens.rs:32,107,311-312,359`;
  `theme/palette.rs:54,106`; vendor `gpui-pre/src/platform.rs:2751-2758`,
  `gpui-pre/src/window.rs:2984`, wayland `window.rs:2284`, x11 `window.rs:299`;
  kit `base/src/styled.rs:59`; usos de sombra `keys.rs:423`,
  `whats_new.rs:210`, `dialogs.rs:935,952-966`, `toast.rs:328`.
- Referência: `labs/TidalFast/src/ui/player_bar.rs:47-306` (fill),
  `:1918-2060` (extras/volume/saída), `ui/player_utility.rs:1-645`,
  `ui/backdrop.rs:1-130`, `ui/now_playing_video.rs:19-43,386-592`,
  `ui/compact.rs:305`, `app.rs:609,11760-11767`.
- i18n: `messages.rs:609-613`, `assets/i18n/pt-BR.po:1742-1762`.
- Estado: `~/.local/state/tidalgpui/` — sem logs (só `library/queue/offline/…`).
