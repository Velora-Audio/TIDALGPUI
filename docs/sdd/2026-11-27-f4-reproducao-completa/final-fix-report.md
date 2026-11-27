# F4 — relatório da leva final (I1, I2, I3 + M1/M2/M3/M5/M6/M9)

**Status:** COMPLETE — commits direto na `main` sobre `8af3ee4`.

## Commits

| Commit | Conteúdo |
|---|---|
| `e53c7aa` `fix(app): teste do sign-out e timer do save` | I1, I3 |
| `d6f3edd` `feat(app): contexto real das páginas na fila` | I2 + naming + report + M2 (o rewrite do `fetch_context` já reaplica o filtro) |
| `f4d16f3` `fix(app): filtros no restore e no drop da barra` | M1, M6 (M2 apontado no commit anterior) |
| `3913692` `fix(engine): limiter durante o fade` | M3 |
| `a2a2d14` `docs(f4): save radio adiado e mapa regra→teste no ledger` | M5, M9 |
| `b564519` `fix(app): aviso de faixa morta não cobre a clicada` | ajuste do I2: um id morto mais adiante não troca o `Playing` da clicada por `Notice` depois do `Started` |
| `2c84101` `fix(app): espera em tempo real no restore da fila` | I3: `until_real` (relógio do sistema + `run_until_parked`) no teste da faixa morta — 20/20 execuções de queue_session verdes |

## O que mudou

- **I1** — `signout_clears_queue_session` agora toca, grava o arquivo pelo
  debounce, cria um arquivo de OUTRA conta, chama `Session::sign_out` (o
  caminho `session_changed` → `queue_session::purge`) e assere que o
  arquivo da conta sumiu e o da outra ficou.
- **I3** — tentei o swap limpo, mas o `gpui-pre 0.3.14` (via `gpui-kit`)
  não expõe `timer` no `ForegroundExecutor` (só `BackgroundExecutor` tem).
  Fiquei no fallback pedido: os três `until(5 s)` de existência de arquivo
  viraram `until(30 s)` com comentário (a condição vira em milissegundos no
  caso normal; 30 s cobre a suíte inteira em paralelo). O debounce de 3 s e
  a gravação atômica no foreground continuam iguais. O teste da faixa morta
  ganhou `until_real` (relógio do sistema + `run_until_parked`): com o
  relógio falso, sob carga 3000 passos de 10 ms simulados levavam minutos
  reais e estouravam o `until` de 30 s — 20 execuções consecutivas de
  `queue_session` passaram.
- **I2** — `Player::play_context(PlayContext, name, ids, StartAt, cx)`
  com famílias reais `tidal:album/playlist/artist/mix` e `list:` (rádio e
  listas sem página continuam `list:`; estação continua
  `tidal:station:…`). `StartAt::Index` faz o load cedo do T3: `Load` de UMA
  faixa + `Place { tracks, at }` quando a resolução do resto volta — só o
  manifesto da clicada é buscado antes do som. O catálogo/`playbackinfo`
  continua sendo resolvido (pill de qualidade real, M7 preservado), agora
  fora do caminho do som. As páginas chamam com o contexto da rota e o
  botão Play usa `play_all` (começo), linha usa `play_from` (índice).
  Janelas seguintes juntam por `Command::ExtendContext` (o
  `Queue::extend_context` do T3, agora exposto; antes do `Place` a página
  espera na `LoadingWindow` e entra junto). O restore refaz contexto real
  pelo catálogo (álbum/playlist/artista/mix paginados) e reaplica o filtro
  de conteúdo (M2). "Playing from" mostra o título que a página carregou
  (`Player::playing_from_name`; o painel prefere o nome ao rótulo
  genérico). O play report usa o URI real (`ALBUM`/`PLAYLIST`/`MIX`/
  `ARTIST`; `list:` e estação como antes).
- **M1** — `queue_engine_track(track, allowed, cx)` aplica o portão de
  conteúdo; `queue_track` passa o veredito do `ContentFilter` e o drop da
  barra usa o `allowed` que o `QueueDrag` carrega.
- **M2** — `fetch_context(api, ContentFilter, uri)` filtra E/IA no
  restore (teste `restore_fetch_applies_the_content_filter`).
- **M3** — `limiter_needed(crossfade_ms, volume, fading)`: com volume de
  volta em 1.0 no meio do fade, o limiter continua enquanto
  `outgoing.is_some()`; sem fade, 1.0 segue passthrough bit-perfect.
- **M6** — `#[allow(dead_code)]` obsoleto do `queue_track` removido.
- **M5** — linha na Saída do plano: "Save radio/queue → playlist adiado até
  create_playlist (F5/F7)".
- **M9** — mapa regra→teste (r.1–r.14 + shuffle/dedupe/recentes/autoplay,
  r.12 sem pino pelo ruling "fila é local") no `docs/superpowers/ledger.md`.

## Testes (novos / binding)

- `play_from_row_starts_immediately` — 45 faixas, clique na 40: `Started`
  na 40 antes do contexto, `FakeFetch` = 1 manifesto no começo; depois o
  Next up é 41..44.
- `playing_from_names_the_context` — álbum `tidal:album:9`, nome
  "Abbey Road", report `ALBUM/9`.
- `context_feeds_late_pages` — `extend_context` junta a janela nova no fim
  da ordem.
- `radio_keeps_list_context` — estação continua `tidal:station:…`
  (semente `TRACK/401`); `list:` continua `list:`/`TRACK`.
- `page_play_names_the_album_context` — página real: duplo clique na linha
  1 começa nela e o Play do álbum nomeia `tidal:album:1`/título.
- `restore_fetch_applies_the_content_filter` — explícita salva não volta.
- `limiter_stays_while_the_outgoing_mixes_at_volume_one` (engine).
- `late_pages_join_the_context` (engine) — página antes e depois do
  `Place`, sem duplicar.
- `signout_clears_queue_session` reescrito (I1).

## Verificação

- `nix develop -c cargo test -p tidalgpui -p tidalgpui-engine` → **159 app
  + 119 engine + 4 decode, 0 falhas**.
- `nix develop -c cargo fmt --all --check` → ok.
- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt + clippy
  `-D warnings` + workspace inteiro: 11+8 audio/platform, 159 app, 119
  engine, 4 decode, 16 model, 193 tidal, 0 falhas).
- `nix develop -c cargo test -p tidalgpui queue_session` **20×** → 20/20
  verdes (a espera em tempo real do restore).
- `nix build .#default -L` → **0** (release + checkPhase com 159 app).
  Numa das tentativas o checkPhase pegou um flake **pré-existente** de
  `session::tests::restore_with_valid_grant_signs_in` (o estado
  `SignedIn` chega antes de a gravação do grant no cofre ser observável);
  o rerun passou. Não é do F4/fila e o teste não foi tocado.
- Smoke `timeout 8 ./result/bin/tidalgpui` → **124** (app abre e fica
  vivo; só o aviso de `.SystemUIFont` do gpui no ambiente headless).

## Preocupações / notas

- **M4/M7/M8** fora do escopo, como pedido: M4 (resolve síncrono na thread
  do motor) segue carry-forward; M7 (playback_info duplicado) continua — a
  pré-resolução agora corre fora do caminho do som, mas ainda existe para a
  pill; M8 registrado no mapa (r.12 sem pino).
- O nome humano do contexto não é persistido no `queue.json`: depois de um
  restart o painel volta ao rótulo genérico ("Album"/"Playlist") até uma
  página nova carregar um nome. O URI real é persistido e o restore o
  refaz.
- `ExtendContext` é um comando aditivo novo no motor (o `Queue::extend_context`
  do T3 não tinha `Command`; o `Place` é one-shot). Antes do `Place` as
  páginas ficam na `LoadingWindow`; depois, juntam direto. Sem duplicatas
  porque o app só envia o sufixo novo do prefixo carregado.
- A primeira faixa de uma página ainda espera UMA resposta de catálogo
  (`api.track` da clicada) antes do `Load`; o resto da lista não bloqueia o
  som. Foi o necessário para montar o `EngineTrack` com título/artista e
  aplicar o filtro antes de tocar.
- I3: o relógio falso do teste avança o agendador de fundo no caso normal;
  o 30 s é a blindagem para a carga paralela do `nix build`, não uma
  mudança de comportamento de produção.
