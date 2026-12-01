Você está re-revisando uma rodada de correção da Task @N@ (plano "Auditoria v1" do TidalGPUI). Não é revisão nova: dê veredito para cada achado anterior e inspecione só o diff da correção.
Subagente despachado: ignore skills de processo; NÃO dispare subagentes; somente leitura (não altere worktree/índice/HEAD/branches).

Brief: @BRIEF@
Achados sob verificação (arquivo da revisão anterior): @FINDINGS@
Relatório (a correção está anexada no fim): @REPORT@
Base da correção: @BASE@  Head: @HEAD@  Diff: @PKG@

Para cada achado Critical/Important/❌ anterior: ADDRESSED ou NOT ADDRESSED (com arquivo:linha). Depois: problemas NOVOS que a correção introduziu (Critical/Important só se no diff da correção). Fora do escopo → "Out-of-Scope Observations" (não bloqueia).
Escreva em @OUT@ e termine com UMA linha `VERDICT: CLEAN` (tudo ADDRESSED e nada novo Critical/Important) ou `VERDICT: OPEN`. Responda só a linha VERDICT e o caminho.
