> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 8 — Catálogo: faixa, álbum, artista, playlist e mix: relatório

**origem:** TidalFast (as 6 fixtures copiadas verbatim de `labs/TidalFast/src/api/tidal/fixtures/`; o formato dos DTOs e o pulo de vídeos seguem `src/api/tidal/convert.rs`/`mod.rs` como referência, reescritos no padrão do crate).

## Resumo

- **Status:** concluída. Dois commits atômicos em `main`: `fc608e8` `feat(tidal): faixa, álbum e artista` (8 arquivos, +795/−8) e `ca0d529` `feat(tidal): playlist e mix` (5 arquivos, +744). TDD: Step 1 escreveu os testes → FAIL (erros de compilação: 5 métodos ausentes no 1º ciclo, 3 no 2º) → implementação → PASS.
- Working tree limpa; `nix develop -c cargo test -p tidalgpui-tidal` → **88 passed** (73 antes, 15 novos); clippy `-p tidalgpui-tidal --all-targets -- -D warnings` limpo; `nix develop -c scripts/check.sh` (fmt + clippy workspace + testes workspace) → **exit 0** antes do último commit.

## Interfaces entregues

- `catalog.rs` (novo), oito métodos em `impl TidalApi`, todos via `get_json(Base::V1, …)`:
  - `track(TrackId) -> Track` — `v1/tracks/{id}`.
  - `album(AlbumId) -> Album` — `v1/albums/{id}`.
  - `album_tracks(AlbumId, offset, limit) -> Page<Track>` — `v1/albums/{id}/tracks?offset&limit`.
  - `artist(ArtistId) -> Artist` — `v1/artists/{id}`.
  - `artist_top_tracks(ArtistId, offset, limit) -> Page<Track>` — `v1/artists/{id}/toptracks?offset&limit`.
  - `playlist(&PlaylistId) -> Playlist` — `v1/playlists/{uuid}` (o uuid é o id).
  - `playlist_items(&PlaylistId, offset, limit) -> Page<Track>` — `v1/playlists/{uuid}/items?offset&limit&order=INDEX&orderDirection=ASC`, com `limit` grampeado a 100.
  - `mix_items(&MixId, offset, limit) -> Page<Track>` — `v1/mixes/{id}/items?offset&limit`.
- `dto/catalog.rs` (novo, `pub(crate)`): **toda** a conversão DTO → model do catálogo num só lugar, pronta para o T9 (busca) reutilizar: `TrackDto`/`AlbumDto`/`AlbumRefDto`/`ArtistDto` (`into_track`, `into_album`, `into_album_ref`, `into_artist`, `into_artist_ref`), `PlaylistDto`/`CreatorDto` (`into_playlist`), `PageDto<T>` (`into_page`, envelope `limit`/`offset`/`totalNumberOfItems`), `WrappedTrackDto` + `into_track_page` (listas `{item, type}`, que pulam o que não é faixa). Regras do brief: `audioQuality` via `AudioQuality::from_api` (desconhecida → `None`), `duration` em segundos, `streamable = streamReady || allowStreaming`, capas de playlist como `Image` (uuids).
- `dto/mod.rs`: `pub(crate) mod catalog;` e o auxiliar `text()` promovido a `pub(crate)` (era privado de `dto/account.rs`, que agora o importa) — nenhuma duplicação entre conta e catálogo.
- `lib.rs`: `pub mod catalog;`.
- Fixtures verbatim em `crates/tidal/tests/fixtures/`: `track.json`, `album.json`, `album_tracks.json`, `playlist.json`, `playlist_items.json`, `mix_items.json`.

## Testes (RED → GREEN; 15 novos, valores concretos das fixtures)

- `catalog::tests::track_fixture_parses` — igualdade estrutural completa com `model::Track` (Get Lucky 77646168, versão "feat. Pharrell Williams & Nile Rodgers", 369 s, faixa 8/volume 1, dois artistas com Pharrell por último, álbum embutido com capa, `Lossless`, streamable); 1 GET em `/v1/tracks/77646168`.
- `catalog::tests::album_fixture_maps` — igualdade estrutural com `model::Album` (13 faixas, 4473 s, "2013-05-17", capa, `Lossless`).
- `catalog::tests::album_tracks_fixture_maps_page` — `Page::total == 2`, dois itens (Get Lucky/Contact), primeiro artista "Daft Punk", `track_number` 8 e 13; Contact (`allowStreaming: false`, `streamReady: true`) sai **streamable**; query leva `offset=0&limit=100`.
- `catalog::tests::artist_fixture_maps` — JSON inline (mesmo formato dos artistas internos das fixtures) → `Artist { 8847, "Daft Punk", picture }`.
- `catalog::tests::artist_top_tracks_fixture_maps_page` — envelope construído embrulhando a fixture de faixa (`total 1`, qualidade, artista, streamable) e query `offset=0&limit=5`.
- `catalog::tests::playlist_fixture_maps` — igualdade estrutural com `model::Playlist` (uuid como id, "My Friday", descrição, `image`/`squareImage` como `Image`, 3 faixas, 900 s; `creator_name: None` porque a fixture só traz o id do criador).
- `catalog::tests::playlist_items_skip_videos` — envelope com 4 entradas → `total 4` e **3 faixas** (o vídeo `type: "video"` é pulado); query leva `order=INDEX&orderDirection=ASC&offset=0&limit=100`.
- `catalog::tests::playlist_items_cap_limit_at_100` — pedido com `limit 500` sai na query como `limit=100` (e `Page::limit == 100`).
- `catalog::tests::mix_items_skip_videos` — envelope com 3 → `total 3`, 2 faixas; Contact streamable.
- Unitários puros em `dto/catalog.rs`: `track_without_artist_list_uses_the_single_artist` (fallback do `artist` único), `track_is_streamable_when_either_flag_is_true`, `track_id_accepts_text_and_blank_texts_are_none` (id como texto; `version` em branco → `None`), `page_envelope_maps_offset_limit_total` (e envelope vazio → `Page::empty()`), `playlist_without_creator_name_maps_none`, `non_track_entries_are_skipped`.
- Testes de rede em `127.0.0.1` (servidor de T4, helpers `testing::api`/`gets_to` de T7 reutilizados sem alteração); fixtures servidas com `include_str!`; testes de T6/T7 seguem passando intactos.

## Decisões de projeto

- **`PageDto<T>` genérico:** o envelope se repete em todas as listas (e o T9 usa nas buscas); segui o padrão do TidalFast — `Default` manual sem bound `T: Default` e `bound(deserialize = "T: Deserialize<'de>")` — para o derive do serde compilar com genérico. `into_page` recebe o conversor, e o caso embrulhado tem conversão própria (`into_track_page`) porque o filtro muda a contagem de itens.
- **Vídeos pulados pelo `type`:** a entrada é desserializada com o campo `type` (`kind`); só `type: "track"` (sem caso, ou ausente, como no TidalFast) vira faixa. O `total` da página continua o do envelope — conta o vídeo —, que é o que a paginação espera.
- **`creator_name` só do `name`:** a fixture de playlist traz `creator` com só `id`; playlists de artista costumam trazer `name`. Só o nome vira `creator_name` (`Option`), nunca o id.
- **`text()` promovido a `dto/mod.rs`:** mesmo critério do T7 (ausente/`null`/em branco → ausente), agora compartilhado por conta e catálogo; `dto/account.rs` só perdeu a cópia privada.
- **Tolerância de ids:** `id`/`uuid` de faixa, álbum e artista aceitam número **e** texto (`id_u64` não catalogado) — o T9 e endpoints vários do TIDAL oscilam entre os dois formatos; sem o texto, a decodificação falharia e o pipeline retentaria à toa.

## Preocupações

- **Não há `mix()` (metadados) nem conversão para `model::Mix` nesta fase:** o brief lista só os oito endpoints acima e não há fixture `mix.json`; um `MixDto` sem uso viraria `dead_code` sob clippy `-D warnings`. A nota do orquestrador sobre capas de mix como URL (`imageUrl`/`image_url`) fica registrada aqui para a fase que criar o endpoint de mix — quando existir, a conversão entra em `dto/catalog.rs` junto das demais.
- **`Page::has_more` com vídeo pulado:** como o `total` do envelope conta vídeos e os itens vêm sem eles, uma página só de faixas pode reportar `has_more() == true` mesmo na última página (1 item a mais). O `next`/paginação real fica para a fase de UI; o comportamento é o mesmo do TidalFast, que resolve com `next_offset` na borda.
- **`playlist_items` limita a 100 silenciosamente** (`limit.min(100)`), como o endpoint exige; chamador que pedir 500 recebe 100 sem erro (testado).
- Fixtures copiadas verbatim do TidalFast; `album_tracks.json` e as fixtures de itens repetem o objeto de faixa, então os testes de lista fixam campos de duas faixas diferentes (Get Lucky/Contact), cobrindo os dois lados do `streamable`.

---

## Correção da revisão: `fix(model): paginação pela janela do TIDAL` (`56144da`)

**origem:** revisão do Task 8 — a preocupação de paginação (vídeo pulado fazia `has_more()` mentir numa lista toda baixada) foi julgada Important e corrigida.

- **`crates/model/src/page.rs`:** `has_more()` agora é `offset + limit < total` **em `u64`** (a janela que o TIDAL respondeu, não a contagem de itens filtrados); novo `next_offset() -> u32` = `offset.saturating_add(limit)`; doc comments do struct e dos métodos explicam que `limit` é a janela respondida e que `items` pode vir menor com entradas filtradas. TDD: `page_with_filtered_items_uses_window` e `page_arithmetic_never_overflows` primeiro → FAIL (`next_offset` inexistente) → implementação → PASS; `page_has_more` segue passando sem mudança.
- **`crates/tidal/src/dto/catalog.rs`:** `into_page` e `into_track_page` recebem o `asked_limit` e preenchem `limit` com o `limit` da resposta, caindo para o pedido quando a resposta omitir; `offset` segue o da resposta. Os endpoints passam o limite efetivamente pedido (`playlist_items` passa o já grampeado a 100). TDD: testes ajustados primeiro (`page_envelope_maps_offset_limit_total` com os casos "sem `limit` na resposta" e "envelope vazio"; `non_track_entries_are_skipped` virou `playlist_with_video_paginates_by_the_window`: total 2, limit 2, 1 faixa + 1 vídeo → 1 item, `!has_more()`, `next_offset() == 2`) → FAIL (E0061: assinatura antiga) → implementação → PASS.
- **Verificação:** `nix develop -c cargo test -p tidalgpui-model -p tidalgpui-tidal` → 5 + 88 passed; `cargo clippy -p tidalgpui-model -p tidalgpui-tidal --all-targets -- -D warnings` → 0 avisos; `cargo fmt --all` aplicado; árvore limpa. Nenhum outro crate usa `has_more`/`next_offset` (conferido por grep), então a mudança de semântica está contida.

## Preocupações (da correção)

- **Nenhuma pendente.** O comportamento de paginação agora usa a janela do TIDAL nas três páginas de itens com filtro (playlist, mix) e nas listas puras; o único resquício conhecido — o TIDAL repetir uma faixa entre páginas quando itens são adicionados durante a navegação — é propriedade da API, não desta correção.

