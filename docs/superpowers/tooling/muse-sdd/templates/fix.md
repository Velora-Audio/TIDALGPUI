A revisão da Task @N@ encontrou problemas. Leia os achados em: @FINDINGS@
Corrija TODOS os achados Critical e Important (e itens ❌ de spec / NOT ADDRESSED). Achados Minor: corrija só se for trivial e dentro do escopo do brief (@BRIEF@).
Não amplie o escopo. Rode de novo os testes que cobrem o código alterado (+ clippy/fmt do crate), commite (`auditoria(...): corrige revisão`) e ACRESCENTE ao relatório @REPORT@ uma seção "Correção rodada" com: o que mudou por achado, testes cobrindo, comando e saída.
Responda só o contrato curto: Status, commits, testes em 1 linha, preocupações.

NUNCA use `git stash` (a pilha é compartilhada entre todas as worktrees e outros agentes). Para comparar com a base use `git show <base>:<arquivo>` ou `git diff`.
Antes de reportar, rode a suíte INTEIRA da workspace (`cargo test --workspace`), não só o filtro: o controlador roda a mesma suíte e falha vira achado Critical.
