### Task 10: páginas e saída da fase (Sonnet #medium) — `app`

Páginas Downloads, History e Save for later; linhas cinza offline; faixa de aviso offline; ações de download nos menus (faixa, álbum, playlist, mix — os construtores da F3.5); uso de espaço e "remover tudo"; limpar histórico; grids da Coleção virtualizados (pendência M1 da F3.5). Textos e medidas do inventário (`d-conta.md`).
- [ ] **Testes:** `rows_not_downloaded_are_greyed_offline`, `removing_all_downloads_empties_the_store_and_the_queue`, `clearing_history_empties_the_page`, `collection_grid_renders_only_visible_cards`, **`offline_plays_downloads_with_no_network`** (critério de saída: processo novo, transporte falso que falha em tudo, credencial num cofre em memória, arquivos em disco, saída de áudio falsa; afirma que sai PCM e que o número de requisições é zero).
- [ ] **Commits:** `feat(app): páginas de downloads, histórico e salvar para depois` + `perf(app): grids da coleção virtualizados`.

## Fora da fase

Cache LRU de áudio e buffer em disco (adiado desde a F2): re-adiado explicitamente para depois do critério de saída; reavaliar no fechamento. Sinal de rede medida da plataforma: adiado.

## Saída da F6

- `scripts/check.sh` → 0; `offline_plays_downloads_with_no_network` verde.
- Conferência ao vivo: baixar um álbum, cortar a rede, reiniciar o app, tocar.
- Revisão final (Muse contributor #xhigh) conferindo plano, lista de paridade (linha F6 do roteiro) e inventário (`d-conta.md`).
- Arquivar workspace SDD e revisão em `docs/`.
