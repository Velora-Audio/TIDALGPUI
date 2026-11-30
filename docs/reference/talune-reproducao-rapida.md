# Talune — reprodução rápida: o que aproveitar do TidalGPUI

> **AVISO EXPLÍCITO: o foco deste repositório é o TidalGPUI. Nada neste
> documento — e nada no código citado — foi adaptado para o Talune.**
> O que segue é leitura futura para o Talune (Velora Audio): técnicas que o
> Talune já tem e o TidalGPUI aproveitou (ou deixou de aproveitar), mais o
> índice dos planos/specs/levantamentos que o Talune pode reaproveitar como
> referência. Qualquer porte para o Talune precisa de análise e adaptação
> próprias; este arquivo não é um patch aplicável lá.

## 1. Técnicas de reprodução rápida (Talune → TidalGPUI)

Cada item traz arquivo:linha dos dois lados e o ticket de latência (T41–T46)
que o cobre no TidalGPUI.

### 1.1 Resolver fora da thread do motor (T43)

- Talune: `talune-player/src/player.rs:946` (`spawn_track` via
  `runtime.spawn` + canal de `loads`, poll em `:975`).
- TidalGPUI: `crates/app/src/player.rs:4114` e `:4162` (resolve com
  `block_on` na thread do motor) + `crates/engine/src/player.rs:1242`
  (`begin_track_at` com resolve síncrono).
- Situação: **não aproveitado** — o TidalGPUI ainda resolve na thread do
  motor; paralelizar aqui é o T43.

### 1.2 Um manifesto só por faixa (T42)

- Talune: `talune-playback/src/lib.rs:19` (`playback_manifest`: 1 chamada a
  `track_manifests`, com fallback a `playback_info` só em erro).
- TidalGPUI: `crates/app/src/player.rs:3944` (`resolve_one`: `api.track` +
  `playback_info` seriais) e `:4163` (mesmo par no `LibraryResolver`).
- Situação: **não aproveitado** — T42 (paralelizar catálogo + manifesto).

### 1.3 Cache de áudio por faixa+qualidade (T45/T46)

- Talune: `talune-playback/src/cache.rs:49` (chave faixa+qualidade), `:76`
  (store atômico), `:296` (prune LRU); find-first em `lib.rs:45` e
  `stream/source.rs:110`. TidalFast faz o mesmo em `decode.rs:858`
  (`cache.get` antes de `catalog.stream`).
- TidalGPUI: sem cache de play (só `.part` de download em
  `crates/engine/src/download.rs:104`).
- Situação: **não aproveitado** — T45/T46.

### 1.4 Prefetch da próxima faixa (T43/T44)

- Talune: `talune-player/src/player.rs:32` (janela de 30 s), `:1184`
  (`maybe_preload`) + `DecodedSource` em RAM (`source.rs:44`) pronto no
  `NextSlot`.
- TidalGPUI: `crates/engine/src/player.rs:57` (janela de 15 s) e `:1802`
  (o pré-resolve também bloqueia a thread).
- Situação: **parcialmente aproveitado** (a janela existe, menor e
  bloqueante) — T43/T44.

### 1.5 Pipeline progressivo fetcher → decoder (T41/T44)

- Talune: `fetch.rs:120` (canal mpsc 3 entre fetcher e decoder) +
  `stream/decode.rs:516` (`spawn_decoder` em thread).
- TidalGPUI: `source.rs:460` (`get_bytes` sequenciais) + `adaptive.rs:13`
  (baixa o arquivo inteiro antes do som) + `ring.rs:37` (anel de só 3 s).
- Situação: **não aproveitado** — T41/T44.

### 1.6 Pipe/dispatch fora do caminho crítico (insumo T44)

- Talune: `talune-engine-pipe/session.rs:35` (só famílias de eventos
  playback/track/...) + dispatch em `lib.rs:277` (retransmite
  `PlayerEvent`); resolve de fundo serial em `app/player.rs:3984`
  (`for`+`await`, ordem preservada sem concorrência).
- Situação: **insumo de desenho** para o T44 (concorrência limitada com
  ordem preservada).

### Lacunas conhecidas (não provadas aqui)

- Origem do "máximo 4 resoluções" da T44: nenhum semáforo/limite 4 no
  Talune (só 1 `NextSlot` + abort em `player.rs:1232`); o número deve vir
  do recon r7, não provado.
- T41 sem números: análise estática, nenhum bench com `TestServer`
  executado aqui.
- `talune-audio`/`talune-core`: grep vazio em playback/player; papel na
  latência não avaliável (são formato/protocolo).
- Caso dominante do autor (filtro explícito on/off em `allows_all`) não
  medido; com filtro ligado o custo é 2 round-trips seriais.

## 2. Índice reaproveitável pelo Talune

Nomes reais conferidos com `ls` em 2026-11-30. O que está na branch
`feat/paridade-tidalfast` é lido com
`git show feat/paridade-tidalfast:<caminho>` sem trocar de branch.

### 2.1 Planos — `docs/superpowers/plans/` (branch atual)

- `2026-11-26-f0-fundacao.md`
- `2026-11-26-f1-conta-catalogo.md`
- `2026-11-26-f2-tocar.md`
- `2026-11-26-roadmap.md`
- `2026-11-27-f3-5-lacunas.md`
- `2026-11-27-f3-navegacao.md`
- `2026-11-27-f4-reproducao-completa.md`
- `2026-11-27-f5-sistema.md`
- `2026-11-28-f6-biblioteca.md`
- `2026-11-28-f7-ajustes.md`
- `2026-11-29-f8-extras.md`

### 2.2 Plano de paridade (só em `feat/paridade-tidalfast`)

- `docs/superpowers/plans/2026-11-29-paridade-tidalfast.md` — plano de
  paridade TidalGPUI × TidalFast (T1–T18; latência nas ondas finais).
- Referência de comportamento: `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`;
  KIT GPUI em `/home/gusmunix/Developer/TidalGPUI/labs/GPUI-KIT`.

### 2.3 Specs — `docs/superpowers/specs/`

- `2026-11-26-tidalgpui-design.md` (branch atual).
- `2026-11-29-paridade-tidalfast-design.md` (só em
  `feat/paridade-tidalfast`; decisões R1–R12 + pedido do autor).

### 2.4 Levantamentos — `docs/recon/` (branch atual)

- `f1-recon-talune-api.md` / `f1-recon-tidalfast-api.md`
- `f2-recon-talune-audio.md` / `f2-recon-tidalfast-playback.md`
- `f3-recon-navigation.md`
- `f4-recon-playback.md` (reprodução completa; base dos tickets T41–T46)
- `f5-recon-platform.md`
- `f6-recon-library.md`

### 2.5 Levantamentos de paridade (só em `feat/paridade-tidalfast`)

- `docs/recon/paridade-2026-11-29/r1-config.md`
- `docs/recon/paridade-2026-11-29/r2-album.md`
- `docs/recon/paridade-2026-11-29/r3-artista.md`
- `docs/recon/paridade-2026-11-29/r4-home.md`
- `docs/recon/paridade-2026-11-29/r5-player.md`
- `docs/recon/paridade-2026-11-29/r6-sidebar-playlist.md`
- `docs/recon/paridade-2026-11-29/r7-latencia.md` (origem provável do
  "máximo 4" da T44 — confirmar aqui antes de citar)

### 2.6 Testes que cobrem o comportamento citado

- Busca de settings (título+nome+ajuda, dobra sem acento):
  `crates/app/src/shell/pages/settings/tests.rs:466`
  (`settings_search_matches_row_name_and_help`).
- Player bar (token + `.occlude()` anti-click-through):
  `crates/app/src/shell/player_bar/tests.rs` (10 testes).
- PiP morto removido da barra: `bar_sem_pip_morto` em
  `crates/app/src/shell/player_bar/tests.rs`.
- Liked no topo da sidebar: `library::tests::liked_songs_lead_the_sidebar_without_a_pin`
  (`crates/app/src/library.rs:278`, `:165`).
- Home sem seção de artistas: `home_top_artists_section_gone`
  (`crates/app/src/shell/pages/home.rs:1214`).

## 3. Aviso final (reafirmação)

O foco é o TidalGPUI; **nada foi adaptado para o Talune**. Este arquivo é
fonte de leitura futura, não patch. Ao portar, revalidar cada arquivo:linha
dos dois lados — os caminhos do TidalGPUI mudam a cada onda.
