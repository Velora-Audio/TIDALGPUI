# F3.5 Task 2: toasts, título da janela e atalhos

Status: DONE

## Commits

- `52292e1` feat(app): avisos
- `c6dc434` feat(app): título da janela e atalhos

## O que entrou

- `shell/toast.rs`: entidade `Toasts` na shell, desenhada por cima de tudo, 16 px acima da player bar. 5,5 s (info) e 8 s (erro), fade de entrada 0,18 s com deslize de 12 px, saída 0,5 s, movimento reduzido sem fades, hover para o relógio, mensagem repetida conta `×n`, máximo 3.
- API para as próximas tarefas: `toasts.info(texto, cx)`, `toasts.error(texto, cx)`, `toasts.show(Toast::error(texto).action("Undo", |cx| …), cx)`. A entidade está em `Shell::toasts`; passe-a no construtor de quem avisa. Ainda não há chamador, por isso `info`, `error` e `action` levam `allow(dead_code)`.
- `shell/keys.rs`: ações, mapa de teclas e cartão de atalhos (`?`, Ctrl+/; fecha com Escape, X ou clique fora). Contexto `Shell && !Input` para as teclas que um campo usa; as combinações "Always" do TidalFast (Ctrl+F, /, L, H, W, Q) sem contexto.
- A raiz da shell (principal e compacta) agora segura o foco e o recupera quando ele se perde; sem isso nenhuma tecla chegava aos handlers com nada focado (valia também para o Ctrl+B).
- `Player`: `volume_by`, `toggle_mute`, `seek_by` (posição otimista, para toques seguidos somarem), `cycle_repeat`. `NowPlaying::toggle_lyrics`, `SearchBar::focus`.
- Título (`window::title_for`): "Artista - Título" só tocando; sem artista, "Título - TidalGPUI"; pausado, carregando ou parado, "TidalGPUI". Vale nas duas janelas.

`title_resets_when_paused` mantém o nome e o sentido: a regra do TidalFast (`now.playing`) também zera na pausa.

## TDD

- Toasts: `toast_expires_and_errors_stay_longer`, o de repetição/limite e o de hover rodaram vermelhos contra um stub (3 falhas) antes da implementação. `toast_action_runs_and_dismisses` foi escrito depois e passou de primeira.
- Atalhos e título: 10 testes rodaram vermelhos (10 falhas) antes de qualquer código, incluindo os 6 restantes do brief. Depois disso entraram `shortcut_keys_become_keycaps_joined_by_their_words` e o trecho do `space_toggles_play` com o foco num botão; ambos passaram de primeira.

## Verificação

- `scripts/check.sh` → 0 (app: 201 passam, 2 ignorados).
- `cargo test -p tidalgpui` repetido 8 vezes: sempre 201 passam.
- `nix build .#default -L` → 0.
- `timeout 8 ./result/bin/tidalgpui` → 124 (avisos no log: `update-desktop-database` ausente e fonte `.SystemUIFont` não encontrada).
- Não houve conferência visual dos avisos nem do cartão numa janela real, e nenhum atalho foi testado em teclado físico.

## Pontos de atenção

- Ctrl+L, Ctrl+H, Ctrl+W, Ctrl+Q e Ctrl+/ disparam mesmo com campo focado (regra "Always" da referência). No Linux o input liga Ctrl+F e Ctrl+H; o contexto dele tem precedência, e o resultado dessas duas com o campo focado não foi testado.
- `?` está ligado como `?`, `shift-?` e `shift-/`; a forma que cada layout entrega merece conferência ao vivo.
- Fora do escopo, e por isso fora do cartão: B (curtir, Task 3), Ctrl+Shift+A/B, Ctrl+, (Ajustes, F7), teclas de lista (Task 8), "Esc Lyrics: leave full screen" (Task 8) e botões laterais do mouse.
- A janela compacta tem os atalhos do player, fechar e sair; não mostra avisos nem o cartão. Task 3 em diante: um aviso emitido no compacto só aparece se a principal voltar antes de ele expirar.
- O cartão só faz o fade de entrada (sem a escala .95 nem fade de saída).
