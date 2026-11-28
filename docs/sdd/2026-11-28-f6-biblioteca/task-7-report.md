# Task 7 report: fila de downloads e coleções mantidas

Status: DONE. Commits (main): `a65a680 feat(library): fila de downloads persistida e coleções mantidas`, `52adc09 feat(app): fila de downloads e coleções mantidas`.

## Verificação (na árvore commitada)
- `nix develop -c ./scripts/check.sh` → 0 (app 340 + 3 ignorados, library 24).
- clippy `--workspace --all-targets -D warnings` limpo; `nix build .#default -L` → 0.
- Fumaça isolada (HOME/XDG_*/XDG_RUNTIME_DIR temporários, D-Bus apontando para nada, socket Wayland real) → 124; só avisos do ambiente (fonte do sistema, cofre, update-desktop-database).
- `downloads` + `track_menu` + `sidebar` repetidos 25 vezes: 0 falhas.

## Vermelho antes
- library: 4 testes novos falharam ("no such table: download_jobs" e `todo!()`), depois 24/24.
- app: os 11 primeiros testes de `downloads` contra um esqueleto vazio → 11/11 falharam (asserções e esperas esgotadas), depois 11/11. Inclui os 8 vinculantes.
- menus: 10 falharam com as entradas ainda ausentes, depois verdes.
- `a_collection_that_does_not_fit_is_not_kept` e `the_download_fetcher_asks_for_ranges_and_types_refusals`: escritos depois do código; vistos vermelhos removendo temporariamente a checagem e o `get_range`.
- `download_settings_default_round_trip_and_stay_in_range`: NÃO foi visto vermelho (entrou junto com os campos).

## O que foi feito
- library: migração 6 (`download_jobs`, `kept_collections`; pausa global em `meta`), `queue.rs`; na loja, `staging`/`adopt`, `tracks_of`, `release_tracks`, `remove`.
- app: `downloads.rs` + `downloads/job.rs`, instalado em `main.rs`; settings `download_quality` (ausente = a do streaming) e `download_concurrency` (2, 1..6); `TidalFetcher::get_range`; a sessão chama `set_download_client`; Download/Remove download nos menus de faixa, seleção, álbum, playlist e mix (depois de Copy link; no álbum antes de Credits).
- Nunca rebaixar: conferido ao pedir, após resolver o manifesto e de novo ao guardar. Pedido sem perdas com resposta com perdas e sem cópia = falha `lossy`.
- Contas: sair cancela tudo, zera a entidade e descarta respostas de outra era; disco/banco numa thread só, em ordem.
- API pronta para a Task 10: `queue`, `paused`, `cooldown`, `pause`, `resume`, `cancel`, `pause_all`, `resume_all`, `retry_failed` (com `allow(dead_code)`).

## Avisos (o inventário egui não traz; copiados do TidalFast, salvo o marcado)
- "Download started", "Download removed", "Downloaded", "A download failed", "Songs not available: {n}"
- "The disk is full. Free up space, then resume the downloads."
- "There isn't enough disk space for {name}. It needs about {n}, and {free} is free."
- "Couldn't download {name}: {sign in to TIDAL again and retry | TIDAL is limiting requests, try again in a minute | TIDAL has no song list for this | TIDAL could not be reached, check the connection}"
- "Downloads aren't ready yet" (novo, em inglês curto)

## Ressalvas
1. Rede medida adiada: não há sinal da plataforma. Modo offline é a Task 9 (a fila não o consulta ainda).
2. Menu de artista sem Download: a loja só aceita coleções album|playlist|mix|track (o TidalFast oferece para as top tracks).
3. "Remove download" numa faixa de playlist/mix mantida volta na próxima sincronização (paridade com o TidalFast); álbum já completo não é relido.
4. Faixa indisponível/protegida fica na fila como falha (o TidalFast a tira e anota na coleção); "Retry failed" a tenta de novo.
5. Cada tentativa tem o próprio `.part`: retomada por Range só dentro da tentativa, não entre tentativas.
6. Sem progresso por faixa: o `get_range` do app passa `total = None` e nada coleta os bytes; a Task 10 precisa disso para a barra "{pct} %".
7. `cancel_all` e "Remove all downloads" ficam para a Task 10.
8. `set_download_client` sem teste próprio (conferido por leitura). Nada foi conferido ao vivo contra o TIDAL.
9. `DownloadStore::begin`/`commit` (Task 5) ficaram sem uso no app: ele usa `staging`/`adopt`.
10. A paginação confia no `totalNumberOfItems`: uma resposta sem ele leria só a primeira página e soltaria o resto de uma coleção mantida (mesma regra da reprodução; não visto no TIDAL).
