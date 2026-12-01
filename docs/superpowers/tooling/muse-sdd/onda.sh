#!/usr/bin/env bash
# uso: onda.sh <base-branch> "<lote>:<tasks...>" ...   (todos os lotes em paralelo)
WS=/home/gusmunix/Developer/TidalGPUI/source/.superpowers/sdd/2026-11-30-auditoria-v1
base=$1; shift
for spec in "$@"; do
  lote=${spec%%:*}; tasks=${spec#*:}
  CARGO_BUILD_JOBS=3 $WS/bin/lote.sh "$lote" "$base" $tasks > $WS/logs/lote-$lote.out 2>&1 &
  sleep 5
done
wait
echo "ONDA FIM"; for spec in "$@"; do lote=${spec%%:*}; tail -1 $WS/lotes/$lote.status; done
