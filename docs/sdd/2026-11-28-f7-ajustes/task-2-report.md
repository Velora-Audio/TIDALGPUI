# Task 2 — relatório: EQ e AutoEq (F7)

## O que foi feito

- `crates/engine`: novo `eq::Processor` (5 bandas paramétricas estilo APO,
  Q 1.0, preamp de escalonamento) + curvas AutoEq embutidas por modelo
  (`AUTOEQ_MODELS`, subconjunto inicial aproximado — documentado no módulo).
  Cadeia: anel → volume → crossfade → EQ → limiter → saída; EQ ativo força
  o limiter junto, flat/desligado nem decodifica (passthrough bit-exato).
  `Command::SetEq`, reset de estado por faixa, `EqSettings` com builders.
- `crates/app`: `Route::Equalizer` + página (bandas ±12 dB em passos de
  0,5 dB, preamp, 5 presets, 6 modelos AutoEq, reset), persistida por conta
  (`Settings.equalizer` + `eq_of`/`edit_eq`); entrada em Ajustes → Áudio.
  `Player::apply_eq` (montagem, restart e troca de conta via observador da
  página). Strings em `messages` com chaves `eq.*` + `equalizer.*`.

## TDD (vermelho primeiro)

- Motor: `eq.rs` criado com os 4 testes contra stubs `todo!()` →
  `cargo test -p tidalgpui-engine eq::` falhou com os 4 em pânico (motivo
  certo: DSP inexistente). Implementado → 4/4 verdes de primeira.
- App: `equalizer.rs` stub (só `eq-stub`) + teste real → falhou com
  `faltam as bandas` (motivo certo: página sem UI). Implementada →
  verde. Ajuste lateral: `with_band(ix)` fora da faixa passou a ignorar
  em vez de `debug_assert` (o teste de clamp o exercita).

## Verificação

- `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui`: 147 + 4
  (engine), 393 (app, 3 ignorados) — tudo verde.
- `cargo clippy --workspace --all-targets -D warnings` → 0 (1 `needless_range_loop`
  corrigido no caminho).
- `scripts/check.sh` → exit 0.
- `nix build .#default -L` → 0 (nota: o sandbox do nix só empacota arquivos
  rastreados — o build exigiu os commits feitos; ver Commits).
- Fumaça isolada → 124, sem pânico: HOME/XDG_* temporários, XDG_RUNTIME_DIR
  próprio com symlink do socket Wayland real, sem D-Bus, slot
  `$RT/tidalgpui` criado isolado. Avisos só de ambiente estéril
  (locale, fontes, cofre inacessível → segue deslogado).

## Testes (nomes do brief em negrito)

- **engine**: `eq_flat_is_bit_exact`, `eq_boost_clamped_by_limiter`,
  `autoeq_preset_applies_curve` (+ `gains_clamp_and_unknown_slugs_are_none`,
  `eq_chain_applies_before_limiter` — EQ audível na cadeia, pico sem estouro).
- **app**: `equalizer_page_applies_preset_and_persists` (seções, preset,
  ±0,5 dB, AutoEq hd-650, desligar zera o motor, entrada pelos Ajustes),
  `equalizer_defaults_flat_and_persists_per_account`.

## Commits (PT, atômicos)

- `86d814c feat(engine): equalizador antes do limiter`
- `398c6ee feat(app): página do equalizador`

## Para a Task 4 (i18n)

- Chaves novas em `messages.rs`: `equalizer.title`, `settings.audio.equalizer.*`,
  `equalizer.enable*`, `equalizer.bands/preamp/presets/autoeq*`,
  `equalizer.preset.{flat,bass-boost,treble-boost,vocal,loudness}`,
  `equalizer.custom`, `settings.audio.equalizer.open`. Nomes de modelos
  AutoEq são nomes próprios (sem tradução). `ALL` já os inclui na futura
  cobertura de catálogo.

## Ressalvas

1. Página não conferida visualmente em janela real (só teste de UI
   headless); estreita/não-estreita segue o mesmo `max_w` dos Ajustes.
2. Curvas AutoEq são aproximações de 5 bandas, não a base fiel — importação
   fiel é trabalho futuro (documentado no `eq.rs`).
3. Sem conta logada a página mostra só o aviso (a shell exibe o login no
   lugar — mesmo padrão dos Ajustes).
4. Botões ± no teto (±12 dB) são no-op silencioso; o valor exibido mostra o
   clamp.
