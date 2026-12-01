# R7 — Talune: banco local e cache (recon)

## 1. O que o Talune armazena em disco

SQLite único `library-{uid}.sqlite` em `data_dir()/Talune`
(`talune-library/src/lib.rs:435-441`), `SCHEMA_VERSION = 8`
(`lib.rs:125`), `WAL` + `FOREIGN KEYS ON` (`lib.rs:21-22`).

| Tabela (`lib.rs:25-110`) | Conteúdo | Teto/invalidação |
|---|---|---|
| `favorites` (`:25-44`) | tracks/albums/artists/playlists, `PK(entity, id)`, `created_ms`, `synced_at`, `cover_path`, `image_id` | sync incremental: `synced_at <> started` apaga o que sumiu (`:506-523`) |
| `downloads` (`:48-54`) | `track_id → path, quality, size, downloaded_at` | reconcilia no boot: arquivo sumiu ⇒ deleta linha (`:872-885`) |
| `play_history` (`:56-71`) | track + `seconds`, título/artista/álbum/`image_id`, origem | `HISTORY_LIMIT = 5000` (`:123`, delete `:945-951`); só conta `completed` ou `seconds >= 30.0` (`PLAY_SECONDS_THRESHOLD :129`, filtro `history.rs:50-75`) |
| `recent_origins` (`:101-110`) | origem tocada + `play_count`, `last_played_at` | `RECENT_ORIGINS_LIMIT = 100` (`:124`, delete `:1011-1012`) |
| `queue_state` (`:73-77`) | 1 linha, JSON versionado (`QUEUE_STATE_VERSION = 1`, `:126`) | versão futura ⇒ `clear_queue` (`:1175-1188`); `normalize` clamp (`:394-423`) |
| `sync_meta` (`:79-82`) | `last_sync_ms` (`:1117-1127`) | sobrescrito a cada sync (`:523`) |
| `settings` (`:84-86`) | quality, `cover_cache_budget_mb`, `animated`, scrobble (`:1250-1284`) | `get/set_setting` direto |
| `scrobbles` (`:89-99`) | fila `sent/attempts/next_attempt_ms` | backoff 60 s→3 600 s (`:127-128`, `:1335-1353`) |

Capas (só arquivos, SEM índice SQLite): `ImageCache` com chave
`sha256` (`images.rs:302-345`), teto 256 MiB (`images.rs:16`),
LRU por mtime com `touch` no `read` (`:302-322`), `evict(keep)`
poupa o recém-gravado (`:399-422`), escrita `.part`+rename
(`:324-345`). `get()` lê disco antes da rede (`:462-492`).
Vídeos mp4 usam a mesma classe em `video/` (`videos.rs:13,88-100`),
teto 50 GiB (`videos.rs:12`), cache-first (`:118-145`).
Orçamento dividido 1/3 imgs + 2/3 vídeos (`cover_cache.rs:14-18`),
`stats/prune/clear` (`:21-45`) expostos no protocolo
(`dispatch/cache.rs:24-48`); budget vem de settings e aplica sem
recriar (`dispatch/settings.rs:19-30`, `dispatch/lib.rs:108-121`).

Áudio: `cache_dir()/Talune` (`playback/cache.rs:21-25`), teto 8 GiB
(`:11`, env `TALUNE_AUDIO_CACHE_BYTES`), chave
`{track}-{quality}.{flac,m4a}` (`:51-69`), `find` com touch
(`:56-74`), `store` .part+rename+prune (`:76-110`), `PartWriter`
grava enquanto toca (`:114-190`), LRU por mtime, `cleanup_parts`
de órfãos (`:204-239`).

Sessão: tokens no keychain (macOS) ou arquivo
(`secret.rs`, `store.rs:34-37` = `config_dir/Talune/tokens.json`);
Last.fm no mesmo cofre (`lastfm.rs:767-790`); import de JWT do
IndexedDB do TIDAL desktop (`desktop_session.rs:14-50,88-130).

Busca: remota via `search_all` (`dispatch/search.rs:46-60`); local
só no escopo `library`, sobre `favorites`
(`talune-library/src/search.rs:48-120`, `dispatch/search.rs:40-45`).
Sem cache de queries. Letras = passthrough `client.lyrics(id)`
(`dispatch/lib.rs:698-699`), sem cache. Manifestos, páginas,
catálogo, feeds: sem cache — sempre rede.

Boot instantâneo: `Library::open` síncrono + `saved_state`
carimbado nas páginas (`dispatch/library.rs:191-210`), fila
restaurada em `with_library` (`dispatch/lib.rs:143-160`),
quality aplicada. Recentes/histórico são SELECTs imediatos.
Prefetch: próxima faixa a 30 s do fim (`player.rs:32,1184-1230`,
`NextSlot`); sem prefetch de capas/páginas.

## 2. Equivalente no TidalGPUI

SQLite por conta `<hex>.sqlite`, `WAL`+`NORMAL`+FK, gate de
`user_version` (`crates/library/src/db.rs:150-200`), 10 migrações
(`db.rs:14-148`): `meta`, `listens`, `favorites(kind,id)`,
`recent_searches` (cap 12: `recent_searches.rs:11,77-80`),
`downloads`+`download_contexts`, `download_jobs`
(waiting/active/paused/failed + `attempts/next_attempt_ms`),
`kept_collections`, `upload_jobs`.
`listens`: stream vale após 30 s (`listens.rs:17`), sem teto
aparente (só `LIMIT` na leitura `:411`).

Snapshots JSON por conta (`account_cache.rs:27`, envelope
`{version, account_id}`): home (`:114-128`), library (`:130-143`),
feed + `loaded/owes_seen` (`:145-166`), `purge` no logout
(`:168-186`). Home offline-first pinta na hora
(`pages/store.rs:18-21,358-365`). Fila em
`state/queue/<hex>.json`, volta pausada (`queue_session.rs:44-70`),
`QUEUE_VIEW_LIMIT = 100` (`engine/player.rs:~70`).
Áudio 2 GiB LRU + `find_best` + lado `{id}.json` com gate
explícito/IA (`engine/cache.rs:30,148-260`). Letras TTL 30 d
(`lyrics.rs:30,941-981`). Tokens no cofre com persist a cada
refresh (`tokens.rs:21`, `session.rs:1082-1120`). Próxima faixa
pré-carrega a 15 s (`engine/player.rs:58,2202`, `NextSlot:664`).

### R7-1 — Favoritos locais + sync incremental
- Pedido do autor: "O que o Talune armazena em banco local hoje?"
- Estado atual: TidalGPUI guarda `favorites(kind,id,title,subtitle,cover,added_ms)` (`db.rs:36-47`) lido via `FavoritesState` (`favorites.rs:121`); sync apaga o que o sync parcial não viu (`favorites.rs:251-289`).
- Causa raiz / lacuna: sem `synced_at` por linha nem `last_sync_ms`; falha no meio x sucesso são indistinguíveis fora do `FavoritesSync`.
- Referência: Talune `favorites` com `created_ms/synced_at` (`lib.rs:25-44`), `sync_favorites` com `started` e `DELETE ... synced_at <> ?` (`:506-523`) + `sync_meta.last_sync_ms` (`:523`).
- Mudança proposta: `ALTER TABLE favorites ADD COLUMN synced_at INTEGER NOT NULL DEFAULT 0` (nova `M::up` em `db.rs:14-148`); `favorites.rs`: `upsert` carimba `started_ms`, `commit` deleta `synced_at <> started`; `meta last_sync_ms`.
- Teste que prova: `partial_sync_deletes_nothing_new` em `crates/library/src/favorites.rs` (ao lado de `a_partial_or_failed_sync_deletes_nothing`): sync abortado não apaga linha antiga.
- Tamanho: P   ·  Arquivos tocados: `crates/library/src/db.rs`, `crates/library/src/favorites.rs`
- Dúvida para o autor: vale `cover_path` local (capa já baixada) na linha, como Talune `:35`? Recomendo sim — alimenta a Task 36 sem rede.

### R7-2 — Teto e poda do histórico local
- Pedido do autor: "O que o Talune armazena em banco local hoje?"
- Estado atual: `listens` cresce sem `DELETE`/teto (`listens.rs:411` só limita leitura); `recent_searches` tem cap 12 (`recent_searches.rs:77-80`).
- Causa raiz / lacuna: sem poda, o sqlite da conta cresce para sempre; boot/listas pagam o preço.
- Referência: Talune `HISTORY_LIMIT = 5000` com `DELETE ... NOT IN (SELECT ... LIMIT)` a cada insert (`lib.rs:123,945-951`); `recent_origins` cap 100 (`:124,1011-1012`).
- Mudança proposta: `crates/library/src/listens.rs`: após `insert`, `DELETE FROM listens WHERE id NOT IN (SELECT id FROM listens ORDER BY started_ms DESC LIMIT 5000)`; mesmo para buscas se subir o cap.
- Teste que prova: `listens_pruned_to_limit` em `crates/library/src/listens.rs`: insere 5002, afirma 5000 e que os mais novos ficaram.
- Tamanho: P   ·  Arquivos tocados: `crates/library/src/listens.rs`
- Dúvida para o autor: 5000 como o Talune, ou menos (ex. 2000)? Recomendo 5000 — iguala e evita divergir.

### R7-3 — Fila versionada com descarte seguro
- Pedido do autor: "ver o que podemos pegar também, pois banco local e cache é útil pro app ficar mais veloz."
- Estado atual: `queue_session.rs:44-70` lê/escreve `Saved` com `VERSION = 1` (`:23`); ilegível/ausente vira `None`.
- Causa raiz / lacuna: sem `normalize`/clamp (índice fora, repeat inválido) nem regra para versão futura — banco mais novo abre em silêncio ou quebra.
- Referência: Talune `QueueState::normalize` (`lib.rs:394-423`), `load_queue` descarta versão `> QUEUE_STATE_VERSION` (`:1162-1188`); TidalGPUI já tem o gate de schema no `db.rs` (`NewerSchema`).
- Mudança proposta: `queue_session.rs`: `Saved::normalize()` (clampa índice/volume/repeat, como Talune); `read()` descarta `version > VERSION` em vez de tentar desserializar.
- Teste que prova: `queue_load_clamps_and_drops_future_version` em `crates/app/src/queue_session/tests.rs`: índice além do fim volta ao último; `version: 99` dá `None`.
- Tamanho: P   ·  Arquivos tocados: `crates/app/src/queue_session.rs`, `crates/app/src/queue_session/tests.rs`

### R7-4 — Downloads: reconciliar órfãos no boot
- Pedido do autor: "O que o Talune armazena em banco local hoje?"
- Estado atual: `downloads` + `download_contexts` + `download_jobs` (`db.rs:58-108`); jobs têm `attempts/next_attempt_ms`, mas não achei varredura que apague linha cujo arquivo sumiu.
- Causa raiz / lacuna: arquivo deletado fora do app vira linha fantasma (capa/botão offline mentem).
- Referência: Talune reconcilia após cada scan: lista `track_id,path`, deleta o que não existe (`lib.rs:872-885`).
- Mudança proposta: `crates/library/src/downloads.rs`: `pub async fn reconcile_files(&self)` — SELECT paths, `DELETE` dos ausentes; chamar no `open`/`establish` uma vez por sessão.
- Teste que prova: `reconcile_drops_missing_files` em `crates/library/src/downloads.rs`: semente com path inexistente some após reconcile; existente fica.
- Tamanho: P   ·  Arquivos tocados: `crates/library/src/downloads.rs`, chamador do `open` (`crates/app/src/listen_library.rs:25-29` ou `shared_library.rs:99`)
- Dúvida para o autor: reconcile também para `kept_collections`? Recomendo só downloads agora.

### R7-5 — Scrobble/outbox com backoff (não copiar ainda)
- Pedido do autor: "O que o Talune armazena em banco local hoje?"
- Estado atual: `play_report.rs` existe (relato de reprodução); não levantei fila pendente com retry — fora do escopo lido.
- Causa raiz / lacuna: a confirmar: se o app só relata online, play offline se perde.
- Referência: Talune `scrobbles` + `attempts/sent/next_attempt_ms` (`lib.rs:89-99,1301-1360`), backoff 60 s→1 h (`:127-128`).
- Mudança proposta: nenhuma agora — primeiro ler `crates/app/src/play_report.rs` e decidir se vira outbox.
- Teste que prova: (a definir após leitura) `failed_report_retries_with_backoff`.
- Tamanho: M   ·  Arquivos tocados: `crates/app/src/play_report.rs`, `crates/library/src/db.rs` (nova tabela)
- Dúvida para o autor: play_report já enfileira offline? Se sim, este item vira "já temos".

### R7-6 — Busca local offline sobre favoritos
- Pedido do autor: "ver o que podemos pegar também, pois banco local e cache é útil pro app ficar mais veloz."
- Estado atual: `recent_searches` guarda últimos toques (`recent_searches.rs:58-90`); busca viva é rede; sem busca no sqlite.
- Causa raiz / lacuna: offline ou com rede lenta, buscar item favoritado não retorna nada local.
- Referência: Talune `Library::search` com `SearchRequest{query,types,sort,filter}` só sobre `favorites` (`search.rs:48-120`, `search_section :69-120`), escopo `library` sem rede (`dispatch/search.rs:40-45`).
- Mudança proposta: `crates/library/src/favorites.rs` (ou novo `search_local.rs`): `search_local(query, kinds, limit)` com `LIKE %q%` sobre `favorites.title/subtitle`; app usa como seção "Na sua coleção" quando offline.
- Teste que prova: `local_search_finds_favorite_offline` em `crates/library/src/favorites.rs`: sem rede, query parcial acha o favoritado e ignora o resto.
- Tamanho: M   ·  Arquivos tocados: `crates/library/src/favorites.rs` (ou `search_local.rs` novo + `lib.rs`), chamador na UI de busca
- Dúvida para o autor: seção separada "coleção" ou mesclada na lista? Recomendo separada — não finge ranking do servidor.

### R7-7 — Prefetch: 15 s → 30 s e capa da próxima
- Pedido do autor: "ver o que podemos pegar também, pois banco local e cache é útil pro app ficar mais veloz."
- Estado atual: próxima faixa pré-carrega a 15 s do fim (`engine/player.rs:58,2202`, `NextSlot :664-720`).
- Causa raiz / lacuna: 15 s pode não cobrir manifest + init em rede lenta; capa da próxima só baixa quando a faixa vira atual (flash).
- Referência: Talune pré-carrega a 30 s (`player.rs:32,1184-1230`); capa vem do cache de disco antes da rede (`images.rs:462-492`).
- Mudança proposta: `engine/player.rs:58` `15.0 → 30.0`; com a Task 36 pronta, o gatilho do prefetch também aquece a capa da próxima (`image_cache.get(url)` sem pintar).
- Teste que prova: `preload_starts_thirty_seconds_before_end` em `crates/engine/src/player_tests.rs`: posição a 29 s do fim dispara `pending_preload`; a 31 s não.
- Tamanho: P   ·  Arquivos tocados: `crates/engine/src/player.rs`, `crates/engine/src/player_tests.rs`
- Dúvida para o autor: 30 s dobra gasto de rede em skips? Recomendo sim mesmo assim — o Talune opera assim e o descarte é barato.

### R7-8 — O que NÃO pegar (já temos ou não se aplica)
- Pedido do autor: "O que o Talune armazena em banco local hoje?"
- Estado atual: letras com TTL 30 d (`lyrics.rs:30,941-981`); tokens no cofre com persist por refresh (`tokens.rs:21`); áudio LRU 2 GiB + `find_best` (`cache.rs:30,172`).
- Causa raiz / lacuna: nenhuma — aqui o TidalGPUI está à frente: Talune não tem cache de letras (`dispatch/lib.rs:698-699` é passthrough), nem `find_best` por qualidade (`playback/cache.rs:56-74` é exato), nem gate explícito/IA no cache (`cache.rs:220-244`).
- Referência: Talune `store.rs:34-37`, `playback/cache.rs:11-25`.
- Mudança proposta: nenhuma.
- Teste que prova: existente (`lyrics` expira em 31 d: `lyrics.rs:1125`).
- Tamanho: P   ·  Arquivos tocados: nenhum

## 3. Comparativa ordenada por ganho

| # | Talune | TidalGPUI | Proposta | Ganho | Esf. |
|---|---|---|---|---|---|
| 1 | capas+mp4 em disco, LRU, cache-first | `img` remoto direto (`cards.rs:876-900`) | Task 36 (ver §4) | elimina re-download toda sessão | G |
| 2 | `listens` sem teto aqui | poda 5000 (R7-2) | boot/listas estáveis | P |
| 3 | fila restaurada+`normalize` | `queue_session` sem clamp | R7-3 | abre sem estado inválido | P |
| 4 | reconcile downloads | sem varredura | R7-4 | sem botão offline fantasma | P |
| 5 | busca local favoritos | só `recent_searches` | R7-6 | busca funciona offline | M |
| 6 | prefetch 30 s | prefetch 15 s | R7-7 (30 s + capa) | gapless + sem flash | P |
| 7 | `synced_at`+`last_sync_ms` | sync sem carimbo | R7-1 | sync parcial não apaga | P |
| 8 | outbox scrobble backoff | `play_report` a confirmar | R7-5 (ler antes) | plays offline não se perdem | M |
| 9 | letras sem cache | letras TTL 30 d | nada — já temos | — | — |
| 10 | áudio exato 8 GiB | áudio `find_best` 2 GiB | nada — já temos | — | — |

## 4. Nota Task 36 — o que o Talune tem que melhora o desenho

O Talune prova que índice SQLite é desnecessário para capas: só
arquivos com chave `sha256` (`images.rs:digest_hex`) já resolve
lookup O(1). Copiar: (a) orçamento dividido — 1/3 fixas + 2/3 mp4
(`cover_cache.rs:14-18`) para o vídeo nunca expulsar a fixa;
(b) `evict(keep)` que poupa o recém-gravado (`images.rs:399-422`);
(c) `touch` no `read` — sem isso o "LRU" vira FIFO
(`images.rs:302-322`, áudio `cache.rs:touch`); (d) teto por entrada
+ allowlist de content-type (`IMAGE_POLICY`, `videos.rs:VIDEO_POLICY`)
para nunca guardar lixo; (e) budget em settings aplicado sem recriar
(`dispatch/settings.rs:19-30`); (f) `stats/prune/clear` observáveis
(`dispatch/cache.rs:24-48`) — os Ajustes precisam mostrar uso.
Sem flash: `get()` é cache-first síncrono (`images.rs:462-492`) —
a UI pinta o caminho local no 1.º frame e só troca quando a rede
chegar; com prefetch da próxima (R7-7) a troca some.

## Mapa de arquivos

| Arquivo | IDs |
|---|---|
| `crates/library/src/db.rs` | R7-1, R7-5 |
| `crates/library/src/favorites.rs` | R7-1, R7-6 |
| `crates/library/src/listens.rs` | R7-2 |
| `crates/library/src/downloads.rs` | R7-4 |
| `crates/app/src/queue_session.rs` (+tests) | R7-3 |
| `crates/app/src/play_report.rs` | R7-5 (leitura) |
| `crates/engine/src/player.rs`, `player_tests.rs` | R7-7 |
| `crates/engine/src/cache.rs`, `crates/app/src/pages/cards.rs` | Task 36 (R7-7 aquece) |
