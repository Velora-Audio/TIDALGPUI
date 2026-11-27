# F2: nota de plataforma (áudio)

O áudio da F2 é **Linux-only**: `audio-out` traz apenas o backend ALSA
compartilhado (`AlsaFactory::default()`, que sai pelo plug → PipeWire nas
distribuições modernas — foi assim que o fumaça ao vivo rodou no KDE).

- **macOS / Windows**: `audio-out` não tem backend nesta fase; abrir a saída
  falha com `OutputError::Unavailable` e o motor fica parado (o app abre e
  navega normalmente; tocar faixa não sai do `Loading`). Os backends
  CoreAudio e WASAPI entram na **F5** junto com o modo exclusivo do ALSA
  (`hw:N`) — ver roteiro.
- **Sem resampler nesta fase** (ruling): o ALSA `default` via plug/PipeWire
  converte taxas. O modo exclusivo da F5 revisita (dispositivo `hw:` aceita
  só taxa nativa).
- Downloads de stream inteiros em RAM são deliberados até a F6 (ruling
  store/cache em disco).
