# Task 9 report: modo offline e sessão offline

Status: DONE. Base: main em 6ae281a; 6 commits em cima.

## Commits (main)

- `5f074b1` feat(tidal): guarda de modo offline
- `08428cc` feat(library): rótulos de conteúdo nos downloads
- `e20ec4e` fix(app): filtro de conteúdo na reprodução local
- `7420629` fix(app): cobra ApiError::Offline nos matches
- `c41ad1d` feat(app): nomes dos favoritos no cache
- `48c27b6` feat(app): sessão offline

## Verificação (na árvore commitada)

- `scripts/check.sh` → 0 (fmt, clippy `--workspace --all-targets -D warnings` limpo, `cargo test --workspace`: app 357 + 3 ignorados, engine 140, tidal 216, library 24, demais 34/30/4/16).
- `nix build .#default -L` → 0.
- Fumaça isolada (XDG_*/HOME/XDG_RUNTIME_DIR temporários, socket Wayland real, lock dir isolado pelo runtime temporário): saída 124; só avisos do ambiente (fonte do sistema, update-desktop-database).

## Testes binding (todos verdes)

| Teste | Onde | Vermelho primeiro? |
|---|---|---|
| `offline_mode_refuses_every_request_until_turned_off` | tidal/api.rs | sim: não compilou (sem `Offline`, sem `set_offline_mode`) |
| `a_start_without_network_enters_the_offline_session` | session/tests.rs | sim: com o braço `Network` revertido, cai no login (timeout) |
| `a_refused_grant_still_signs_out` | session/tests.rs | parcial: o estado novo não compila no código velho (`SignedIn{offline}`, `is_offline()`); o sim/não da recusa já era coberto por `restore_rejected_grant_signs_out_and_deletes` (mantido) |
| `an_unreachable_context_plays_what_is_downloaded_in_its_order` | player/tests.rs | sim: `ids: []` (sem o fallback `tracks_of`), timeout |
| `offline_listens_are_queued_for_the_account` | play_report/tests.rs | sim: sem a guarda no `post_event_batch`, o flush envia ("guardado, nada sai" falha) |
| `going_offline_keeps_the_queue_session` | player/tests.rs | sim: tratando offline como logout, o motor recebe `Stop` |
| `local_playback_applies_the_content_filter` | player/tests.rs | sim: a explícita local tocava em vez do `Notice` (timeout). Nota: a 1ª versão do teste era falsa-verde (a faixa tocava e avançava para a 2ª); reescrito para faixa única + `Notice` exato |
| `cached_favorites_have_names_offline` | shell/like/tests.rs | sim: com o mapeamento de nomes desligado, o cache segue vazio (timeout) |

Apoio (verdes): `repeated_network_failures_trip_offline_and_success_resets` (vermelho com o limite em 99), `offline_context_restore_uses_the_store`, `offline_mode_defaults_off_and_persists`, `offline_indicator_shows_when_offline` (estes três, vermelhos por construção — código novo).

## Desenho

- **tidal**: `ApiError::Offline` ("Offline mode is on") + guarda (`AtomicBool`) em `TidalApi::set_offline_mode/is_offline`, checada em `get_json`, `send_raw` (escritas), `get_bytes`, `download_range` e `post_event_batch` — zero socket ligada.
- **settings**: `offline_mode: bool` (padrão `false`, persiste).
- **session**: `SignedIn { user, offline }`; entra logado-offline no restore com grant válido sem rede (usuário do grant: id + país, sem nome) ou com o manual ligado; grant recusado (401 inválido/`invalid_grant`) continua deslogando e limpando o cofre; automático após 3 `Network` seguidas (`note_network_error/ok`, ligadas nos caminhos de contexto/páginas/fila), `reconnect()` sonda com `me()` (vingou→online, rede→segue guardado, 401→desloga); a guarda da API segue o efetivo (manual ou auto).
- **player**: `PlayContext::Downloads` (`tidal:offline`) + `play_downloads`; `play_from_local` (página aberta→só o guardado na ordem; sem ela→`tracks_of` em ordem de entrada), fallback no erro `Network/Offline` do `play_from_catalog` e do `queue_context`; `fetch_context_offline` no restore (`list:` na ordem, `offline` tudo, curtidas pelas favoritas baixadas, álbum/playlist/mix pela página ou pela loja); `downloaded_only/downloaded_all/light_track_of_entry`; `place_restored` mantém os artistas do retrato quando a linha leve não os traz.
- **library**: migração 7 (`downloads`+`download_jobs` ganham `explicit`, `ai`); `DownloadStore::handle()`; `tracks_of` com `ORDER BY rowid`.
- **downloads**: `pump` e `sync_kept` não partem offline (retomam no `notify` da sessão); `Offline` vira `JobError::Network` na fila.
- **play_report**: sem mudança de código — com a sessão guardada, a API segue `Some` e a fila por conta segura os eventos até a volta (o teste fixa).
- **favorites**: `refresh` lê os objetos inteiros (faixas/álbuns/artistas, paginando) e o cache grava título/subtítulo/capa; `with_download_fallback` preenche linha vazia com a loja (a página offline da Task 10 lê por aqui).
- **shell**: indicador "Offline" mínimo na top bar (`#offline-indicator`).

## Mudança de comportamento assumida

- `restore_offline_keeps_the_grant_in_the_vault` (F1) virou `a_start_without_network…`: sem rede e com grant válido, o app entra logado-offline em vez de mostrar o login com aviso.
- `heart_state_follows_ids_cache` conta 3 leituras `limit=100` (o refresh agora lê as páginas cheias) e `collection_resets_between_accounts` espera 2 GETs de `favorites/albums` da conta B (1 do refresh + 1 dos grids). Preço consciente de ler nomes para o cache.

## Preocupações (para a revisão / Task 10)

1. Nomes offline: o cache e a loja guardam nomes de artistas, mas não os ids (a loja não os tem na linha); faixas restauradas offline têm `artist_ids` vazio — bloqueio por artista e rádio não valem nelas; MPRIS/menus usam os nomes.
2. Ordem sem rede: exata para `list:`, página aberta, curtidas (recência) e todos-os-downloads (recência); para página não visitada, vale a ordem de entrada da loja (sem coluna de posição em `download_contexts`).
3. Linhas de download anteriores à migração 7 têm `explicit=false, ai=false` (tratadas como limpas).
4. Sem rede, o usuário offline tem nome vazio (só volta com o primeiro `me()` online).
5. O interruptor manual ainda não tem UI (Task 10: banner/"Go online"; F7: ajustes) — vale via arquivo de settings e pela detecção automática em runtime.
6. `reconnect` que falha por erro não-rede (ex. 500) mantém o offline (padrão seguro).
7. Fixture `long.mp4` toca em <1 s no pace de teste: os testes novos pausam/congelam a fila para não depender da faixa corrente.
