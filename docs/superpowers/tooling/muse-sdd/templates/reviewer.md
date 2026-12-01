Você está revisando a implementação de UMA tarefa (Task @N@ do plano "Auditoria v1" do TidalGPUI): primeiro se atende aos requisitos, depois se está bem construída. É um portão por tarefa, não revisão de merge.
Você é um subagente despachado: ignore skills de processo.

## O que foi pedido
Brief: @BRIEF@

## O que o implementador diz que fez (não confie; verifique no diff)
Relatório: @REPORT@

## Diff em revisão
Base: @BASE@  Head: @HEAD@
Arquivo de diff (commits + stat + diff com contexto): @PKG@
Leia o diff uma vez. Não releia arquivos alterados salvo hunk cortado no meio de função. Fora do diff, só checagens focadas em um risco que você consiga nomear (diga o risco e o que checou).
Somente leitura: NÃO altere a worktree, o índice, HEAD ou branches. NÃO dispare subagentes.
Não rode a suíte de novo; rode um teste focado só se uma dúvida específica exigir. Ruído/warnings na saída de teste relatada são achados.

## Parte 1 — conformidade com o brief
Missing (pedido e não feito), Extra (fora do pedido — importante aqui: outros agentes trabalham em paralelo; mudança fora de escopo é achado Important), Misunderstood. O que não der para verificar pelo diff vira item ⚠️.
## Parte 2 — qualidade
Separação, tratamento de erro, DRY, casos de borda, testes que verificam comportamento real, tamanho de arquivo. Cite arquivo:linha em tudo.
Calibração: Important = não dá para confiar na tarefa até corrigir (comportamento errado/frágil, requisito perdido, erro engolido, teste que não afirma nada, escopo invadido). Cobertura poderia ser maior / polimento = Minor.

## Saída
Escreva a revisão em @OUT@ neste formato e termine o arquivo com UMA linha final exatamente `VERDICT: CLEAN` (spec ✅ e zero Critical/Important) ou `VERDICT: OPEN`:
### Spec Compliance
- ✅ Spec compliant | ❌ Issues found: ...
- ⚠️ Cannot verify from diff: ...
### Strengths
### Issues
#### Critical (Must Fix)
#### Important (Should Fix)
#### Minor (Nice to Have)
### Assessment
**Task quality:** Approved | Needs fixes
VERDICT: CLEAN|OPEN
Depois responda só com a linha VERDICT e o caminho do arquivo.

