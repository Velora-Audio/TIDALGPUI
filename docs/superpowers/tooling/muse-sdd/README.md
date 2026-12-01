# Ferramental Muse + Superpowers SDD (usado na Auditoria v1)

Claude orquestra; agentes Muse implementam e revisam em worktrees isoladas.

- `muse-run.sh` — roda um agente headless: `muse exec --model ${MUSE_MODEL:-muse-spark-1.3-contributor} --reasoning-effort <effort> --yolo -c agents.execution_capacity=1 --no-foreign-personal-context --json`, dentro do `nix develop`; `SESSION_ID` retoma a mesma sessão (rodadas de correção).
- `lote.sh <lote> <base> <tasks...>` — por tarefa: brief do plano → implementador → portão de suíte inteira → revisor → até 3 rodadas de correção com re-revisão escopada; status em `lotes/<lote>.status`.
- `fixlote.sh <lote> <base> <F-id>` — o mesmo para listas de achados (`fix-wave/<F>.md`), revisão achado a achado.
- `onda.sh <base> "lote:tasks" ...` — lotes em paralelo.
- `templates/` — implementador, revisor, correção, re-revisão (adaptados da SDD).

Caminhos estão fixos para `source/.superpowers/sdd/2026-11-30-auditoria-v1`; troque `WS`/`PLAN_REL` para outro plano.
Lições: o portão de suíte do controlador é obrigatório (implementadores rodam só o filtro; revisores Muse às vezes ignoram a suíte vermelha); `target/` semeado por `cp --reflink` evita recompilar dependências; nunca `git stash` (pilha compartilhada entre worktrees).
