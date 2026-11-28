# Task 10 report: páginas e saída da F6

Status: DONE, com ressalvas (abaixo). Base: main em 6987808.

## Commits (main)

- `d27c12d` feat(app): páginas de downloads, histórico e salvar para depois (inclui o critério de saída)
- `c6c9cca` perf(app): grids da coleção virtualizados
- (`4e26625` docs(ledger) entrou depois, não é desta tarefa)

## Verificação (em c6c9cca)

- `nix develop -c ./scripts/check.sh` → 0 (fmt, clippy `-D warnings`, testes: app 371 + 3 ignorados, engine 140, tidal 216, library 24, demais 34/30/4/16).
- `nix build .#default -L` → 0.
- Fumaça isolada (HOME, XDG_* e XDG_RUNTIME_DIR temporários = slot de instância próprio, D-Bus para `/nonexistent`, socket Wayland real) → 124; só avisos do ambiente.
- Suíte do workspace repetida 15 vezes antes dos commits, sem falha.
- O commit feat isolado (sem o grid novo na Coleção) passou clippy e testes antes de ser feito.

## Testes binding: vermelho antes

| Teste (`shell/library_tests.rs`) | Vermelho |
|---|---|
| `rows_not_downloaded_are_greyed_offline` | "album-row-1-unavailable não apareceu" |
| `removing_all_downloads_empties_the_store_and_the_queue` | "downloads-queue-row-0 não apareceu" (página vazia de esqueleto) |
| `clearing_history_empties_the_page` | "history-row-0 não apareceu" |
| `collection_grid_renders_only_visible_cards` | o card 199 estava montado |
| `offline_plays_downloads_with_no_network` | ver abaixo |

### Teste de saída

- **Passou na primeira execução**: sessão offline e reprodução local já vinham das Tasks 8/9.
- Estendido para desenhar a página Downloads: vermelho por "downloads-row-1 não apareceu"; com a página pronta, vermelho pelo motivo real, **"capas sem requisições: left 1, right 0"** (o app pedia capas ao TIDAL em modo offline). Verde com o portão em `http.rs`.
- Mutações (revertidas): sem o resolver local → nenhum PCM (falha); ignorando o modo offline manual no restore → "API sem requisições: left 1, right 0" (falha).
- Cenário: disco de um processo anterior, `offline_mode: true` gravado, grant **vencido** em cofre em memória, endpoints num socket que derruba tudo e conta, fetch do motor e cliente de imagens que falham e contam. Afirma PCM, fila [4, 2] e zero nos três contadores.
- **Zero requisições vale com o modo offline ligado.** Sem ele, a rede morta custa a sonda do login (`a_start_without_network_plays_downloads_after_the_sign_in_probe` fixa que depois dela não sai mais nada; verde de primeira).

### Testes extras

- Vermelho antes: `offline_plays_a_copy_below_the_streaming_quality` (timeout), `queue_rows_not_downloaded_are_greyed_offline`, `an_automatic_offline_session_reconnects_by_itself` (timeout; falha também com o `begin()` antigo), `the_downloads_page_turns_offline_mode_on_and_the_banner_turns_it_off` e os dois de Save for Later (contra o esqueleto).
- **Não vistos vermelhos** (escritos junto do código): `covers_refused_offline_are_asked_again_online`, `the_grid_wraps_like_the_cards_did`, a asserção do total em `the_download_fetcher_asks_for_ranges_and_types_refusals`. `clear_listens` não tem teste próprio na `library` (coberto pelo teste da página).

## O que foi feito

- Rotas `Downloads`, `History`, `SaveForLater` + três linhas no submenu da Coleção.
- **Downloads** (título "Downloaded"): uso e espaço livre; interruptor "Offline mode"; "Remove all downloads" com confirmação (loja, fila, coleções mantidas, pausa); fila (Pause/Resume all, Retry failed, Cancel all, por faixa, avanço, recuo, disco cheio); progresso por coleção; coleções mantidas; faixas guardadas (Play/Shuffle, filtro, ordem) no contexto `tidal:offline`.
- **History**: tabela `listens`, 100 por página, virtualizada, "Clear history" com confirmação.
- **Save for Later**: abas All/Albums/Tracks/Artists/Playlists; catálogo pedido só do que está à vista.
- **Sem rede**: linhas sem cópia cinza e sem tocar (tabelas, fila, History, card de faixa); Play de página leva só o guardado; faixa na shell com "Go online" no modo manual; estado §35 no lugar de páginas não lidas (modo manual) e no Save for Later nunca lido.
- **Grids**: `shell/pages/grid.rs` (par em colunas da `page_list`).

## Correções fora do roteiro (necessárias)

- Sem rede, uma cópia **abaixo** da qualidade do streaming não tocava; agora toca. Online nada mudou (o local só atende o pedido, ou quando a rede falha).
- Ninguém chamava `reconnect()`: o offline automático não voltava, embora o texto prometa. Sonda de 30 s (nunca no modo manual).
- `reconnect()` abria uma geração nova e o cofre passava a recusar os tokens renovados dessa API.
- A falha de rede que derruba a sessão no offline agora notifica os observadores da sessão.
- `download_range` entrega o total com cada pedaço (sem isso não havia porcentagem).
- Páginas e grids tratam `ApiError::Offline` como offline.

## Desvios do inventário

- Vídeos fora do Save for Later (F8), também na aba All.
- Modo offline e "Remove all" na página de Downloads; a tela de ajustes é F7.
- "Tidalfast" virou "TidalGPUI". Textos novos (o TidalFast apaga sem perguntar): "Remove all downloads?" / "Every downloaded song will be removed from this computer and the download queue will be cleared."; "Clear history?" / "The listening history kept on this computer will be removed. This can't be undone."; "Couldn't clear your history", "Couldn't load your history", "Couldn't load Save for Later", "Unknown track" e as dicas de falha da fila.
- History: o TidalFast o mostra na aba "Recent" da fila; aqui é página própria ("History"), com os textos de vazio de lá. Ícone `clock.svg` novo.
- Coleções mantidas em grid que quebra linha (não fileira), sem artistas (a loja não os mantém), subtítulo = nº de faixas, sem "Songs not available" por card.
- Sem a linha de rede medida (sem sinal). A nota "You're offline…" da página virou a faixa da shell.

## Ressalvas

1. **Conferência ao vivo não feita** (baixar, cortar a rede, reiniciar, tocar). A fumaça só sobe o app; as páginas não foram conferidas a olho.
2. Sem cache de capas: sem rede aparecem os espaços vazios; no now playing, faixa/letras/créditos mostram falha de carga.
3. "Cancel all" não solta as coleções mantidas: a sincronização volta a enfileirar playlists e mixes (como no TidalFast).
4. "Clear history" não apaga o `listens.jsonl.imported` antigo; a página relê ao ser aberta (o que toca com ela aberta só entra na próxima visita).
5. Offline, antes de a loja abrir, as linhas aparecem cinza por um instante.
6. Faixas guardadas não têm id de artista: o nome não vira link e o menu não oferece "Go to artist".
7. Porcentagem só em download BTS; DASH mostra os bytes (sem total).
8. Pré-existente: entrando sem rede e reconectando, a sessão não tem o access token para avisar o TIDAL no logout.
