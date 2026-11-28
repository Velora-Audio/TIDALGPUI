# Task 3: `app`: curtir e seguir

**Status:** DONE_WITH_CONCERNS (a preocupação 1 é anterior a esta tarefa).
**Commit:** `93a65e8` feat(app): curtir e seguir com rollback.

## O que foi feito

- `crates/app/src/favorites.rs`: entidade compartilhada (global do GPUI, `favorites::shared`), criada pela `Shell` antes das telas. Observa a sessão; sair ou trocar de conta zera tudo, e uma geração de conta descarta respostas no ar.
- Otimismo: no máximo uma escrita no ar por item. Clique durante ela guarda o pedido novo com a geração dele e o envia depois da resposta. Recusa do clique mais recente desfaz e avisa; recusa de clique já superado passa calada.
- Ids: `cached_favorite_ids` para faixas, álbuns e artistas, relidos a cada troca de rota se a leitura falhou. O cache da API morre com o `TidalApi` da sessão.
- Playlists: as da conta (sidebar e Coleção) entram como curtidas e próprias; playlist própria não mostra coração (regra do TidalFast, `ui/collection.rs`). Playlists alheias e mixes: estado pelas escritas feitas no app.
- UI: coração da player bar, coração de linha (todas as tabelas), coração de cabeçalho em álbum, playlist e mix ("Add"/"Added"), Follow/Following no artista, tecla `B` (principal e compacta) e a linha dela no cartão de atalhos.
- A janela compacta passou a desenhar os avisos (a recusa de um `B` lá aparece).
- `TableConfig::hearts` removido; `FavoriteItem` ganhou `Hash`.

## Textos

- Tooltips e rótulos exatos do inventário: "Add to My Collection", "Remove from My Collection", "Follow", "Following", "Add", "Added", "B: Add or remove the playing track from My Collection".
- Avisos de recusa não estão no inventário. Vêm do TidalFast (`app.rs`), sem o sufixo `: {error}`, porque as mensagens de `ApiError` são em português: "Couldn't update My Collection" e "Couldn't update the playlist". O erro vai para o log.

## Testes

| Teste | Onde |
|---|---|
| `like_toggles_optimistically` | shell/like/tests.rs |
| `like_refusal_rolls_back_and_toasts` | shell/like/tests.rs |
| `late_response_does_not_undo_user_toggle` | shell/like/tests.rs |
| `heart_state_follows_ids_cache` | shell/like/tests.rs |
| `signout_clears_favorites_state` | shell/like/tests.rs |
| `b_key_toggles_like_of_playing_track` | shell/keys/tests.rs |

Extras: `follow_button_toggles_artist`, `playlist_and_mix_headers_keep_state_in_app`, `row_heart_toggles_without_playing`.

**Red:** com um `Favorites` vazio (compila, não faz nada), 8 testes rodaram e falharam. Só o `b_key` falhou na própria asserção; os outros 7 falharam na pré-condição do harness (os ids nunca chegavam), não nas asserções de cada um. `row_heart_toggles_without_playing` foi escrito depois da implementação e não foi visto vermelho. Depois do red ajustei os testes (rotas que faltavam no servidor local e o teste da linha, ver preocupação 1).

## Verificação

- `cargo test -p tidalgpui`: 210 passed, 0 failed, 2 ignored.
- `scripts/check.sh`: 0 (fmt, clippy `-D warnings`, testes do workspace).
- `nix build .#default -L`: 0.
- `timeout 8 ./result/bin/tidalgpui`: 124 (no log, só o aviso de `update-desktop-database` ausente).

## Preocupações

1. **Bug anterior: tabelas virtualizadas com altura 0.** Em `375679d`, numa janela de teste 1200x800, `album-row-0` e `liked-row-0` existem mas não estão visíveis (recortadas; `album-table-area` mede 864x0). Provável causa: a coluna do corpo é de altura automática, então o `flex_1` da área da tabela não recebe espaço. Playlist, mix, Coleção e top tracks têm estrutura parecida, mas não foram medidas. Não conferi numa sessão real. Enquanto isso, o coração de linha é inalcançável nessas telas. Não corrigi (fora do escopo); vale tratar antes ou dentro da Task 6.
2. **Curtidas de playlists alheias e mixes feitas fora do app não aparecem.** `favorites/ids` não as traz e o `tidal` não lê essas listas.
3. **Listas não se atualizam:** descurtir não tira a linha de Liked Songs nem o card da Coleção, e curtir não os acrescenta; só o coração muda.
4. **Playlist própria:** só é reconhecida depois que a sidebar (até 500) ou a Coleção (50) a leem; até lá o coração pode aparecer.
5. **Aparição no hover sem teste:** o suporte de teste não observa opacidade. Segue o inventário §14 (hover, menu aberto, foco), então o coração cheio fixo de Liked Songs saiu.
6. **Não portado do TidalFast:** avisos de confirmação no sucesso ("Added to My Collection", "Following artist"…; o brief pedia avisos só na recusa) e o coração da janela compacta (inventário §12, fora da lista do brief).
7. A leitura dos ids faz 3 GETs iguais a `favorites/ids` (um por tipo), como a API da Task 1 expõe.
