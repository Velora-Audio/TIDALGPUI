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
- `gapless.mp4` — AAC-LC 44,1 kHz estéreo fragmentado com tag `iTunSMPB`
  (priming 1024, 30_000 amostras tocáveis; o stream carrega 46_080):
  gerado com ffmpeg e a tag injetada por script (mesmo autor do projeto),
  para testar o corte gapless.
