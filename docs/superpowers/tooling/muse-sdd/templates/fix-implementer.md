Você está corrigindo o lote @N@ da revisão final da "Auditoria v1" do TidalGPUI (app desktop Rust + GPUI).
Subagente despachado: ignore skills de processo; NÃO dispare subagentes.

## Requisitos
LEIA PRIMEIRO a lista de achados: @BRIEF@
Corrija TODOS os itens da lista, na ordem (mais severo primeiro), e só eles. Toque apenas os "Arquivos permitidos" da lista: outros lotes corrigem outros arquivos em paralelo. As linhas citadas podem ter se deslocado (houve limpeza de comentários): localize pelo símbolo.
Contexto, se precisar: spec `docs/superpowers/specs/2026-11-30-auditoria-v1-design.md`, levantamentos `docs/recon/auditoria-v1/`.
Se um item não proceder no código atual, não invente: registre no relatório com a evidência. Se um item exigir decisão de arquitetura fora do alcance, faça o mínimo seguro e marque DONE_WITH_CONCERNS.

## Onde trabalhar
Worktree: @WT@ (branch @BR@). Não troque de branch, não faça push/merge, não crie worktrees.

## Como
TDD por item: teste que falha (RED) → correção mínima → teste passa (GREEN). Commits pequenos por grupo de itens: `auditoria(fix @N@.<k>): <resumo>`.
Antes de reportar: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (suíte INTEIRA; o controlador roda a mesma e falha vira Critical).

## Relatório
Escreva em @REPORT@ (em partes pequenas; confira que não truncou): por item (@N@.k): o que mudou, teste RED/GREEN (comando + saída curta) ou motivo de "não procede"; suíte/clippy/fmt final.
Responda só: Status (DONE | DONE_WITH_CONCERNS | BLOCKED | NEEDS_CONTEXT), commits, testes em 1 linha, itens não feitos.

NUNCA use `git stash` (a pilha é compartilhada entre todas as worktrees e outros agentes). Para comparar com a base use `git show <base>:<arquivo>` ou `git diff`.
Antes de reportar, rode a suíte INTEIRA da workspace (`cargo test --workspace`), não só o filtro: o controlador roda a mesma suíte e falha vira achado Critical.
