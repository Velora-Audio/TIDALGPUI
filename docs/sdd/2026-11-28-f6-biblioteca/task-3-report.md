# Task 3 report: favoritos em cache local

Status: DONE, com ressalvas (abaixo). Base: main em 9949a17.

## Commits (main)

- `4ec885f` refactor(app): dono compartilhado da biblioteca
- `7f0fa40` fix(tidal): casos de borda dos favoritos
- `894b3c4` feat(library): favoritos em cache (emendado sobre a versão inicial, ainda não publicada, para incluir a API `*_detached`)
- `2bd8953` feat(app): favoritos em cache local

## Verificação

- `scripts/check.sh` → 0 (fmt, clippy `-D warnings`, `cargo test --workspace`: app 321, library 13, tidal 206, test-server 122 e demais).
- `cargo clippy --workspace --all-targets -- -D warnings` limpo.
- `nix build .#default -L` → 0 (árvore limpa, depois dos commits).
- Fumaça isolada: XDG_* temporários, HOME temporário, `XDG_RUNTIME_DIR` temporário, e `WAYLAND_DISPLAY` com o caminho absoluto do compositor real. Saída 124. A primeira tentativa deu 101 porque o `XDG_RUNTIME_DIR` temporário escondeu o socket Wayland (erro meu de isolamento, não do app). Avisos do ambiente: cofre DBus e fonte do sistema.

## Testes binding

| Teste | Onde | Vermelho primeiro? |
|---|---|---|
| `save_retries_with_the_singular_field_on_400` | tidal/collection.rs | sim: falhou em `expect` (400 sem repetir) |
| `unsave_treats_404_as_done` | tidal/collection.rs | não: o 404 já era tratado em `delete_favorite_path` (F3.5). O teste fixa o comportamento |
| `saved_state_is_unknown_before_the_first_sync` | library/favorites.rs | sim: `not yet implemented` |
| `a_partial_or_failed_sync_deletes_nothing` | library/favorites.rs | sim: `not yet implemented` |
| `favorites_load_from_cache_without_network` | app/shell/like/tests.rs | sim: "condição não chegou em 3s" (cache nunca lido) |

Extras: `written_favorites_survive_a_reopen` (library, vermelho com `not yet implemented`), `confirmed_writes_reach_the_cache` (app, **passou na primeira execução**: o write-through foi escrito no mesmo passo que o teste; não há vermelho observado para essa parte). O teste de Task 2 `the_library_follows_the_signed_in_account` ficou verde no refactor.

## Desenho

- **Dono compartilhado** (`crates/app/src/shared_library.rs`): entidade global instalada em `main.rs` antes do `Player` e da `Shell`. Abre o banco no login, solta no logout ou troca (era contra aberturas atrasadas). O `Player` observa e faz `finish_listen` ao soltar, antes do `set_library`. `Player::library_for_test` foi removido; o teste de Task 2 lê o dono.
- **tidal**: `post_favorite_form` recebe `(plural, singular)`. Um 400 repete uma vez com o singular (`trackId`, `albumId`, `artistId`).
- **library** (migração 3, tabela `favorites`: kind, id, added_ms, title, subtitle, cover; marca `favorites.synced` em `meta`): `favorites()` devolve `Unknown` até a primeira sincronização. `FavoritesSync::read(kind, rows)` acumula e `commit_detached()` troca cada tipo lido numa transação. Sincronização abandonada não escreve nada. `put_favorite_detached` / `drop_favorite_detached` seguem a fila FIFO do banco (padrão de `record_listen_detached`).
- **app**: `Favorites` lê o cache quando o banco da conta abre (confere `account_id`), põe o estado no ar e espera o TIDAL. A sincronização troca o conjunto de faixas, álbuns e artistas (playlists e mixes continuam só no app) e aplica as escritas feitas por cima. Escrita confirmada → cache. Se o banco abre depois da sincronização, o cache recebe o estado do TIDAL.

## Mudanças de comportamento

- Sincronização parcial agora não aplica nada (antes, as listas que chegaram eram absorvidas).
- Itens que o TIDAL deixou de listar saem do estado (antes ficavam para sempre na sessão).

## Preocupações

1. Linhas de sincronização só têm ids: `title`, `subtitle` e `cover` ficam vazios até uma tarefa posterior ler as páginas completas. O cache serve o coração, não ainda a página offline.
2. Falha no meio da transação (rollback) não tem teste; o caso "sincronização abandonada" tem.
3. A correção "banco abre depois da sincronização" não tem teste dedicado (a corrida não é reproduzível de forma determinística aqui).
4. Os testes de like agora instalam o dono com um dir de state temporário em cada `harness`.
5. A árvore do repositório ficou limpa; `.superpowers/` é ignorado, então este relatório não foi commitado.
