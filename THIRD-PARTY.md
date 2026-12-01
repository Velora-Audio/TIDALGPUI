# THIRD-PARTY

Software, fonts, icons and other assets used by TidalGPUI that are not part of
this repository, with their licenses.

## Assets

### Geist (fonte da interface)

- Arquivos: `crates/app/assets/fonts/Geist-{Regular,Medium,SemiBold,Bold}.ttf`
  (estáticos de https://github.com/vercel/geist-font, `fonts/Geist/ttf`)
- Licença: SIL Open Font License 1.1 — `crates/app/assets/fonts/Geist-OFL.txt`
- Copyright 2026 The Geist Project Authors (https://github.com/vercel/geist-font)

### Hanken Grotesk (fonte anterior, não embutida)

- Arquivos: `crates/app/assets/fonts/HankenGrotesk.ttf`
- Licença: SIL Open Font License 1.1 — `crates/app/assets/fonts/HankenGrotesk-OFL.txt`
- Copyright 2021 The Hanken Grotesk Project Authors (https://github.com/marcologous/hanken-grotesk)

### Ícones Lucide

- Arquivos: `crates/app/assets/icons/*.svg`
- Licença: ISC — `crates/app/assets/icons/LICENSE.txt`
- Copyright (c) 2026 Lucide Icons and Contributors
- Alguns ícones são derivados de Feather (Cole Bemis, MIT); os textos das
  duas licenças estão em `crates/app/assets/icons/LICENSE.txt`.

### Ícone do app

- Arquivo: `packaging/linux/tidalgpui.svg`
- Desenho original deste repositório (sem terceiros), mesma licença do projeto.

## Empacotamento

### AppImage type2-runtime (MIT)

- `runtime-x86_64` da release `20251108` de https://github.com/AppImage/type2-runtime,
  baixado com hash fixo pelo `flake.nix` e concatenado ao AppImage
  (`packages.appimage`). Estaticamente ligado; inclui libfuse3 e squashfuse
  (LGPL-2.1/BSD-2) — ver a release para os textos.
- Bibliotecas de `lib/` no AppImage/tarball vêm do nixpkgs, cada uma com a
  própria licença (wayland, libxkbcommon, libX11 etc.: MIT; vulkan-loader:
  Apache-2.0; alsa-lib, dbus: LGPL-2.1/AFL-2.1+GPL-2; fontconfig/freetype:
  MIT/FTL).

## Componentes de código

Crates de terceiros usados pelo binário, com a licença de cada uma.

### symphonia (MPL-2.0)

- Crate `symphonia` 0.6.1 (features `flac`, `aac`, `isomp4`, `opt-simd`):
  demux e decodificação de FLAC e MP4 no `tidalgpui-engine`.
- Licença Mozilla Public License 2.0 — com a exceção de arquivo do MPL, o
  código do symphonia não é distribuído neste repositório; uso é por
  dependência do Cargo. Copyright The Project Symphonia Developers.

### rusty_aac (Apache-2.0)

- Crate `rusty_aac` 2.0.1: decodificação de AAC-LC/HE-AAC (SBR/PS) de ADTS
  e MP4 no `tidalgpui-engine`.
- Licença Apache License 2.0 — uso por dependência do Cargo. Copyright dos
  autores do rusty_aac.

### alsa (Apache-2.0/MIT)

- Crate `alsa` 0.12: bindings ALSA (`snd_pcm_writei`, hw/sw params) do backend
  Linux de `audio-out` no modo compartilhado `default` (Apache-2.0/MIT, ver
  https://github.com/diwic/alsa-rs). A biblioteca C `alsa-lib` vem do sistema
  (`alsa-lib` no `flake.nix`).

### coreaudio-rs (MIT/Apache-2.0)

- Crate `coreaudio-rs` 0.14: AudioUnit HAL do backend macOS de `audio-out`
  (MIT/Apache-2.0, ver https://github.com/RustAudio/coreaudio-rs). Uso por
  dependência do Cargo.

### rtrb (MIT/Apache-2.0)

- Crate `rtrb` 0.3: anel lock-free (SPSC) entre o motor e o callback de áudio
  do backend macOS (MIT OR Apache-2.0, ver https://github.com/mgeier/rtrb).
  Uso por dependência do Cargo.

### objc2-audio-toolbox (Zlib/Apache-2.0/MIT)

- Crate `objc2-audio-toolbox` 0.3: só a constante
  `kAudioUnitProperty_StreamFormat` para o backend macOS (Zlib OR
  Apache-2.0 OR MIT, ver https://github.com/madsmtm/objc2). Uso por
  dependência do Cargo.

### wasapi (MIT)

- Crate `wasapi` 0.26: cliente WASAPI do backend Windows de `audio-out` no
  modo compartilhado (MIT, ver https://github.com/naparuba/wasapi). Uso por
  dependência do Cargo.

### quick-xml (Apache-2.0/MIT)

- Crate `quick-xml` 0.38: leitura do MPD (manifesto DASH) no
  `tidalgpui-engine` (Apache-2.0/MIT, ver https://github.com/tafia/quick-xml).
  Uso por dependência do Cargo.

### image (MIT/Apache-2.0)

- Crate `image` 0.25 (features `jpeg`, `png`): decode de JPEG/PNG com
  limites e EXIF, downscale e re-encode da capa de playlist no
  `tidalgpui-tidal`. Já estava na árvore de build (via gpui); adicioná-la
  como dependência direta não entra crate novo no `Cargo.lock`.
  Licenças MIT/Apache-2.0 — uso por dependência do Cargo. Copyright The
  image-rs Project Developers.

### md-5 (MIT/Apache-2.0)

- Crate `md-5` 0.10: hash MD5 em hex do anúncio de artwork no upload
  assinado (`POST artworks`), no `tidalgpui-tidal`. Já estava na árvore de
  build; nenhum crate novo entra no `Cargo.lock`. Licenças MIT/Apache-2.0 —
  uso por dependência do Cargo. Copyright The md-5 Developers.

### rusqlite (MIT)

- Crate `rusqlite` 0.43 (feature `bundled`): SQLite por conta no
  `tidalgpui-library`. `bundled` compila o SQLite (domínio público) junto, via
  `libsqlite3-sys` e o compilador C do ambiente — nenhuma biblioteca de SQLite
  do sistema é necessária (nem entra no `flake.nix`). Uso por dependência do
  Cargo. Copyright The rusqlite developers.

### rusqlite_migration (Apache-2.0)

- Crate `rusqlite_migration` 2.9: migrações versionadas por `user_version` no
  `tidalgpui-library`. Uso por dependência do Cargo.

### jiff (MIT/Unlicense)

- Crate `jiff` 1: datas e fuso local das estatísticas de escuta
  (`tidalgpui-library`: dia, semana, mês, hora do dia, sequências), o mês de
  hoje dos grupos do Feed e o calendário do My Activity (`tidalgpui`). Já estava na árvore de build (via
  gpui); nenhum crate novo entra no `Cargo.lock`.
  Licenças MIT/Unlicense — uso por dependência do Cargo. Copyright Andrew
  Gallant.

## Código e dados de referência

### TidalFast (MIT)

- Projeto TidalFast (do mesmo autor), licença MIT — cópia local em
  `labs/TidalFast/` com a licença em `labs/TidalFast/LICENSE`.
- Fixtures da API em `crates/tidal/tests/fixtures/*.json`: dados da API do
  TIDAL (o TIDAL é o autor desses dados, não o TidalFast), guardados antes
  neste repositório. As duas `activity_*.json` são montadas à mão sobre os
  modelos da API (não são captura de conta).
- A tela de login (`crates/app/src/shell/login.rs`) segue a estrutura da
  tela de login do TidalFast (`src/ui/login.rs`): mesmos estados, textos e
  ordem; o código egui foi reescrito para GPUI.
- Parte das frases em `crates/app/assets/i18n/pt-BR.po` segue a tradução
  `assets/i18n/pt-BR.po` do TidalFast, e a lista de idiomas é a de lá.
- Comportamentos da API (mapeamento de erros, regras de requisição) foram
  reimplementados a partir da documentação e do código do TidalFast.
- Motor, biblioteca e saída exclusiva (`crates/engine/src/crossfade.rs`,
  `dedupe.rs`, `download.rs`, `limiter.rs`, `queue.rs`, `recent.rs`, o `tfdt`
  em `dash.rs`/`source.rs` e as regras de `Prev`/hold em `player.rs`;
  `crates/library/src/stats.rs` e `listens.rs`;
  `crates/audio-out/src/exclusive/`): estrutura, constantes e regras
  portadas do TidalFast (mesmo autor), adaptadas aos tipos e contratos
  daqui. `h264.rs`/`video.rs` da engine são implementação própria, sem
  código copiado.
- A cor da opção COLOR do now playing (`accent_tint` em
  `crates/app/src/shell/now_playing/backdrop.rs`): acento vibrante
  ponderado + escala `vivid` portados de `src/images.rs::accent_color` e
  `src/ui/player_background.rs::vivid` do TidalFast (mesmo autor), com os
  testes de matiz correspondente.
- Aviso exigido pela licença MIT: o código acima é fornecido "AS IS", sem
  garantias de qualquer tipo; os textos completos da licença estão em
  `labs/TidalFast/LICENSE`.

### Talune (do mesmo autor)

- Partes de auth do `talune-api` (servidor HTTP de teste, fluxo de token,
  polling do device code) foram portadas; sem exigência de aviso, por serem
  do mesmo autor.
