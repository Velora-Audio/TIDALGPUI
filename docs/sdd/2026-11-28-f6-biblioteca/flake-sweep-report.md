# Flake sweep — suíte UI (`tidalgpui`) sob carga

Base: `f73c977`. Fix: `d665af8` + `66bc940`. Data: 2026-11-28.

## Medição (antes)

Um único `nix develop` shell, laço `cargo test --workspace`:

- runs 1–12: 1× `cargo test -p tidalgpui` em paralelo a cada 3º run (carga moderada).
- runs 13–20: `cargo test -p tidalgpui` + `cargo test -p tidalgpui-engine` em paralelo (carga pesada).
- Total antes: **20 runs, 19 verdes, 1 vermelho**.

| teste | falhas/runs | mensagem |
|---|---|---|
| `shell::pages::header::tests::sticky_bar_on_radio_page` | 1/20 (run 9, sob carga) | `panicked at crates/app/src/shell/pages/header/tests.rs:854: assertion failed: visible(cx, app.window, "sticky-bar")` |
| demais (~750 testes: app 319, engine 122, tidal 204, outros) | 0/20 | — |

Page-header e dialog relatados não reproduziram em 20 runs (0/20); o mesmo root compartilhado os cobre.

## Causas-raiz

1. **Sinal de espera errado no teste da rádio (bug real do teste).**
   `RadioView::sticky()` devolve `None` em `Loading` e só existe em `Ready`,
   mas `on_artist_route(..., "radio-actions")` voltava já em `Loading`
   (`radio-actions` existe nos dois estados). O teste rolava 600 px e fazia
   `assert!(visible("sticky-bar"))` imediato: em `Loading` não há barra,
   falha. Sob carga a janela `Loading` (rede atrasada) é mais larga → 1/20.
   A página de artista não tem esse furo (o esqueleto não tem `artist-actions`,
   então esperar por ele já é `Ready`).
2. **Runtime tokio estático de 2 workers faminto (recurso compartilhado).**
   ~20 testes de UI rodam em paralelo no mesmo processo, cada um com seu
   `TestServer` + cliente nesse runtime (`crates/app/src/runtime.rs`).
   Com `cargo test --workspace` + suíte em paralelo, a rede atrasa e os
   timeouts de 3 s (`on_album_page`, `on_artist_route`, `page_play…`) e 5 s
   (`wait` dos diálogos/sidebar) ficam no limite. `on_album_page` ainda
   passeava sem `run_until_parked`, contando só com o step interno do `timer`.

Suspeitos eliminados: portas do `test_server` (127.0.0.1:0 efêmeras, estado
por servidor), env vars (`autostart` já serializa por mutex), tempdirs/
`AppDirs`/`AccountCache`/`Pages` (únicos por teste), `FakeOutput`/`MemoryStore`
(novo `Arc` por teste), timers do executor (com `allow_parking` o `timer`
avança o relógio virtual pelo tempo real parado + `run_until_parked` roda o
pronto — o padrão `wait` dos diálogos já era o certo, só o timeout era curto).

## O que mudou

- `d665af8` `fix(app): runtime maior nos testes contra a fome sob carga`:
  `worker_threads(if cfg!(test) { 8 } else { 2 })` + teste dos nomes passa a
  provar 8 tarefas. Produção continua com 2.
- `66bc940` `test(app): barra fixa da rádio espera a página pronta`:
  `on_artist_route` só volta com `radio-row-0` visível quando se pediu
  `radio-actions` (sinal de `Ready`, não de `Loading`); novo `wait_visible`
  (sinal, 500×10 ms com `run_until_parked`) após a rolagem nas duas sticky
  (rádio e artista, mesma corrida de um quadro via `request_animation_frame`);
  `on_album_page` e `page_play…` 300→500 iterações + `run_until_parked` onde
  faltava. Nenhuma asserção enfraquecida, nenhum `#[ignore]`.

## Verificação (depois)

Comando: `nix develop -c bash /tmp/opencode/flake-sweep/verify.sh`
(= `cargo test --workspace` ×20; runs 3,6,9,12,15,18 com
`cargo test -p tidalgpui` + `cargo test -p tidalgpui-engine` em paralelo).
Resultado: **20/20 verdes** (app 319, engine 122, tidal 204 por run).
`scripts/check.sh` (fmt + clippy `-D warnings` + `cargo test --workspace`) verde
nos dois commits. Binário do app nunca executado.

| teste | antes | depois |
|---|---|---|
| `sticky_bar_on_radio_page` | 1/20 | 0/20 |
| workspace completo | 19/20 | 20/20 |

## Concerns

- 8 workers mascaram, não eliminam, atrasos de rede sob carga extrema; os
  `wait` de 5 s continuam timeouts de parede (sinal + backstop), não espera
  infinita por sinal.
- A medida do cabeçalho (`HeaderEnd`/`page_top` via `on_children_prepainted` +
  `request_animation_frame`) continua dependendo de um quadro extra após a
  rolagem — o `wait_visible` cobre, mas uma mudança de layout (capa, bio)
  entre a medida e a rolagem ainda pode deslocar o limiar por um quadro.
- Nada conferido ao vivo nem contra o TIDAL real; só `test_server` local.
