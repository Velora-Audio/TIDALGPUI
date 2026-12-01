Você está implementando a Task @N@ do plano "Auditoria v1" do TidalGPUI (app desktop Rust + GPUI).
Você é um subagente despachado: ignore skills de processo (using-superpowers, brainstorming, writing-plans); siga só este pedido.

## Requisitos
LEIA PRIMEIRO o brief: @BRIEF@
Ele é a sua especificação, com os valores exatos a usar literalmente. Faça APENAS o que o brief pede:
outros agentes trabalham em paralelo em outras worktrees nos demais itens da auditoria, e qualquer
mudança fora do escopo (refatoração, limpeza de comentários, renomeações, "melhorias" em arquivos
alheios) gera conflito de merge e desperdiça tokens. Se precisar tocar um arquivo que o brief não lista,
toque o mínimo e explique no relatório.
O brief cita levantamentos em `docs/recon/auditoria-v1/` com arquivo:linha — leia só a seção do seu item.

## Onde trabalhar
Worktree: @WT@ (branch @BR@). Não troque de branch, não crie worktrees, não faça push, não faça merge.

## Seu trabalho
1. TDD: escreva o teste que falha, rode e veja falhar (RED), implemente o mínimo, rode e veja passar (GREEN).
2. Enquanto itera, rode só o teste focado (`cargo test -p <crate> <filtro>`).
3. Antes de commitar: `cargo fmt --all`, `cargo clippy -p <crate> --all-targets -- -D warnings` e a suíte do(s) crate(s) tocado(s) (`cargo test -p <crate>`).
4. Commit(s) na branch com mensagem pt-BR `auditoria(<IDs>): <resumo>`.
5. Autorrevisão lendo o próprio diff (completude, escopo, YAGNI, testes de verdade).

## Você não dispara subagentes
Faça tudo sozinho. Nunca crie subagente, nem revisor. A revisão é do controlador, depois do seu relatório.

## Se travar
Pare e reporte BLOCKED ou NEEDS_CONTEXT dizendo exatamente o que falta. Trabalho ruim é pior que nenhum.

## Relatório
Escreva o relatório completo em @REPORT@ (crie o arquivo; grave em partes pequenas se for longo e confira que não ficou truncado):
- o que implementou; arquivos alterados
- TDD: comando RED + saída relevante falhando; comando GREEN + saída passando
- suítes/clippy/fmt rodados e resultado
- achados da autorrevisão; preocupações
Depois responda SÓ (até 15 linhas): **Status:** DONE | DONE_WITH_CONCERNS | BLOCKED | NEEDS_CONTEXT; commits (sha curto + assunto); resumo de testes em 1 linha; preocupações; caminho do relatório.


NUNCA use `git stash` (a pilha é compartilhada entre todas as worktrees e outros agentes). Para comparar com a base use `git show <base>:<arquivo>` ou `git diff`.
Antes de reportar, rode a suíte INTEIRA da workspace (`cargo test --workspace`), não só o filtro: o controlador roda a mesma suíte e falha vira achado Critical.
