# T41 — Medição de latência clique → primeiro som (antes das otimizações)

Bancada e baseline para os tickets de otimização (T42–T46). Números reais
medidos em 2026-11-30, com a instrumentação da própria T41.

## A interface

`TIDALGPUI_LAT=1` imprime uma linha por span no stderr, sem URL nem token:

```text
lat op=<etapa> track=<id> t_ms=<ms desde o clique>
```

Só nomes fixos de etapa + id numérico + tempo (o tipo `Span` nem tem campo
para segredo). Fora da variável, os spans não existem (no-op). Módulo:
`crates/engine/src/latency.rs`. Nos testes, `latency::set_forced(true)` +
`latency::recorded_for(id)` no lugar da variável (o ambiente é global e os
testes rodam em paralelo — cada reprodução filtra pelo id único da faixa).

## A bancada

Teste `latencia_spans_em_ordem_com_atraso_configuravel`
(`crates/app/src/player/tests.rs`): um `play_context` de 2 faixas contra o
`TestServer`, com **atraso configurável por rota** (`with_delay`):

- clicada: catálogo + playbackinfo sem atraso (caminho do som);
- outra faixa: catálogo e playbackinfo com 250 ms cada (fase 2 lenta).

Comando (na raiz do workspace, com as libs 64-bit do `/nix/store`):

```sh
export NO_PROXY=127.0.0.1,localhost
export LD_LIBRARY_PATH=<alsa-lib-64>/lib:<dbus-lib-64>/lib:<fontconfig-lib-64>/lib:<freetype>/lib:<libxkbcommon-64>/lib:<libxcb-64>/lib:<libXau-64>/lib:<libXdmcp-64>/lib
export PKG_CONFIG_PATH=$PWD/target/pkgconfig:<fontconfig-dev>/lib/pkgconfig:<dbus-dev>/lib/pkgconfig:<freetype-dev>/lib/pkgconfig
cargo test -p tidalgpui --bin tidalgpui player::tests::latencia -- --nocapture
```

## O caminho crítico medido (cache frio, BTS, rede local)

| # r7 | Etapa | Span | t_ms | Δ etapa |
|---|---|---|---|---|
| 1 | Clique (geração + contexto) | `click` | 0.0 | — |
| 2 | Fase 1 despachada ao runtime | `f1_spawn` | 0.0 | +0.0 |
| 3 | Loja local consultada | `f1_local_store` | 0.2 | +0.2 |
| 4 | GET 1 catálogo voltou | `f1_track_get` | 0.6 | +0.4 |
| 5 | Filtro de conteúdo passou | `f1_filter` | 0.6 | +0.0 |
| 6 | GET 2 playbackinfo voltou | `f1_playbackinfo` | 1.0 | +0.4 |
| 7 | Load cedo enviado / recebido | `f1_load_send` / `engine_begin` | 1.1 / 1.2 | +0.1 |
| 8 | GET 3 playbackinfo (de novo) | `resolver_playbackinfo` / `engine_resolve` | 1.5 / 1.5 | +0.3 |
| 9–10 | Fonte aberta (BTS: arquivo inteiro) | `load_first_byte` | 1.8 | +0.3 |
| 11 | Primeiro PCM (params definitivos) | `load_first_pcm` | 2.0 | +0.2 |
| 12–13 | Saída aberta e iniciada | `output_open_start` | 6.7 | +4.7 |
| 15 | Started emitido / UI em Playing | `started` / `started_ui` | 6.7 / 6.7 | +0.0 |
| 14 | Primeiro bloco na saída | `first_write` | 26.9 | +20.2* |
| 16 | Fase 2 terminou (fora do som) | `phase2_total` | 505.7 | +503.7† |

**Totais: clique → primeiro som (`started_ui`) ≈ 6.7 ms**; clique →
`Started` do motor ≈ 6.7 ms. Estável em 4 rodadas (6.6–6.8 ms; fase 2 em
504–507 ms).

\* O `first_write` carrega um sono de 20 ms do `PacingOutput` (a saída falsa
do teste simula o consumo do dispositivo): artefato da bancada, não do app.
† A fase 2 resolve a outra faixa em série: 2 × 250 ms de atraso injetado +
RTTs — e **não atrasa o som** (o `started_ui` sai 500 ms antes dela).

## O que os números dizem (para T42–T46)

- **Manifesto duplo (T42):** o playbackinfo paga 2 RTTs seriais no caminho
  do som (`f1_playbackinfo` 1.0 ms + `resolver_playbackinfo` 1.5 ms). Com
  RTT real de WAN, são 2 viagens inteiras a mais que o Talune.
- **Motor bloqueado (T43):** `engine_begin` → `engine_resolve` é espera
  parada no RTT (0.3 ms aqui, 1 RTT na WAN).
- **Fase 2 serial (T44):** 2 faixas = 2 × (catálogo + playbackinfo) em série;
  com atraso de 250 ms por rota, 505.7 ms de `phase2_total`.
- **Abertura de saída (comum):** `load_first_pcm` → `output_open_start`
  custa 4.7 ms até com saída falsa — o maior Δ local; medir de novo no
  ALSA real (H5 do r7).
- BTS baixa o arquivo inteiro antes do 1.º PCM (`load_first_byte` 1.8 ms
  aqui, com fixture local); em WAN esse Δ vira o tamanho da faixa (C4).

## Estado após a auditoria v1 (B1)

- Fase 1 com filtro ligado em paralelo: catálogo + playbackinfo no mesmo
  `join!` do caminho sem filtro; o filtro é aplicado depois e o manifesto
  de uma faixa barrada é descartado (`crates/app/src/player.rs`,
  `resolve_one_uncached`).
- O resolver consome o manifesto da fase 1 sem reconferir o catálogo
  (`LibraryResolver::resolve`): fase 1 + resolve somam 1 GET de catálogo.
- BTS em fluxo por janelas de `Range` (`RangeReader` em
  `crates/engine/src/source.rs`): o 1.º PCM sai sem o arquivo inteiro —
  o `load_first_byte` acima passa a marcar a abertura do fluxo, não o
  fim do download.
