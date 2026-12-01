# Fixtures de decodificação

Dados de teste pequenos, sem conteúdo de terceiros salvo indicação.

- `hires.flac` — tono senoidal 24 bits/96 kHz estéreo, ~0,4 s, gerado com
  ffmpeg (`sine` + `flac -sample_fmt s32`).
- `tone.aac` — tono senoidal AAC-LC 44,1 kHz estéreo em ADTS, ~0,4 s,
  gerado com ffmpeg (`sine` + `aac -f adts`).
- `he-aac.mp4` — HE-AAC v1 44,1 kHz estéreo, 6,3 kB, copiado dos fixtures do
  TidalFast (`labs/TidalFast/src/tidal_engine/fixtures/`, licença MIT — ver
  THIRD-PARTY.md); os mesmos bytes existem nos testes do Talune.
- `long.mp4` — AAC-LC 44,1 kHz estéreo, ~6 s de tom senoidal (ffmpeg
  `sine` + `aac -b:a 128k -movflags +faststart`), para seek/pausa/fila no
  motor sem ficar longo demais.
- `frag.mp4` — AAC-LC 44,1 kHz estéreo fragmentado (fMP4), ~6 s em 3
  fragmentos de ~2 s com `tfdt` (ffmpeg `-movflags
  +frag_keyframe+empty_moov+default_base_moof -frag_duration 2000000`),
  base dos testes de DASH: init e segmentos são recortados dele em tempo
  de teste.
- `fade.mp4` — AAC-LC 44,1 kHz estéreo fragmentado, 15 s de tom senoidal
  (330 Hz) em 8 fragmentos de ~2 s com `tfdt` (ffmpeg `sine` + `aac
  -b:a 128k -movflags +frag_keyframe+empty_moov+default_base_moof
  -frag_duration 2000000`), para o crossfade longo: a antiga continua
  decodificando durante o fade (os segmentos são buscados um a um).
- `gapless.mp4` — AAC-LC 44,1 kHz estéreo fragmentado com tag `iTunSMPB`
  (priming 1024, 30_000 amostras tocáveis; o stream carrega 46_080):
  gerado com ffmpeg e a tag injetada por script (mesmo autor do projeto),
  para testar o corte gapless.
- `h264_idr.264` — access unit H.264 Annex B de 1 quadro (SPS+PPS+IDR,
  64×64, ~1 KB), sem áudio e sem conteúdo de terceiros: quadro do padrão
  `testsrc` gerado com ffmpeg (`-f lavfi -i
  "testsrc=size=64x64:rate=1:duration=1" -frames:v 1 -c:v libopenh264`),
  para o teste do decodificador real em `crates/engine/src/h264.rs`.
