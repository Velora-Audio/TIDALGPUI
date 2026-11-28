# F7 / Task 0 — relatório: pendências de áudio e copy

Status: **feito, com ressalvas** (hardware exclusivo não conferido ao vivo).
Commit: `600fec1 feat(app): ajustes de áudio aplicados` (main, 13 arquivos).

## O que mudou

Os dois ajustes foram LIGADOS (nada removido).

### Emendas novas (o motor não tinha nenhuma)

- `audio_out::OutputOptions { buffer_ms, release_on_pause }`, fixadas na fábrica
  (`AlsaFactory { device, options }`); `Settings::output_options()` ajusta 20..=500.
- `audio_out::Output::set_volume(gain) -> bool` (padrão `false`). Sem API nova no
  motor (`Command`/`EngineHandle` iguais): por dentro ele pergunta no `SetVolume`,
  em cada `start` e `resume`, e só aplica ganho em software quando a resposta é não.
- `OutputReport.hardware_volume`.

### Comportamento

- **Buffer**: vale na compartilhada e na exclusiva (períodos = buffer/4). Na
  compartilhada o padrão passa de 4096 frames (≈93 ms a 44,1 kHz; ≈21 ms a 192 kHz)
  para 100 ms em qualquer taxa. Lido ao montar o player e mantido no restart por
  troca de dispositivo; não há troca a quente (sem tela de ajustes ainda).
- **release_on_pause**: só a exclusiva. Desligado, a pausa drena e segura stream +
  reserva, devolve o mixer ao nível do sistema; o resume rearma (reabre se a placa
  não voltar). A compartilhada sempre fecha na pausa.
- **Volume de hardware**: só na exclusiva, no mixer da placa (relativo ao nível do
  sistema, nunca acima). Sem mixer, mixer que recusa, zero sem chave de mudo ou
  saída digital → software, e o status continua dizendo "volume below 100%".
  Com hardware, o status mostra "Bit-perfect" (nenhum texto novo) e o crossfade não
  mistura (ganho de software 1.0 = regra de bit-perfect já existente).
- `allow(dead_code)` de `set_volume` removido (o caminho está fiado). O de
  `exclusive/ring.rs` fica (veredito KEEP da F5).

### Riscos que apareceram ao ligar o mixer, tratados

1. HDMI/DisplayPort/IEC958: o "Master" da placa não age nelas (o som sairia no
   máximo). `mixer_governs` as deixa no software — heurística pelo NOME do dispositivo.
2. Só FL/FR eram repostos; agora todos os canais.
3. Sair tocando podia deixar o mixer abaixado: `prepare_quit` agora pausa o motor e
   espera (a saída drena e repõe o nível). Custo: até `buffer_ms` no quit.

## TDD (vermelho antes)

Esqueleto inerte primeiro, para o vermelho ser por asserção, não por compilação.

| Teste | Vermelho |
|---|---|
| `buffer_size_applies_to_engine` (app) | recebeu 100/true, esperava 200/false |
| `release_on_pause_releases_hw` (audio-out) | "a reserva fica": 1 ≠ 0 |
| `hardware_volume_used_when_mixer_exists` (audio-out) | "há mixer: o volume é do hardware" |
| `buffer_size_reaches_the_device_open` | 100000 ≠ 20000 |
| `digital_outputs_have_no_hardware_volume` | HDMI 0 aceito (stub) |
| `hardware_volume_follows_the_active_output` | `set_volume` = false |
| `hardware_volume_keeps_bit_perfect` (app) | "not bit-perfect: volume below 100%" |
| `hardware_volume_leaves_samples_untouched` (engine) | amostras escaladas |
| `volume_is_offered_again_after_resume` (engine) | timeout 5 s |
| `a_held_pause_gives_the_mixer_back_until_resume` | 0 ≠ 1 |
| `quit_quiets_the_output` (app) | `pauses` 0 ≠ 1 |

`a_held_device_that_does_not_come_back_is_reopened` já passava no esqueleto (a pausa
sempre soltava); provado por mutação (`rearm() || true` → vermelho "reabre a placa").

## Verificação

- `cargo test -p tidalgpui -p audio-out` (+ `tidalgpui-engine`): 380 + 41 + 142 + 4 ok.
- `clippy --all-targets -D warnings` → 0; `scripts/check.sh` → 0 (858 ok, 6 ignorados).
- `nix build .#default -L` → 0. Fumaça isolada (HOME, XDG_*, XDG_RUNTIME_DIR
  temporários = slot próprio, D-Bus inexistente, socket Wayland real) → 124, sem pânico.
- Ao vivo: `alsa_plays_silence_live` no `default` com 20/100/500 ms, com pause/resume: ok.

## Ressalvas

1. **Exclusivo + mixer NÃO conferidos ao vivo** (tomaria a placa e mexeria no mixer do
   autor). Falta ouvir: slider no `hw:` analógico e num DAC USB; nível reposto ao
   pausar/sair; pausa segurando a placa.
2. `kill -9`/crash tocando em exclusivo deixa o mixer no nível do jogador (o
   WirePlumber costuma repor o dele ao retomar a placa; não verificado).
3. Buffer grande atrasa pausa e volume em software (até 500 ms) e adianta a posição
   mostrada no mesmo tanto (o contador é de frames aceitos). 20 ms pode dar underrun.
4. O mixer é da placa inteira: outro dispositivo analógico da mesma placa muda junto
   enquanto tocamos.
5. A linha de status lê o relatório que o motor publica; logo após mover o slider ela
   pode mostrar o valor anterior até o próximo redesenho.

## Copy que aguarda o ok do autor (nada foi alterado)

Cruzado com `docs/reference`, `docs/recon` e as fontes em `labs/TidalFast/src`.
Caminhos em `crates/app/src`. `{…}` = variável.

### A. Inventada (sem original encontrado)

| Texto | Onde | Origem |
|---|---|---|
| Added to queue | shell/track_menu.rs:288, 294, 538 | M7 |
| Removed {count} tracks from playlist | playlists.rs:677 | M7 |
| Playlist moved | playlists.rs:1187 | M7 |
| Queue YYYY-MM-DD (nome padrão) | shell/queue_panel.rs:1074 | M7 |
| Couldn't add to {name} | playlists.rs:513, 575, 808 | M7 |
| Couldn't remove from playlist | playlists.rs:627, 713 | M7 |
| Couldn't delete the playlist | playlists.rs:1055 | M7 |
| Couldn't move the playlist | playlists.rs:1130, 1198 | M7 |
| Couldn't create the folder | playlists.rs:1133 | M7 |
| Couldn't rename the folder | playlists.rs:1163 | M7 |
| Couldn't play {name} | player.rs:2516, 2582 | F3.5 T7b |
| Couldn't load the rest of {name} | player.rs:4072 | F3.5 fix |
| Only the songs loaded so far are playing | shell/pages/track_table.rs:837 | F3.5 fix |
| The queue is still loading: the playlist gets the songs loaded so far | shell/queue_panel.rs:671 | F3.5 fix |
| Still loading the playlist: several songs can be removed once it's all here | shell/track_menu.rs:455 | F3.5 fix |
| Couldn't load the tracks | shell/item_menu.rs:783 | F3.5 fix |
| Couldn't save for later | save_later.rs:341 | F6 T4 |
| Couldn't remove from Save for Later | save_later.rs:343 | F6 T4 |
| Downloads aren't ready yet | downloads.rs:835 | F6 T7 |
| Remove all downloads? / Every downloaded song will be removed from this computer and the download queue will be cleared. | shell/pages/downloads.rs:266-267 | F6 T10 |
| Clear history? / The listening history kept on this computer will be removed. This can't be undone. | shell/pages/history.rs:190-191 | F6 T10 |
| Couldn't clear your history | shell/pages/history.rs:176 | F6 T10 |
| Couldn't load your history | shell/pages/history.rs:147 | F6 T10 |
| Couldn't load Save for Later | shell/pages/save_later.rs:393 | F6 T10 |
| Unknown track | shell/pages/history.rs:38 | F6 T10 |
| Dicas de falha da fila: TIDAL has no download for this song · This song is protected and can't be downloaded · TIDAL only offered a lower quality (e as formas curtas The disk is full · TIDAL is limiting requests · Sign in to TIDAL again and retry · TIDAL could not be reached) | shell/pages/downloads.rs:716-722 | F6 T10 |

### B. Adaptada de um original do TidalFast (difere dele)

| Nosso | TidalFast | Onde |
|---|---|---|
| Couldn't create the playlist | …: {error} | playlists.rs:742 |
| Couldn't update the playlist | …: {error} | playlists.rs:825, 950; favorites.rs:592 |
| Couldn't update My Collection | …: {error} | favorites.rs:593 |
| Couldn't delete the folder | Couldn't delete the folder, its playlists couldn't be moved out | playlists.rs:1244 |
| Choose a JPEG or PNG up to 20 MB | Choose a JPEG or PNG file. / …image. | shell/dialogs.rs:50 |
| Couldn't add {name} to queue | …: {error} | player.rs:2684, 2702, 2735 |
| {name} has no playable tracks to queue | This album has no playable tracks to queue | player.rs:2759 |
| Couldn't download {name}: {motivo} | Couldn't download {name} (o motivo aparece num exemplo de lá) | downloads.rs:1526 |
| Add to playlist (título do seletor) | rótulo de menu no inventário | shell/dialogs.rs:881 |

### C. Está na M7 / nas listas das fases, mas é cópia literal do TidalFast (ok só se quiser)

Link copied · Added to {name} · Removed from playlist · Playlist created/updated/deleted
· Playlist is now public/private · Folder created/renamed/deleted · Loading {name} to queue… · {count} tracks from {name} added to
queue · Download started · Download removed · Downloaded · A download failed · Songs not
available: {n} · The disk is full. Free up space, then resume the downloads. · There isn't
enough disk space for {name}… · as quatro razões de downloads.rs:258-261 · Play history
cleared · textos de modo offline (com "Tidalfast" → "TidalGPUI").

### D. Achados na varredura, fora do M7/toasts F6 (nunca levados ao autor)

- shell/item_menu.rs:786 "Nothing to add"; player.rs:2228 "nothing playable on this station".
- player.rs:3573 "{n} track(s) couldn't be played: {motivo}"; blocks.rs:293/295 e
  player.rs:3390/3393 "explicit/AI content is turned off".
- "Not downloaded" (track_table.rs:1239, queue_panel.rs:480); "Search will work when
  you're back online." (search.rs:643).
- Status de saída (F5, shell/audio_output.rs:141-200): "Shared output → …", "Fell back to
  shared output → …", "Exclusive output → … · format known once the device plays",
  "Exclusive · …", "crossfade on", "lossy source, nothing to preserve", as quatro razões de
  fallback, "System default (shared)".
- **Português visível numa interface em inglês**: o seletor mostra "Padrão do sistema
  (compartilhado)" (audio-out/linux.rs, `devices()`) e "Placa de som {n}"; avisos
  "algo deu errado ao falar com o TIDAL; tente de novo" (player.rs:58, playlists.rs:57,
  shell/top_bar.rs:59); o motivo de "couldn't be played" pode vir em português.

A varredura da seção D não é exaustiva.
