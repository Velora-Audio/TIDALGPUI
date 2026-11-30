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
- TidalGPUI: `crates/engine/src/player.rs:1361`
  (`start_current_resolve` despacha numa `thread::spawn` em `:1378` e a
  resposta volta como `Msg::ResolveDone`) + `:1318` (`begin_track_at`
  só agenda; a troca/morte de resolução vive em `on_resolve_done`).
- Situação: **aproveitado** — o manifesto resolve fora da thread do
  motor como no Talune (T43, testado em
  `crates/engine/src/player_tests.rs:1212`
  (`stop_answers_before_a_slow_resolve_finishes`) e `:1229`
  (`next_answers_before_a_slow_resolve_finishes`)).

### 1.2 Um manifesto só por faixa (T42)

- Talune: `talune-playback/src/lib.rs:19` (`playback_manifest`: 1 chamada a
  `track_manifests`, com fallback a `playback_info` só em erro).
- TidalGPUI: `crates/app/src/player.rs:4514` (`resolve_one` recebe o
  `ManifestCache` de `:4692`, criado em `:1510`) + `:4279`
  (`finish_online_resolve` guarda o manifesto para o motor consumir sem
  refetch, uso único) + `:4535` (sem filtro ativo, catálogo e manifesto
  vêm em paralelo via `tokio::join!`); o `LibraryResolver` consome o
  mesmo cache e o retry de um expirado resolve de novo
  (`crates/engine/src/player_tests.rs:1261`
  (`expired_load_resolves_again_instead_of_reusing`)).
- Situação: **aproveitado** — um manifesto só por faixa (T42, testado
  em `crates/app/src/player/tests.rs:530`
  (`fase1_manifesto_sem_refetch_no_motor`) e `:595`
  (`manifesto_expirado_e_buscado_de_novo`)).

### 1.3 Cache de áudio por faixa+qualidade (T45/T46)

- Talune: `talune-playback/src/cache.rs:49` (chave faixa+qualidade), `:76`
  (store atômico), `:296` (prune LRU); find-first em `lib.rs:45` e
  `stream/source.rs:110`. TidalFast faz o mesmo em `decode.rs:858`
  (`cache.get` antes de `catalog.stream`).
- TidalGPUI: `crates/engine/src/cache.rs:148` (`find` por
  faixa+qualidade; `.part`, vazio ou ausente nunca servem) + `:246`
  (`store` atômico com lado de metadados para o filtro) + `:277`
  (`prune` LRU por mtime, teto padrão de 2 GiB) + controles nas
  Configurações (`crates/app/src/settings.rs:267`, página de
  armazenamento).
- Situação: **aproveitado** — cache de áudio LRU (T45/T46, testado em
  `crates/app/src/player/tests.rs:4621`
  (`cache_segunda_reproducao_sem_rede`), `:4695`
  (`cache_respeita_o_filtro_mesmo_sem_rede`) e `:4755`
  (`cache_controles_do_player_valem_na_hora`)).

### 1.4 Prefetch da próxima faixa (T43/T44)

- Talune: `talune-player/src/player.rs:32` (janela de 30 s), `:1184`
  (`maybe_preload`) + `DecodedSource` em RAM (`source.rs:44`) pronto no
  `NextSlot`.
- TidalGPUI: janela de 15 s (`crates/engine/src/player.rs:57`,
  `PRELOAD_REMAINING_SECS`, contra 30 s no Talune) com pré-resolve fora
  da thread (`:2071` `maybe_preload` via `thread::spawn` em `:2123`,
  com `pending_preload`); a fase 2 resolve o resto do contexto com
  concorrência limitada a 4 e ordem preservada por índice
  (`crates/app/src/player.rs:146`, `BG_RESOLVE_LIMIT`, via
  `resolve_in_order` em `:4309`, semáforo + âncora no índice).
- Situação: **aproveitado** — a janela segue menor (15 s vs 30 s), mas
  o bloqueio saiu e a fase 2 é concorrente (T43/T44, testado em
  `crates/app/src/player/tests.rs:4571`
  (`fase2_concorrente_preserva_ordem_e_limita_em_4`)).

### 1.5 Pipeline progressivo fetcher → decoder (T41/T44)

- Talune: `fetch.rs:120` (canal mpsc 3 entre fetcher e decoder) +
  `stream/decode.rs:516` (`spawn_decoder` em thread).
- TidalGPUI: `crates/engine/src/source.rs:476` (`get_bytes` traz o
  corpo inteiro antes do 1.º PCM; r7 §1 etapas 9–10 ainda vale) +
  `crates/engine/src/ring.rs:37` (anel de só 3 s). Sem canal
  fetcher → decoder nem `spawn_decoder`: o BTS segue inteiro.
- Situação: **não aproveitado** — o progressivo segue futuro (R10,
  adiado de novo na T45/T46; ver `docs/reference/talune-lacunas.md`
  §2 com os números da T41). T41 mediu, T44 não paralelizou este
  trecho.

### 1.6 Pipe/dispatch fora do caminho crítico (insumo T44)

- Talune: `talune-engine-pipe/session.rs:35` (só famílias de eventos
  playback/track/...) + dispatch em `lib.rs:277` (retransmite
  `PlayerEvent`); resolve de fundo serial (`for`+`await`, ordem
  preservada sem concorrência).
- Situação: **insumo de desenho aproveitado** pelo T44 —
  `crates/app/src/player.rs:4309` (`resolve_in_order`: semáforo de 4
  com âncora no índice, ordem preservada com concorrência).

### Lacunas conhecidas (não provadas aqui)

- O "máximo 4 resoluções" da T44 é decisão própria (não vem do
  Talune: lá só há 1 `NextSlot` + abort em `player.rs:1232`, sem
  semáforo/limite 4): `BG_RESOLVE_LIMIT = 4` em
  `crates/app/src/player.rs:146`, imposto pelo semáforo do
  `resolve_in_order` (`:4309`) e travado pelo teste `:4571`.
- T41 agora tem números: `docs/recon/t41-medicao-latencia.md` (bancada
  com `TestServer` e atraso configurável por rota): clique → primeiro
  som ≈ 6,7 ms (rede local, cache frio; 4 rodadas em 6,6–6,8 ms);
  ressalvas no próprio doc — `first_write` carrega 20 ms do
  `PacingOutput` (artefato da bancada); em WAN o Δ vira o tamanho da
  faixa (manifesto duplo = 2 RTTs seriais); `output_open_start`
  (4,7 ms) por medir no ALSA real.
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
- Latência T41–T46: `latencia_spans_em_ordem_com_atraso_configuravel`
  (`crates/app/src/player/tests.rs:657`),
  `fase1_manifesto_sem_refetch_no_motor` (`:530`),
  `fase2_concorrente_preserva_ordem_e_limita_em_4` (`:4571`),
  `cache_segunda_reproducao_sem_rede` (`:4621`); no motor
  `stop/next_answers_before_a_slow_resolve_finishes`
  (`crates/engine/src/player_tests.rs:1212`, `:1229`).

## 3. Aviso final (reafirmação)

O foco é o TidalGPUI; **nada foi adaptado para o Talune**. Este arquivo é
fonte de leitura futura, não patch. Ao portar, revalidar cada arquivo:linha
dos dois lados — os caminhos do TidalGPUI mudam a cada onda.
