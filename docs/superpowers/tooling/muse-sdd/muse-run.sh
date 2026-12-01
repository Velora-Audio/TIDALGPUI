#!/usr/bin/env bash
# uso: muse-run.sh <id> <workdir> <prompt-file> [max-steps] [effort]
# Roda um agente Muse Spark 1.3 Contributor headless, sem aprovação/sandbox (--yolo),
# sem subagentes (execution_capacity=1), dentro do devShell do flake.
set -uo pipefail
SESSION_ID=${SESSION_ID:-}
id=$1; wd=$2; pf=$3; steps=${4:-250}; effort=${5:-high}
WS=/home/gusmunix/Developer/TidalGPUI/source/.superpowers/sdd/2026-11-30-auditoria-v1
log=$WS/logs/$id
cd "$wd" || exit 2
echo "$(date -Is) START $id wd=$wd pf=$pf steps=$steps effort=$effort" >> $WS/logs/runs.log
CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4} nix develop /home/gusmunix/Developer/TidalGPUI/source -c \
  muse exec \
    --model "${MUSE_MODEL:-muse-spark-1.3-contributor}" \
    --reasoning-effort "$effort" \
    --yolo \
    -c agents.execution_capacity=1 \
    --max-model-steps "$steps" \
    --json \
    --no-foreign-personal-context \
    ${SESSION_ID:+--session-id "${SESSION_ID:-}"} \
    --prompt-file "$pf" >> "$log.jsonl" 2>> "$log.stderr"
rc=$?
echo "$(date -Is) END $id rc=$rc" >> $WS/logs/runs.log
exit $rc
