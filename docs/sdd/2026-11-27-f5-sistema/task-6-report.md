# Task 6 — relatório: seletor de saída com status

Dois commits atômicos em `main` (PT, cada um verde):
- `4762a60 feat(audio): fallback do exclusivo para o compartilhado com motivo` —
  `audio-out/src/fallback.rs` (+ `lib.rs`, comentário do `set_volume`).
- `2072b09 feat(app): seletor de saída com status` — settings, player, shell.

## O que foi feito

- **Fallback nunca mudo (`audio-out::FallbackFactory`)**: a saída tenta o `hw:` a cada
  `start`; recusa tipada (`Fallback`, `InUse`, `NotAllowed`, `NoDevice`, `Unavailable`,
  `Unsupported`) → toca pela compartilhada e grava o `FallbackReason` no `OutputReport`
  (compartilhado com a UI). `Failed` NÃO é recusa e propaga. `resume` recusado (placa tomada
  durante a pausa) também cai para a compartilhada, e `played_frames` = soma das duas
  contagens (só crescem). O relatório guarda o formato do último fluxo.
- **Settings**: `audio_device`, `audio_buffer_ms` (100; clamp 20..=500 no load),
  `bit_perfect` (false), `release_on_pause` (true) + `exclusive_device()` (`hw:` só com
  bit-perfect pedido).
- **Player**: `set_output_device` = restart limpo: retrato → motor velho cai (drena, solta
  placa/reserva, grava recentes) → motor novo com a fábrica do dispositivo → volume,
  crossfade e bloqueios reenviados → `restore_snapshot` (miolo extraído do restore da sessão
  de fila: pausado na posição + contexto do catálogo). Um motor mudo de passagem ocupa o
  `handle` enquanto o velho cai, para o novo ler os recentes JÁ gravados. Quem tocava volta
  **pausado** (o Play retoma no dispositivo novo). `output_state()` alimenta o status.
- **UI**: `shell/audio_output.rs` — `Picker` (default primeiro, hw: depois), `status_line`,
  `AudioOutputMenu` + popover no botão `output` da player bar (lista com ✓ e a linha de
  status; relista as placas ao abrir). Strings em inglês.

## Testes (4 vinculantes + extras)

- Vermelho primeiro (compilação falhando, `E0425/E0433/E0432`): `picker_lists_devices_and_selects`,
  `status_names_bit_perfect_and_fallback_reason`, `bit_perfect_off_when_volume_below_100`.
  Depois do código, `status_names…` ainda falhou de verdade uma vez (string "Shared output"
  vs "shared") e foi corrigido.
- `device_change_restarts_engine_clean`: **escrito DEPOIS do código** (não rodei vermelho
  antes). Provei que morde por mutação: sem `restore_snapshot` no restart ele fica vermelho
  (timeout esperando *Next up*); revertido.
- Extras: `picker_marks_the_saved_device_even_when_unplugged`, `audio_settings_default_and_clamp_the_buffer`,
  4 do fallback (`clean_primary…`, `refusal_falls_back…`, `typed_refusals…`, `resume_refusal…`).

## Verificação

`cargo test -p tidalgpui -p audio-out` (181 + 33 ok), `clippy --workspace --all-targets -D warnings` → 0,
`nix develop -c scripts/check.sh` → 0 (fora do `nix develop` falha no link `-lxkbcommon-x11`, ambiental),
`nix build .#default -L` → 0, `timeout 8 ./result/bin/tidalgpui` → 124.

## Decisões / preocupações

1. **`set_volume` de hardware NÃO foi fiado** (mantido `#[allow(dead_code)]`, motivo reescrito):
   o volume segue em software no motor, então volume < 100% é honestamente "não bit-perfect"
   (regra do brief). Fiar exigiria método novo em `Output` + mudança no motor + mexer no mixer
   do usuário; fica para a F7. O TidalFast mostra "hardware volume" — divergência consciente.
2. `audio_buffer_ms` e `release_on_pause` existem nas settings mas não têm efeito/UI ainda
   (exclusivo usa os 100 ms do blueprint; pause já libera sempre). Sem tela de settings (F7).
3. Restart restaura **pausado** e refaz a busca do contexto no catálogo (rede); offline, a fila
   fica só com a faixa atual + manual (mesma política do restore da sessão).
4. "Lossy" no status vem da qualidade PEDIDA (Low/High), não do codec que toca (adaptativo
   pode divergir).
5. Não verifiquei o popover visualmente (sem display); só compilação + testes + smoke.
