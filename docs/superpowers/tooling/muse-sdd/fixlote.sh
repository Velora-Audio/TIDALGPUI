#!/usr/bin/env bash
# uso: fixlote.sh <lote> <base-branch> <F-id>   (brief = fix-wave/<F-id>.md; revisão = verificação achado a achado)
# Executa as tarefas de um lote em sequência numa worktree isolada:
#   implementador Muse -> pacote de revisão -> revisor Muse -> até 3 rodadas de
#   correção (retomando a sessão do implementador) com re-revisão escopada.
# Status por tarefa em $WS/lotes/<lote>.status (uma linha por evento).
set -uo pipefail
lote=$1; base=$2; shift 2
SRC=/home/gusmunix/Developer/TidalGPUI/source
WS=$SRC/.superpowers/sdd/2026-11-30-auditoria-v1
SKILL=/home/gusmunix/Developer/Workflow/SuperPowers/skills/subagent-driven-development
PLAN_REL=docs/superpowers/plans/2026-11-30-auditoria-v1.md
WT=$SRC/.muse/worktrees/auditoria-v1-$lote
BR=auditoria/$lote
ST=$WS/lotes/$lote.status
mkdir -p $WS/lotes $WS/briefs $WS/reports $WS/reviews $WS/prompts $WS/packages
log() { echo "$(date +%H:%M:%S) $*" >> "$ST"; }

if [ ! -d "$WT" ]; then
  git -C $SRC worktree add -b "$BR" "$WT" "$base" >/dev/null 2>&1 || git -C $SRC worktree add "$WT" "$BR" >/dev/null 2>&1 || { log "ERRO worktree"; exit 2; }
  mkdir -p "$WT/target/debug"
  cp -a --reflink=always $SRC/target/debug/{deps,build,.fingerprint} "$WT/target/debug/"
  log "worktree $WT branch $BR base $(git -C "$WT" rev-parse --short HEAD)"
fi
cd "$WT"
PLAN=$WT/$PLAN_REL

verdict() { grep -aoE 'VERDICT: (CLEAN|OPEN)' "$1" 2>/dev/null | tail -1 | awk '{print $2}'; }

for n in "$@"; do
  brief=$WS/briefs/task-$n-brief.md
  report=$WS/reports/task-$n-report.md
  cp $WS/fix-wave/$n.md "$brief" || { log "Task $n: ERRO brief"; continue; }
  BASE=$(git rev-parse HEAD)
  sid=$(cat /proc/sys/kernel/random/uuid)
  echo "$sid" > $WS/prompts/task-$n.session
  ip=$WS/prompts/task-$n-impl.md
  sed -e "s#@N@#$n#g" -e "s#@BRIEF@#$brief#g" -e "s#@REPORT@#$report#g" -e "s#@WT@#$WT#g" -e "s#@BR@#$BR#g" \
      $WS/templates/fix-implementer.md > "$ip"
  cat $WS/global-constraints.md >> "$ip"
  log "Task $n: implementer start base=${BASE:0:7} session=$sid"
  SESSION_ID=$sid $WS/bin/muse-run.sh task-$n-impl "$WT" "$ip" 400 high
  HEAD=$(git rev-parse HEAD)
  if [ "$HEAD" = "$BASE" ]; then log "Task $n: SEM COMMIT (ver $report e logs/task-$n-impl.jsonl)"; continue; fi
  log "Task $n: implementer done ${BASE:0:7}..${HEAD:0:7} status=$(grep -aoE 'DONE_WITH_CONCERNS|DONE|BLOCKED|NEEDS_CONTEXT' "$report" 2>/dev/null | head -1)"

  pkg=$WS/packages/task-$n-r0.diff
  bash $SKILL/scripts/review-package "$PLAN" "$BASE" "$HEAD" "$pkg" >/dev/null
  # Portão do controlador: suíte inteira da workspace (implementadores tendem a rodar só o filtro).
  suite=$WS/reports/task-$n-suite.txt
  nix develop $SRC -c bash -c 'cargo test --workspace --no-fail-fast 2>&1 | grep -E "^test result|FAILED|panicked"' > "$suite" 2>&1
  if grep -q 'FAILED' "$suite"; then
    log "Task $n: SUITE VERMELHA (ver $suite)"
    { echo; echo "## Suíte inteira rodada pelo controlador após a implementação"; echo '```'; cat "$suite"; echo '```'; echo "Há falhas: cada teste FAILED é achado Critical desta tarefa (regressão), salvo se você mostrar pelo diff que o teste não é afetado por ele."; } >> "$pkg"
  else log "Task $n: suite verde"; fi
  rv=$WS/reviews/task-$n-review.md
  rp=$WS/prompts/task-$n-review.md
  sed -e "s#@N@#$n#g" -e "s#@BRIEF@#$brief#g" -e "s#@REPORT@#$report#g" -e "s#@BASE@#$BASE#g" -e "s#@HEAD@#$HEAD#g" \
      -e "s#@PKG@#$pkg#g" -e "s#@OUT@#$rv#g" -e "s#@FINDINGS@#$brief#g" $WS/templates/rereview.md > "$rp"
  cat $WS/global-constraints.md >> "$rp"
  $WS/bin/muse-run.sh task-$n-review "$WT" "$rp" 120 high
  v=$(verdict "$rv"); log "Task $n: review r0 VERDICT=${v:-?}"

  round=0; prev=$HEAD; findings=$rv
  while [ "$v" != "CLEAN" ] && [ $round -lt 3 ]; do
    round=$((round+1))
    fp=$WS/prompts/task-$n-fix$round.md
    sed -e "s#@N@#$n#g" -e "s#@FINDINGS@#$findings#g" -e "s#@REPORT@#$report#g" -e "s#@BRIEF@#$brief#g" \
        $WS/templates/fix.md > "$fp"
    SESSION_ID=$sid $WS/bin/muse-run.sh task-$n-fix$round "$WT" "$fp" 200 high
    NH=$(git rev-parse HEAD)
    if [ "$NH" = "$prev" ]; then log "Task $n: fix round $round sem commit"; break; fi
    pkg=$WS/packages/task-$n-r$round.diff
    bash $SKILL/scripts/review-package "$PLAN" "$prev" "$NH" "$pkg" >/dev/null
    suite=$WS/reports/task-$n-suite-r$round.txt
    nix develop $SRC -c bash -c 'cargo test --workspace --no-fail-fast 2>&1 | grep -E "^test result|FAILED|panicked"' > "$suite" 2>&1
    if grep -q 'FAILED' "$suite"; then log "Task $n: SUITE VERMELHA r$round"; { echo; echo "## Suíte inteira após a correção (controlador)"; echo '```'; cat "$suite"; echo '```'; echo "Cada FAILED é achado Critical novo."; } >> "$pkg"; fi
    rr=$WS/reviews/task-$n-rereview$round.md
    rrp=$WS/prompts/task-$n-rereview$round.md
    sed -e "s#@N@#$n#g" -e "s#@BRIEF@#$brief#g" -e "s#@REPORT@#$report#g" -e "s#@BASE@#$prev#g" -e "s#@HEAD@#$NH#g" \
        -e "s#@PKG@#$pkg#g" -e "s#@OUT@#$rr#g" -e "s#@FINDINGS@#$findings#g" $WS/templates/rereview.md > "$rrp"
    $WS/bin/muse-run.sh task-$n-rereview$round "$WT" "$rrp" 80 high
    v=$(verdict "$rr"); log "Task $n: fix round $round/3 ${prev:0:7}..${NH:0:7} VERDICT=${v:-?}"
    prev=$NH; findings=$rr
  done
  if [ "$v" = "CLEAN" ]; then log "Task $n: complete (commits ${BASE:0:7}..$(git rev-parse --short HEAD), review clean)"
  else log "Task $n: PARKED-CANDIDATE (commits ${BASE:0:7}..$(git rev-parse --short HEAD), findings em $findings)"; fi
done
log "LOTE $lote FIM head=$(git rev-parse --short HEAD)"
