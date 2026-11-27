# Task 7 report — bloqueios (regra 13) e filtro de conteúdo (regra 14)

**Status:** DONE
**Commits (main, sobre 389e536):**
- `b6e45b5` `feat(tidal): bloqueios de artista e faixa`
- `9f2f239` `feat(app): bloqueios otimistas e filtro de conteúdo`

## Implementado

### `tidal` + `model` (commit 1)
- `model::BlockLists { artists: Vec<ArtistId>, tracks: Vec<TrackId> }`
  (`crates/model/src/collection.rs`).
- `TidalApi::{block_track, unblock_track, block_artist, unblock_artist, blocked_lists}`
  (`crates/tidal/src/collection.rs`):
  - leitura de `users/{id}/blocks/{artists,tracks}` em TODAS as páginas
    (`limit=100`, `offset` acumulado, teto de 5000 ids);
  - `POST users/{id}/blocks/tracks` form **`trackId` singular** e
    `POST .../artists` form `artistId` (o `trackIds` plura 404, como o
    TidalFast viu ao vivo);
  - `DELETE .../{id}`; 404 vale como "já não estava bloqueado";
  - `item.id` das entradas embrulhadas (`{item:{id,…}}`) vira o id do modelo;
    ids em texto ou número.
- `model::Track.ai` (`#[serde(default)]`, ausente = false) e
  `TrackDto.ai: Option<bool>` → `into_track`.
  - **Campo de IA encontrado na referência:** `ai` (camelCase), em
    `labs/TidalFast/src/api/tidal/convert.rs:183` (`RawTrack.ai: Option<bool>`)
    e `convert.rs:688` (`ai: raw.ai.unwrap_or(false)`);
    `src/content_filter.rs` lê `track.ai`. É esse o campo que o
    `TrackDto`/`model::Track` agora carrega.
- Vídeos: fora do `BlockLists`/filtro por definição — nenhum DTO de vídeo
  ganhou flag e nenhum caminho de bloqueio toca vídeo (regra: vídeos nunca
  são bloqueados); documentado também no módulo `blocks`.

### `app` (commit 2)
- `crates/app/src/blocks.rs` novo:
  - `Blocks`: máquina otimista `wanted` / `in_flight` / `confirmed`;
    listas lidas UMA vez por sessão (`start_loading`), retry de 30 s na
    falha; uma escrita por alvo em voo, desejo mais novo espera a resposta
    (`written` devolve o próximo); recusa remove o desejo e restaura o
    estado/rótulo; resposta de lista que pode anteceder escrita é
    descartada; `for_queue()` = listas + confirmações + desejos → `BlockedSet`.
  - `ContentFilter { explicit, ai }` (`allows`, `refusal`, `from_settings`),
    padrão tudo permitido.
  - testes unitários da máquina/filtro.
- `Player` (dono do estado — escolha documentada: `Blocks` é estado plano
  dentro da entidade, porque a escrita/leitura e o `Command::SetBlocked`
  são todos da thread da UI):
  - leitura das listas ao entrar em `SignedIn` e ao trocar de conta
    (limpa + relê; logout manda o conjunto vazio ao motor);
  - `sync_blocked()` manda `Command::SetBlocked` só quando o conjunto muda;
  - `block_track/unblock_track/block_artist/unblock_artist/
    dont_play_this`; bloqueio otimista local + escrita em runtime + restore
    na recusa; bloquear a faixa que toca manda `Next` na hora;
  - `track_blocked`/`is_blocked` para o rótulo do menu/fila;
  - filtro aplicado no `resolve` (faixa E/IA recusada nem pede
    `playbackinfo`), no `play_ids` (contexto sem nome começa na primeira
    não bloqueada pelo motor) e em `queue_track` (Add to queue só com as
    permitidas); `row_greyed` para as listas;
  - `queue_track`, `snapshot` (seams da Task 9/10).
- `Settings` ganhou `allow_explicit`/`allow_ai`
  (`#[serde(default = "default_true")]`, padrão LIGADO, graváveis),
  tests de default/persistência.
- `TrackTable`: linha cinza (opacity 0.5) quando `row_greyed`; duplo clique
  e Play do menu não tocam a linha barrada.
- Player bar: menu `…` da faixa com **Don't play this** / **Allow this
  track** conforme o estado (chama `Player::dont_play_this` /
  `unblock_track`). O diálogo Settings > Blocked completo **não** foi
  feito: é da F7, como o brief manda; o menu é o atalho de F4.
- Shuffle: não há fluxo de "shuffle start" no app nesta fase; como o
  `resolve` filtra E/IA ANTES do `Load`, o contexto entregue ao motor nunca
  contém uma faixa barrada — qualquer shuffle futuro não começa numa.

## TDD / evidência

- Testes escritos antes do fechamento da implementação; primeira execução
  completa ficou vermelha em 2 pontos e foi corrigida:
  - `blocks::tests::one_write_per_artist_and_a_newer_wish_queues_behind`
    (asserção do desejo otimista invertida no próprio teste);
  - `player::tests::block_lists_read_once_per_session` (faltava a rota
    `GET /v1/users/12345678` para a sessão assinar).
- **Mutation checks** (feature removida de propósito, teste fica vermelho,
  restaurada em seguida):
  - removido o `content.refusal(&track)` do `resolve` →
    `player::tests::explicit_filter_greys_and_skips` **FAILED**
    (0 passed, 1 failed);
  - removido o `sync_blocked()` de `set_blocked` →
    `player::tests::unnamed_start_skips_blocked` **FAILED**
    (0 passed, 1 failed).
- Testes binding verdes (todos):
  - `optimistic_block_skips_and_restore_on_refusal` — bloqueio vale antes
    da resposta, `Next` passa a faixa, recusa restaura e um contexto sem
    nome com ela toca de novo (prova o `SetBlocked` re-sincronizado);
  - `blocked_never_autoplays` — listas lidas na entrada alimentam o
    `SetBlocked`; contexto sem nome começa na permitida;
  - `unnamed_start_skips_blocked` — bloqueio otimista antes do load;
  - `explicit_filter_greys_and_skips` — linha cinza, fora do queue add e
    do play start (sem `playbackinfo` da barrada);
  - `block_lists_read_once_per_session` — 1 GET por lista mesmo após
    re-chamadas do seam e notify da mesma sessão;
  - `dont_play_this_skips_at_once` — bloqueia + `Next` imediato + 1 POST;
  - `one_write_per_artist_newer_wish_waits` (app) e o unitário equivalente.
- `nix develop -c cargo test -p tidalgpui-tidal -p tidalgpui-model -p tidalgpui`:
  - tidal 193 passed, model 16 passed, app 118 passed, 0 failed.

## Verificação final

- `nix develop -c scripts/check.sh` → **exit 0**
  (fmt check, clippy workspace `-D warnings`, testes do workspace:
  audio_out 11, desktop_platform 8, tidalgpui 118, engine 110 + 4,
  library 0, model 16, tidal 193; 0 failed).
- Smoke: `nix develop -c timeout 8 ./target/debug/tidalgpui` → **124**
  (o app abre a janela e roda; o log é de fontes/GPU/asset de rede do
  ambiente headless, sem panic do código novo). `cargo build -p tidalgpui`
  → 0 antes do smoke.

## Arquivos

- `crates/model/src/catalog.rs` — `Track.ai`.
- `crates/model/src/collection.rs` — `BlockLists`.
- `crates/tidal/src/collection.rs` — CRUD de bloqueios, listas paginadas, testes.
- `crates/tidal/src/dto/catalog.rs` — `ai` no `TrackDto`.
- `crates/tidal/src/dto/collection.rs` — `BlockEntryDto`/`BlockIdDto`.
- `crates/tidal/src/catalog.rs` — fixture do `Track` com `ai`.
- `crates/app/src/blocks.rs` (novo) — `Blocks` + `ContentFilter` + testes.
- `crates/app/src/player.rs` — estado, leitura/escrita, sync com o motor,
  filtro no resolve/queue, menu/`dont_play_this`, `snapshot`.
- `crates/app/src/player/tests.rs` — testes binding (TestServer + motor falso).
- `crates/app/src/settings.rs` — `allow_explicit`/`allow_ai` + teste.
- `crates/app/src/shell/pages/track_table.rs` — linha cinza/no-play.
- `crates/app/src/shell/player_bar.rs` — menu Don't play this/Allow.
- `crates/app/src/main.rs` — `mod blocks`.

## Self-review / concerns

- **Diálogo Settings > Blocked:** deliberadamente fora (F7). O menu da
  player bar cobre "Don't play this"/unblock desta fase; o relatório do
  brief já pedia essa documentação.
- **Settings → Player:** o filtro é lido no `Player::new` e há
  `set_content_filter`; a ligação viva com a entidade `Settings` (edição na
  hora) é da F7 (UI de settings). Até lá o filtro vale o que está no
  `settings.json` ao abrir.
- **`queue_track`:** usa a qualidade pedida como retrato inicial no
  `TrackMeta` (a REAL só chega com o `playbackinfo` da resolução); o
  Add-to-queue em si não pede manifesto (o motor resolve ao tocar). Sem UI
  de fila nesta fase (Task 10 chama).
- **Shuffle start:** não há API de shuffle-start no app ainda; o filtro no
  `resolve` garante que o contexto carregado não contém E/IA, então um
  shuffle futuro não começa nelas. Regra 14 coberta no play/queue/grey.
- **Bloqueio de artista:** o `BlockedSet` já existia e é reusado; não há UI
  de artista nesta fase (F7), mas `block_artist/unblock_artist` e a máquina
  de uma escrita por artista estão prontos e testados.
- **Vídeos:** nunca bloqueados/filtrados; o player desta fase só toca
  faixas, então não há caminho que os alcance.
- Nenhum segredo/URL em log ou Debug novo; `Blocks` não carrega token.
