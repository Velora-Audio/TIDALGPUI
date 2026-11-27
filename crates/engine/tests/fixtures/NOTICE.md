# Fixtures de decodificação

Dados de teste pequenos, sem conteúdo de terceiros salvo indicação.

- `hires.flac` — tono senoidal 24 bits/96 kHz estéreo, ~0,4 s, gerado com
  ffmpeg (`sine` + `flac -sample_fmt s32`).
- `tone.aac` — tono senoidal AAC-LC 44,1 kHz estéreo em ADTS, ~0,4 s,
  gerado com ffmpeg (`sine` + `aac -f adts`).
- `he-aac.mp4` — HE-AAC v1 44,1 kHz estéreo, 6,3 kB, copiado dos fixtures do
  TidalFast (`labs/TidalFast/src/tidal_engine/fixtures/`, licença MIT — ver
  THIRD-PARTY.md); os mesmos bytes existem nos testes do Talune.
