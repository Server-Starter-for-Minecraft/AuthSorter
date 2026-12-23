#!/usr/bin/env bash
# Runs scripts/split-test.sh (with WL=1) on every server type and prints a PASS/FAIL table.
# For each type it temporarily sets server-port=25571 and white-list=true and writes a whitelist.json
# with the two test players' Floodgate UUIDs, then restores the original files.
# Usage: scripts/bot-matrix.sh <shim-exe> <tap-skin-file> [types...]   (JAVA_HOME, AGENT_JAR as for split-test.sh)
set -uo pipefail
SHIM=$(realpath "$1"); SKIN=$(realpath "$2"); shift 2
TYPES=${*:-vanilla paper spigot fabric forge neoforge youer}
source "$(dirname "$0")/lib.sh"
for T in $TYPES; do
  S=$ROOT/servers/$T; P=$S/server.properties; W=$S/whitelist.json
  cp "$P" "$P.botbak"; [ -f "$W" ] && cp "$W" "$W.botbak"
  sed -i 's/^server-port=.*/server-port=25571/; s/^white-list=.*/white-list=true/' "$P"
  printf '[{"uuid":"00000000-0000-0000-0009-01eed05d100a","name":".Test_Gamer"},{"uuid":"00000000-0000-0000-0009-01eed05d1001","name":".BE_d98a"}]\n' > "$W"
  rm -f "$ROOT/run/results/split-$T.txt"   # never report an earlier run
  echo "##### $T"
  WL=1 timeout 600 bash "$ROOT/scripts/split-test.sh" "$T" "$SHIM" "$SKIN" > /dev/null 2>&1
  mv "$P.botbak" "$P"; if [ -f "$W.botbak" ]; then mv "$W.botbak" "$W"; else rm -f "$W"; fi
done
"$PY" "$ROOT/scripts/bot-matrix-summary.py" "$ROOT/run/results" $TYPES   # exits 1 unless every check passed
