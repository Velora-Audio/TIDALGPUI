# Task 6a — crossfade equal-power + limiter bit-exato (F4)

> **Status: DONE (with the followups in "Concerns")** — 6a escopo: crossfade + limiter
> no `tidalgpui-engine` e o campo nas `Settings`. Adaptativo (6b) NÃO tocado.

## Commits (main, sobre 89d851d)

1. `4e4749e feat(engine): crossfade equal-power`
2. `286d372 feat(engine): limiter bit-exato`

Cada um dos dois julgado verde sozinho: no commit 1 rodei `scripts/check.sh` completo
(fmt + clippy + tests do workspace) com o `limiter.rs` só com as constantes da referência
(a implementação entrou no 2); o `check.sh` e o smoke (`timeout 8 cargo run -p tidalgpui`
→ 124) foram rodados de novo na versão final (commit 2).

## O que foi feito

### `crates/engine/src/crossfade.rs` (novo)

- `pub fn gains(frame, frames) -> (f64, f64)` — equal-power: `sin`/`cos` de
  `progresso·π/2`, quadrados somam 1, meio com nível igual (porta do
  `labs/TidalFast/src/tidal_engine/crossfade.rs`).
- `pub const MAX_CROSSFADE_MS = 12_000`, `MIN_CROSSFADE_MS = 50.0`.
- `pub struct Crossfade { shared: Arc<LoadShared>, params, factor /* volume da que sai */, frames, done }`
  - `mix(&mut [u8])`: tira a sobra do anel da faixa que sai, aplica o volume dela e soma
    por baixo dos primeiros frames da nova (`nova·sin + antiga·cos` por amostra). Faixa que
    atrasa = silêncio onde não há sample; a soma passa do fundo de escala e fica para o
    limiter (a cadeia é anel → volume → **crossfade** → limiter → saída).
  - `finished()`, `remaining_frames()`.

### `crates/engine/src/limiter.rs` (novo)

- `pub struct Limiter` — porte do `labs/TidalFast/src/limiter.rs`, mesmos números:
  look-ahead 8 ms, ataque 1,5 ms, release 100 ms, limiar −1 dB, knee 2 dB (constantes
  `pub`), mesmo ganho nos dois canais (pico do frame), degrau que chega em `1.0` exato.
- `catch_overs(frames, full_scale)` — sem knee, sem headroom: abaixo do fundo de escala
  o sinal sai **bit a bit**, e só um over é segurado.
- `gain()` / `restore_gain()`: o motor guarda SÓ o ganho entre blocos.

### `crates/engine/src/player.rs`

- `Command::SetCrossfade(u32 /*secs*/)` — `secs·1000` segurado em `MAX_CROSSFADE_MS`;
  `0` derruba uma sobreposição em curso.
- Engate (só no **fim natural**, no ramo gapless de mesmos params do `on_ring_drained`):
  `crossfade_ms > 0` **e** `volume != 1.0` (bit-perfect → 0) **e** mesma taxa **e** a
  pré-carga PRONTA **e** a sobra do anel dela ≥ 50 ms **e** a faixa que entra ≠ a que sai
  (Repeat track/contexto que repete a mesma: o anel dela ainda guarda o começo — não
  misturar). Taxas diferentes → gapless seco de sempre.
- Skip manual (Next/Prev, load novo, seek, fim da fila) derruba o `outgoing` na hora
  (`abandon_current`). Um `SetCrossfade(0)` idem.
- `Started` da nova: quando há mistura, sai depois da primeira escrita que mistura (antes o
  `Started` da faixa nova dispararia com o áudio ainda sendo só o da antiga).
- Limiter: `Engine.limiter_gain` — em `1.0` o caminho **não toca nos bytes** (bit-exact
  também sem crossfade); depois de um over (a soma do crossfade) a cada bloco o look-ahead
  roda com o ganho guardado e os bytes só são reescritos enquanto o ganho ≠ 1. Faixa nova
  (troca gapless) zera o ganho.
- `source.rs`: `LoadShared::buffered_frames()` (a fresta já decodificada da próxima).

### `Settings` + app

- `crates/app/src/settings.rs`: `pub crossfade_secs: u32` com `#[serde(default)]` —
  **default 0 = desligado** (documentado: o TidalFast também nasce desligado; a F4 não
  reabre o default). `pub const MAX_CROSSFADE_SECS = MAX_CROSSFADE_MS/1000 = 12`.
- `crates/app/src/player.rs`: `Player::start` recebe `crossfade_secs` (do `settings`) e
  manda `Command::SetCrossfade` logo depois de subir o motor (antes de qualquer `Load`),
  só quando > 0; testes (`with_parts`) usam 0. Sem UI de ajuste nesta fase (o valor vem do
  arquivo).

## Testes (Step 1 — escritos primeiro, todos verdes)

Pinos vinculantes da task, todos em `crates/engine/src/player_tests.rs` (FakeOutput +
FakeFetch; a gravação da saída dá o PCM exato) e `limiter.rs`:

| pino | onde | o que prova |
|---|---|---|
| `crossfade_equal_power_and_cap` | crossfade.rs + player_tests | quadrados dos ganhos somam 1; pedido de 13 s vale 12; o meio da sobreposição não é nem a antiga nem a nova sós, e a cauda é a nova exata |
| `crossfade_only_natural_and_equal_rate` | player_tests | Next manual não mistura (faixa 2 limpa); FLAC 96 kHz entra por gapless seco (a saída reabre) |
| `crossfade_engages_only_preloaded_ready` | player_tests | contexto de uma faixa só: toca inteira, sem sobreposição |
| `crossfade_disabled_at_zero_secs` | player_tests | crossfade 0 = o gapless seco de sempre, byte a byte |
| `bit_perfect_disables_crossfade_and_limiter` | player_tests | volume 1.0 mesmo com crossfade pedido: a saída é a concatenação EXATA dos anéis |
| `limiter_passthrough_below_full_scale` | limiter.rs | sinal abaixo do fundo de escala (master a 0 dBFS) sai bit-exato depois do atraso; ganho nunca sai de 1.0 |
| `limiter_clamps_crossfade_overs_same_gain_channels` | limiter.rs | a soma que estoura é segurada em 1.0, e o ganho volta a 1.0 exato |
| `manual_skip_drops_crossfade` | player_tests | com crossfade pedido, o Next derruba a antiga: a faixa 2 sai exatamente em 0.5 |
| `crossfade_defaults_off_and_persists` | app/settings | default 0, arquivo antigo → 0, grava, teto 12 |

Apoio: `limiter_catches_an_over_leaving_the_stereo_image`, `a_sudden_transient_is_caught_before_it_arrives`,
`a_block_leaves_as_long_as_it_arrived`, `a_drain_returns_the_held_frames`,
`the_reference_constants_hold`.

## Verificação final

- `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui` → PASS (engine 102, app 101 + 4 + 0).
- `nix develop -c cargo clippy --workspace --all-targets -- -D warnings` → limpo.
- `nix develop -c bash scripts/check.sh` → **exit 0**.
- `nix develop -c timeout 8 cargo run -p tidalgpui` → **124**.

## Concerns (followups)

1. **`catch_overs` ganho igual nos canais vs. clamp por canal (do reference).** O porte é
   fiel ao TidalFast: o mesmo ganho vai aos dois canais, mas depois um `clamp(±ceiling)` por
   amostra protege contra o estouro numérico. Num over SUSTENTADO o release lento (100 ms)
   com um one-pole de ataque só assenta em 10 ms a ~0.57 do caminho; com over de +3,5 dB o
   canal mais alto continua acima de 1.0 por ~10 ms e o clamp (por amostra) atua só nele —
   a proporção entre canais muda ~0,3 % nesse trecho. Está documentado e o pino de imagem
   estéreo cobre o estado assentado (ganho < 1, canal baixo desce junto). Um fix de verdade
   é um ataque que CHEGA no alvo (e, se quisermos, mandar o sinal ao limiter já atenuado pelo
   momentum), fora do escopo desta task.
2. **Pré-carga manual do `Crossfade`** não consome a `LoadShared` depois da troca gapless: o
   `Crossfade` segura um `Arc` do anel da antiga até `finished()`. O anel é 3 s; o crossfade
   ≤ 12 s pode esvaziar antes (silêncio onde a antiga atrasou) — aceito e documentado (porta
   do TidalFast: "An outgoing track that falls behind is silent where it has nothing").
3. **Primeiro frame da troca**: no caminho gapless a faixa 2 é recarregada do zero para o
   anel dela durante a janela de carga (`Seek(0)`), então a posição ouvida/cauda de `a` e a
   contagem de `b` podem ficar 1 frame à frente para o teste que tenta "montar" o esperado
   a partir das duas decodificações separadas. Não é regressão desta task (o
   `crossfade_disabled_at_zero_secs` compara contra a mesma rota — o gapless seco — e é
   bit-exato); só os testes que costuram o esperado à mão precisam deixar de confiar nesse
   desalinhamento de 1 frame.
4. **Ordem de `crossfade_secs` × `SetVolume`** no app: hoje o app manda `SetCrossfade` no
   começo e o volume só depois (padrão 1.0) — o crossfade só engata com volume != 1.0, que
   é o comportamento pedido (bit-perfect nunca mistura).
5. Sem UI de ajuste de crossfade (o valor vem do `settings.json`) — coerente com a task
   ("minimal player wiring").

---

## Fix (review): crossfade longo segue alimentando o outgoing

**Commit:** `e5f375f fix(engine): crossfade longo segue alimentando o outgoing`
(sobre `286d372`; `scripts/check.sh` → 0, smoke → 124).

### O bug (concern #2 confirmado, e pior que o descrito)

O engate acontecia no **dreno** do anel da antiga (`on_ring_drained`): a
próxima assumia quando a antiga já tinha tocado até o fim, e o
`Crossfade` lia um anel **vazio**. Na prática o "crossfade" era só um
fade-in da nova (o meio da curva não era nenhuma das duas *porque a
antiga era silêncio*) — os pinos antigos passavam por isso. Com mais de
3 s de fade, além disso, não havia como o anel (3 s) alimentar a janela.

### A correção (opção 1, como pedida)

- **Engate preemptivo** (`Engine::maybe_crossfade`, no `pump` antes do
  write), porta do `maybe_crossfade` do TidalFast: a próxima assume
  quando a antiga está a **≤ crossfade do fim natural** (≥ 50 ms), com a
  pré-carga **PRONTA** e **mesmos params** (taxa/formato/canais), e é a
  faixa que a fila dá (`queue.peek`, `Repeat track` da mesma faixa não
  mistura). O fade dura **o que resta da antiga** (≤ crossfade; teto de
  12 s), medido pelos frames já escritos no fim natural (duração do
  manifesto; exato pelos frames quando a carga já terminou).
- **A antiga continua decodificando**: o `Crossfade` guarda o `Arc` do
  anel dela e o decodificador segue enchendo até o fim natural — o fade
  puxa no ritmo do som. `Drop` do `Crossfade` cancela a carga (skip/seek/
  load/stop não deixam thread órfã), e `pause`/`resume` estacionam/
  retomam o carregador dela.
- **Eventos**: `Finished(antiga)` + `Started(nova)` no engate (a nova é a
  tocando desde o primeiro frame misturado); a fronteira de uma troca
  anterior precisa ter sido ouvida antes de engatar outra (`pending`).
- **Limiter persistente** (achado no caminho): o look-ahead de 8 ms agora
  atravessa os blocos (antes era recriado a cada bloco — cortaria 8 ms em
  cada um) e `drain()` no `close_stream` devolve a cauda (nada se perde
  no fim nem na troca de taxa). Roda só com crossfade configurado e fora
  do bit-perfect.
- **Limiter normalizado**: as amostras vão em ±1 (como a referência);
  antes iam na escala crua do i16, o limiar de 0 dB disparava em tudo e o
  ganho desabava — áudio mudo em `volume != 1.0` com crossfade ligado.
- **`promote_next`**: um slot já `Ready` era derrubado a cada pump (o
  `take` cego) — a pré-carga recomeçava a cada volta, a prontidão piscava
  e o engate atrasava. Slot pronto agora fica.
- **`LoadShared`** conta frames empurrados (`pushed`) e o total no fim
  natural (`total_frames`) — o fade mede o resto exato quando já está
  todo no anel.

### Pino (binding): `long_crossfade_stays_audible`

Duas faixas `fade.mp4` (15 s, AAC-LC 44,1 kHz; a antiga por DASH de 8
segmentos), `SetCrossfade(10)`, volume 0.5, saída gravada com passinho de
~11× tempo real:

- a janela de 10 s inteira é a soma **exata** `nova·sin + antiga·cos`
  (`check_fade_window`), **inclusive além dos 3 s do anel**;
- em 3,5 s e 5 s depois do começo do fade a antiga ainda contribui de
  verdade (o que sai ≠ `nova·rise`), provando que o decodificador dela
  continuou enchendo o anel;
- se tivesse parado no começo do fade, o resto da janela seria silêncio
  e a soma divergiria.

Nota honesta sobre o "FakeFetch/decode counter" pedido: o demuxer MP4
(symphonia) lê o stream fragmentado **inteiro no open** (os 8 segmentos
são buscados em 0,4 ms, antes de qualquer som), então contagem de fetch
não distingue "parou de decodificar": o pino usa o PCM da antiga na
janela inteira, que é a prova direta e mais forte. O fixture novo
(`fade.mp4`, 245 KB) e o `dash_parts_of` estão no `NOTICE.md`.

`crossfade_equal_power_and_cap` foi reescrito para a semântica nova: duas
faixas de 15 s, crossfade 10 s (a nova entra aos 5 s, janela de 10 s
exata) e o teto de 13→12 s (o fade começa aos 3 s; a saída encurta 12 s).

### Verificação

- `nix develop -c cargo test -p tidalgpui-engine` → 103 PASS (o app: 101+4).
- clippy `-D warnings` limpo; `scripts/check.sh` → exit 0; smoke → 124.

---

# Task 6b — qualidade adaptativa entre faixas (F4)

> **Status: DONE** — adaptativo no `tidalgpui-engine` (medidor + evento) e no
> `app` (degrau aplicado na resolução do manifesto da PRÓXIMA faixa). Crossfade
> e limiter (6a) NÃO foram tocados.

## Commits (main)

1. `be8dee0 feat(engine): medidor adaptativo` — verde sozinho (engine 110 PASS,
   app 102 PASS com o braço mínimo do evento novo; clippy limpo).
2. `382b759 feat(app): qualidade adaptativa entre faixas` — verde com
   `scripts/check.sh` completo e smoke.

## O que foi feito

### `crates/engine/src/adaptive.rs` (novo)

- `pub enum SuggestedQuality { Down, Keep, Up }` — o engine segue TIDAL-free:
  só a DIREÇÃO atravessa; a escada mora no app.
- `pub struct Meter` — porta a política do shaka/TidalFast: `MIN_BYTES =
  128 KiB`, `SUSTAINED_US = 8 s`, `KEEP_TARGET = 0.95`, `UP_TARGET = 0.85`,
  `UP_AFTER = 2` janelas seguidas. Um stall devolve `Down` na hora e zera a
  sequência de Up; abaixo de `need / 0.95` desce; com `bps · 0.85 ≥ need` por
  duas janelas sobe. `begin(required_bps)` por faixa, `reset()` por fila;
  `observe(Window) -> Option<SuggestedQuality>` (None = mantém).
- `pub struct Window { bytes, micros, finished, stalled }` — uma janela de
  busca. `finished` dispensa os 8 s (a faixa inteira já veio).

### O que alimenta o medidor (e por que ainda faz sentido no pipeline F2)

- `source.rs` ganhou `FetchStat { bytes, micros, complete }` no `LoadShared`.
  `open_source` mede cada `Fetch::get_bytes` (HttpFile: o arquivo inteiro;
  DASH: init + cada segmento, no `DashReader`). `complete` marca a fonte lida
  até o fim.
- O pipeline baixa o arquivo inteiro antes do som: a janela natural é a busca
  INTEIRA da faixa — sem rajada de pico decidindo sozinha. `required_bps` é o
  próprio fluxo medido (`bytes codificados · 8 ÷ duração`), o baseline da
  faixa inteira; a decisão compara a taxa medida da busca com ele.
- Decode local não entra na taxa (não é rede); uma decodificação que não
  acompanha aparece como **anel seco no meio da faixa** (`Current::starved`,
  marcado no `write_chunk` só depois de já ter soado) e vira `Down` — com
  arquivo inteiro não há stall de rede DURANTE a faixa, então o stall que
  sobra é esse, e a direção é a mesma. Janelas parciais de 8 s continuam
  aceitas pelo `Meter` para DASH.
- `Event::QualitySuggestion { track_id, direction }` é emitido no FIM da faixa
  (natural, `on_ring_drained`; e no início do crossfade, para a faixa depois
  dele). `track_id` é a faixa MEDIDA. `Keep` não vira evento.

### Ordem "próxima faixa, nunca no meio" (a costura nova)

- `Resolver` ganhou `apply_quality(direction) -> bool` (default `false`): o
  app move o degrau e diz se ele MUDOU de verdade. O motor chama isso ANTES de
  resolver a faixa seguinte; se mudou, descarta a pré-carga resolvida no
  degrau antigo (a resolução nova usa o degrau novo). Se o clamp do app não
  mudou nada (Up no teto, Down no piso), a pré-carga fica e o gapless não é
  perdido à toa. O evento `QualitySuggestion` continua saindo para a UI; o
  `Player::apply` não mexe em qualidade (já aplicada, e nunca na faixa
  corrente).

### `crates/app/src/player.rs`

- `AdaptiveQuality { requested, next }`: a pedida nas Settings é o TETO;
  `next` é o que a PRÓXIMA `playback_info` pede. Mapeamento explícito da
  escada `Low < High < Lossless < HiResLossless` (`step_up`/`step_down`);
  `Up` = `min(step_up, requested)`, `Down` = `step_down` com piso `Low`.
- `TidalResolver` guarda o estado (`Arc<Mutex<AdaptiveQuality>>`), implementa
  `apply_quality` (devolve se mudou) e lê `next()` em cada `resolve` — uma
  resolução = uma faixa. O preflight de metadados da fila (`resolve()` livre,
  catálogo + `actual_quality`) continua na qualidade pedida; é só rótulo.
- Adaptativo sempre ligado (paridade TidalFast); sem setting novo nesta fase.

## Testes (Step 1 primeiro: vermelho confirmado)

Binding, todos PASS:

- `adaptive_suggests_down_on_stall` (engine, `Meter`)
- `adaptive_up_after_two_windows` (engine, `Meter`; reinício da sequência)
- `suggestion_applies_to_next_track_only` (app, `AdaptiveQuality`)
- `suggestion_never_above_requested` (app; Up no teto é no-op)
- `suggestion_never_below_low` (app; Down no piso é no-op)

Extras: `adaptive_steps_down_below_the_keep_target`,
`adaptive_stall_restarts_the_up_streak`, `adaptive_short_or_small_windows_change_nothing`,
`adaptive_engine_up_after_two_fast_tracks` (evento real no FIM da 2ª faixa),
`adaptive_engine_suggests_down_on_a_slow_fetch` (evento real com busca lenta).

## Verificação

- `nix develop -c cargo test -p tidalgpui-engine` → **110 PASS** (era 103).
- `nix develop -c cargo test -p tidalgpui` → **105 PASS** (era 102).
- clippy `-p tidalgpui-engine -p tidalgpui --all-targets -D warnings` → limpo.
- `scripts/check.sh` (workspace) → **exit 0**.
- `nix develop -c timeout 8 cargo run -p tidalgpui` → **124**.

## Concerns / limites documentados

- O engine não conhece a taxa do degrau ACIMA; `Up` usa como proxy a folga de
  17,6 % sobre a taxa da faixa atual (`need / 0.85`). O app clampa no teto e a
  janela seguinte corrige um degrau alto demais — é o preço de manter a
  escada TIDAL fora do engine (a alternativa seria o app informar o próximo
  `need`, que é a mesma escada por outro nome).
- Com crossfade ligado, a próxima faixa já engatou antes do fim da antiga:
  a sugestão medida no início do fade vale para a faixa DEPOIS dela. Crossfade
  default 0; sem crossfade a regra é exata.
- DASH com seek mede só os bytes buscados ÷ duração inteira (subestima a
  taxa); não afeta o caminho BTS, que é o do app nesta fase.
- `actual_quality` do preflight de metadados é o da qualidade PEDIDA, não do
  degrau adaptativo; o `Started`/manifesto que toca é que usa o degrau.
