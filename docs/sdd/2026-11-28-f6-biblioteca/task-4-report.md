# Task 4 report: salvar para depois e buscas recentes

Status: DONE, com ressalvas (abaixo). Base: main em 274fb8b.

## Commits (main)

- `ad9f5e9` feat(tidal): salvar para depois
- `19e1810` feat(library): buscas recentes
- `af28127` feat(app): salvar para depois e buscas recentes

## Testes binding (vermelho primeiro)

| Teste | Onde | Vermelho primeiro? |
|---|---|---|
| `the_save_later_list_reads_ids_and_the_next_cursor` | tidal/save_later.rs | sim: `not yet implemented` (stubs). Depois, um erro de teste meu: a 1ª versão do teste de escrita usava `requests_to` com caminho exato, mas o cliente põe `countryCode` na query. Corrigido no teste, não no código |
| `a_save_later_write_names_the_id_and_json_api_type` | tidal/save_later.rs | sim: `not yet implemented` |
| `opening_a_search_result_again_moves_it_to_the_top` | library/recent_searches.rs | sim: `not yet implemented` |
| `only_twelve_recent_searches_are_kept` | library/recent_searches.rs | sim: `not yet implemented` |
| `writes_for_one_item_go_one_at_a_time_and_the_newest_wish_wins` | app/save_later.rs | sim: `not yet implemented` (fila `Writes` com stubs) |

Todos verdes depois da implementação.

## Desenho

- **tidal**: `save_later.rs` lê a relação `userCollectionSaveForLaters/me/relationships/items` (`include=items`, cursor em `page[cursor]`, pela base OpenAPI) e escreve com POST/DELETE e corpo JSON:API `{"data":[{"id","type"}]}`. Tipo desconhecido sai da lista. DELETE 404 vale como feito (como os favoritos).
- **library**: migração 4 `recent_searches` (kind, id, title, subtitle, cover, opened_ms; chave `(kind,id)`). Guarda resultados abertos, não texto digitado (como o TidalFast, recon §1.5). Reabrir apaga e reinsere, então o topo é a linha de maior `rowid`. Teto 12 (`RECENT_SEARCHES_CAP`). Também `clear_recent_searches`.
- **app**:
  - `save_later.rs`: entidade `SaveLater` (lista lida inteira uma vez por conta; `is_saved` cai na escrita pedida). `Writes` é a fila pura: uma escrita por item, a vontade mais nova vence, recusa da vontade final desfaz e avisa com toast.
  - Menus: "Save for Later" / "Remove from Save for Later" em faixa, álbum, playlist da conta, artista e seleção de faixas (não em mix). Posição depois de Collection (faixa, álbum) ou Follow (artista).
  - Dropdown da busca (`top_bar.rs`): com o campo vazio mostra "Recent Searches" (até 10, botão de limpar). Clique em sugestão ou em recente grava e abre.

## Verificação

- `scripts/check.sh` → 0 (fmt, clippy `-D warnings`, testes do workspace).
- `cargo clippy -p tidalgpui-library -p tidalgpui-tidal -p tidalgpui --all-targets -- -D warnings` → 0.
- `nix build .#default -L` → 0 (no commit limpo).
- Fumaça isolada: XDG_* e HOME temporários, `XDG_RUNTIME_DIR` temporário (isola o slot de instância única), `WAYLAND_DISPLAY` com caminho absoluto do compositor real. Saída 124. Avisos do ambiente: fonte do sistema e `update-desktop-database`.
- Testes existentes alterados de propósito: 4 listas exatas de menu ganharam "Save for Later" na posição do inventário (`header/tests.rs`, `sidebar/tests.rs` ×2, `track_menu/tests.rs`).

## Preocupações

1. **Não verificado ao vivo** (recon §6): se o endpoint OpenAPI de Save for Later aceita o token da nossa conta. Construído contra o formato de referência do TidalFast, com o servidor de teste.
2. **Recentes só pelo dropdown**: gravam na busca do campo (sugestões e recentes). Os cards da página de busca e o Enter não gravam ainda. Faixa e vídeo, sem tela própria, reabrem uma busca pelo título.
3. **Toast de recusa sem teste**: a recusa final chama `toast::error`, mas não há teste; a fila é testada, o toast não.
4. **Página "Save for Later"**: fora deste task (T10). Só o estado e os menus.
5. A lista é lida no login (`refresh` no `session_changed`); não há teste do entity com servidor de teste, só da fila.
