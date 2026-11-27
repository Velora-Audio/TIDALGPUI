> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 6 — `tidal`: coleção e listas do usuário (F3 Navegação)

**Status:** IMPLEMENTADO — commit `ff97963` em `main` (`feat(tidal): favoritos, playlists do usuário e recentes`, 13 arquivos, +1519).

## Implementado

### `crates/model/src/collection.rs` (novo, exportado em `lib.rs`)
- `FavoriteKind { Tracks, Albums, Artists }` — **decisão documentada:** fica no `model` (não local no `tidal`) porque é parte da assinatura pública de `favorite_ids` e a coleção do app também o nomeia.
- `FavoriteIds { ids: Vec<u64> }` — uma lista plana por tipo (ids não numéricos, ex. uuid de playlist, são pulados na conversão).
- `PlaylistFolder { id: String, name: String, parent: Option<String> }` — `parent` é a pasta em que está; `None` no nível raiz.
- `RecentItem { Track(Track, String), Album(Album, String), Artist(Artist, String), Playlist(Playlist, String) }` — o segundo campo é o `playedAt` como texto cru (sem parse), como manda o brief.

### `crates/tidal/src/collection.rs` + `crates/tidal/src/dto/collection.rs` (novos)
`impl TidalApi`, com o user id de `self.tokens().user_id()` (padrão de `account.rs::me`):

| Método | Endpoint | Notas |
|---|---|---|
| `favorite_tracks(offset, limit)` | `v1 users/{id}/favorites/tracks?order=DATE&orderDirection=DESC&offset&limit` | itens embrulhados `{created, item}`; envelope `PageDto` → `Page<Track>` (janela = `limit` da resposta). Faixa indisponível continua na lista com `streamable: false` |
| `favorite_albums` / `favorite_artists` | idem `albums` / `artists` | mesma conversão via `AlbumDto`/`ArtistDto` |
| `favorite_ids(kind)` | `v1 users/{id}/favorites/ids?limit=9999` | busca o objeto inteiro uma vez e devolve a lista do tipo pedido (`TRACK`/`ALBUM`/`ARTIST`) como `FavoriteIds` |
| `user_playlists(offset, limit)` | `v1 users/{id}/playlists?offset&limit` | teto de 50 por página (como o TidalFast) |
| `playlist_folders()` | `v2 my-collection/playlists/folders?folderId=&limit=50&order=DATE&orderDirection=DESC[&cursor=]` via `Base::V2` | árvore andada da raiz (`folderId=root`), seguindo `cursor`, até 200 leituras (ciclo não trava); id da pasta sai de `data.id`/`item.id`/último trecho do `trn`; resultado achatado com `parent` |
| `recently_played(limit)` | `v1 me/player/recently-played?before=&limit=` | primeira página (`before` vazio — a lista pagina para trás); mapeamento documentado abaixo |
| `user_top_tracks()` | `v1 me/toptracks?limit=50` | `Page<Track>` → `Vec<Track>` |

**Mapeamento do `recently-played` (documentado no código):** o TidalFast não chama esse endpoint de verdade (stub vazio em `backend.rs:3554-3564`) e o recon só traz o cursor `before`; a forma seguida é a do `my-collection/playlists/folders` (verificada ao vivo no TidalFast): `{items: [{itemType, data, playedAt}], cursor}`. A leitura é tolerante — `type`/`item` e `played_at`/`created` entram como sinônimos (o endpoint já apareceu das duas formas em clientes de terceiros); tipos que este cliente não mostra (mix, vídeo, upload) e payloads que não decodificam **somem**, nunca são erro da lista inteira; `playedAt` ausente vira texto vazio.

## Fixtures
- Copiadas de `labs/TidalFast/.../fixtures/` (dados): `favorites_tracks.json`, `favorites_albums.json`, `favorites_ids.json`.
- Sintéticas (notadas nos comentários dos testes): `user_playlists.json`, `folders.json`, `recently_played.json`, `top_tracks_user.json`. `favorite_artists` testa com JSON inline sintético (o TidalFast não tem fixture desse).

## Evidência TDD / testes
`nix develop -c cargo test -p tidalgpui-tidal -p tidalgpui-model` → **154 + 14 testes, 0 falhas**. Testes novos com valores concretos:
- `collection::tests::favorite_tracks_page` (fixture real: total 5, janela 2, `Get Lucky` completo, `Contact` com `streamReady` vencendo `allowStreaming=false`; query `order=DATE&orderDirection=DESC&offset&limit` conferida)
- `favorite_albums_page`, `favorite_artists_page`
- `favorite_ids_flat_list` (fixture real nos 3 tipos + id não numérico pulado + lista nula = vazia; `limit=9999` conferido)
- `user_playlists_page` (2 playlists concretas, criador com/sem nome) + `user_playlists_cap_limit_at_50`
- `playlist_folders_map` (raiz com 2 pastas + playlist solta; desce em `f-1` e acha `f-3` com `parent=Some("f-1")`; 4 Leituras conferidas com `folderId`/`limit=50`/`order` no path)
- `recently_played_maps_kinds` (4 tipos mapeados com `playedAt`; MIX pulado; `before=` vazio e `limit=50` no path)
- `user_top_tracks` (2 faixas concretas, `limit=50`)
- DTO unitários em `dto::collection::tests`: dupla grafia dos campos do recently-played, pulos, `favorite_ids` por tipo, página de pastas (id pelo `trn`, pasta sem id some).

## Verificação
- `nix develop -c cargo clippy -p tidalgpui-tidal -p tidalgpui-model --all-targets -- -D warnings` → limpo.
- `nix develop -c cargo fmt -p tidalgpui-tidal -p tidalgpui-model -- --check` → limpo (só meus crates foram formatados).
- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt --all, clippy --workspace -D warnings, test --workspace; 14Suítes `ok`).
- Commit único atômico em `main`: `ff97963`. WIP alheio em `crates/app` não foi tocado nem commitado (`git add` só de `crates/tidal` + `crates/model`).

## Arquivos
- `crates/model/src/collection.rs` (novo), `crates/model/src/lib.rs` (mod/export)
- `crates/tidal/src/collection.rs` (novo, endpoints + 8 testes), `crates/tidal/src/dto/collection.rs` (novo, DTOs + 3 testes), `crates/tidal/src/dto/mod.rs`, `crates/tidal/src/lib.rs` (registros)
- `crates/tidal/tests/fixtures/`: `favorites_tracks.json`, `favorites_albums.json`, `favorites_ids.json` (copiadas), `user_playlists.json`, `folders.json`, `recently_played.json`, `top_tracks_user.json` (sintéticas)

## Self-review
- Paginação segue a semântica de janela do F1 (`Page.limit` = janela da resposta, `total` = envelope) — conferido nos testes (`user_playlists_page`).
- Nada de URL de stream em Debug/log (não há stream aqui); DTOs privados, conversão só em `dto/`.
- Concorrência: outro agente com WIP em `crates/app` — `check.sh` passou de primeira; não precisei retentar; `crates/app` intocado.
- Limite de 50 em `user_playlists` segue o TidalFast (`own_playlists`); favoritos não têm teto no TidalFast e aqui também não (pass-through).

## Preocupações / pendências
- **Forma real do `me/player/recently-played` não é verificável no repo** (TidalFast faz stub; docs só citam o cursor `before`). O mapeamento é tolerante às duas grafias conhecidas e está documentado; se ao vivo vier outra forma, o ajuste é só no `RecentEntryDto`. O TidalFast nota que só contêineres (ALBUM/PLAYLIST/MIX/ARTIST) aparecem de verdade — o tipo TRACK é suportado mesmo assim, como manda o brief.
- `favorites/ids` devolve também `PLAYLIST` (uuids) e `VIDEO`, que não cabem no `FavoriteIds { Vec<u64> }` do brief — são lidos e descartados; favoritos de playlist/mix ficam para o endpoint v2 de pastas (já coberto por `playlist_folders`) e Fases seguintes.
- `playlist_folders` não manda `includeOnly=FOLDER` (o TidalFast verificado não manda; filtramos por `itemType` do mesmo jeito).
