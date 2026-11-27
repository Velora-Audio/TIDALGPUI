> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 9: Busca — relatório

**Status:** DONE
**Commit:** `e47635e` `feat(tidal): busca`
**Origem:** novo (fixture `search.json` copiada de `labs/TidalFast/src/api/tidal/fixtures/`; conversões reusadas de T8; pipeline de T6)

## Implementado

- `crates/tidal/src/search.rs`: `pub async fn search(&self, query: &str, limit: u32) -> Result<model::SearchResults, ApiError>` em `impl TidalApi`.
  - `GET v1/search?query=…&types=ARTISTS,ALBUMS,TRACKS,PLAYLISTS&limit=…` via `get_json(Base::V1, …)` (o `countryCode` e o Bearer vêm do pipeline de T6).
  - Consulta vazia ou só espaços → `SearchResults` com as quatro `Page::empty()`, sem requisição.
  - `limit` com teto 100 (`limit.min(100)`, igual ao cap de `playlist_items`).
  - Módulo registrado em `lib.rs` (`pub mod search;`).
- `crates/tidal/src/dto/catalog.rs`: `SearchDto { artists, albums, tracks, playlists: PageDto<…> }` com `#[serde(default, rename_all = "camelCase")]` e `null_default` nos campos (o TIDAL manda `null`); `topHit` e `videos` são ignorados por serde. Conversão `into_search_results(asked_limit)` reusa `PageDto::into_page` e os `into_artist`/`into_album`/`into_track`/`into_playlist` de T8 — nenhuma conversão nova fora de `dto/catalog.rs`. Cada `Page` preenche `limit`/`offset`/`total` pelo envelope (`totalNumberOfItems`), como o resto do catálogo.
- Fixture `crates/tidal/tests/fixtures/search.json` (dados de TidalFast, sem código).

## Evidência TDD (FAIL → PASS)

- **Step 2 (FAIL):** `search.rs` criado só com testes + corpo `todo!()`; `nix develop -c cargo test -p tidalgpui-tidal search` → **FAILED. 0 passed; 3 failed** (`search_fixture_maps_four_kinds`, `blank_query_makes_no_request`, `search_caps_limit_at_100`).
- **Step 4 (PASS):** após implementar, `nix develop -c cargo test -p tidalgpui-tidal` → **ok. 91 passed; 0 failed** (88 anteriores + 3 novas).

## Testes (contra servidor local, nunca o TIDAL)

1. `search_fixture_maps_four_kinds` — fixture servida em `/v1/search`; confere os quatro tipos com valores concretos dela: artista (id 8847, "Daft Punk", `picture: None` porque a fixture manda `null`), álbum (77646164, capa, qualidade Lossless), faixa (77646168 "Get Lucky", 2 artistas, álbum embutido, streamable) e playlist (uuid `0e8f0d0f…`, "Pop Life", sem nome de criador, `squareImage: null`); envelopes (`total` 40/1/300/1, `limit` 10, `offset` 0); e a query: 1 GET, caminho com `query=daft…punk`, `types=ARTISTS…` e `limit=10`.
2. `blank_query_makes_no_request` — `""`, `"   "` e `"\t\n"` devolvem `SearchResults` vazio e `server.requests()` fica vazio.
3. `search_caps_limit_at_100` — `search(…, 500)` manda `limit=100` (e nunca `limit=500`) no caminho.

## Verificação

- `nix develop -c cargo clippy -p tidalgpui-tidal --all-targets -- -D warnings` → 0.
- `nix develop -c scripts/check.sh` → 0 (fmt, clippy workspace, testes do workspace; `desktop-platform` 8+1 ignored, `app` 14, `model` 5, `tidal` 91).
- Obs.: a primeira execução do `check.sh` marcou um diff de rustfmt no meu código (linha de `playlists:` longa); corrigido e re-executado → 0. O servidor reiniciou durante essa segunda execução; re-executada do zero até o fim → 0.

## Notas de sessão

- Outro agente (T10) estava com `crates/app/*` e `Cargo.lock` modificados no início da tarefa; ao final do servidor reiniciado eles já estavam commitados por ele (`e7a1d18`). Meu commit toca só `crates/tidal` (4 arquivos).
- Um teste extra além dos dois do brief (`search_caps_limit_at_100`) cobre o requisito "limit com teto 100", no padrão de `playlist_items_cap_limit_at_100` de T8.

## Self-review

- Assinatura exata do brief: `search(&self, query: &str, limit: u32) -> Result<model::SearchResults, ApiError>` ✔
- Sem segredos em log/Debug: o pipeline de T6 não loga query nem cabeçalhos; nada novo loga nada ✔
- Nenhuma conversão DTO→model fora de `dto/catalog.rs`; `search.rs` só orquestra ✔
- Página vazia da consulta em branco usa `model::Page::empty()` (helper de T3) ✔
- Nada fora de `crates/tidal` foi tocado; workspace compila e passa inteiro ✔
