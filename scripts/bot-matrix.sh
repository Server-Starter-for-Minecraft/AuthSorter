#!/usr/bin/env bash
# Runs scripts/split-test.sh (with WL=1) on every server type and prints a PASS/FAIL table.
# For each type it temporarily sets a test server-port and white-list=true and writes a whitelist.json
# with the two test players' Floodgate UUIDs, then restores the original files.
# Usage: scripts/bot-matrix.sh <shim-exe> <tap-skin-file> [types...]   (JAVA_HOME, AGENT_JAR as for split-test.sh; JOBS=2 tests two types at a time)
set -uo pipefail
SHIM=$(realpath "$1"); SKIN=$(realpath "$2"); shift 2
TYPES=${*:-vanilla paper spigot fabric forge neoforge youer}
source "$(dirname "$0")/lib.sh"
bash "$ROOT/tools/mcpl-check/build.sh" "$ROOT/servers/geyser/Geyser-Standalone.jar" >/dev/null || exit 1; export MCPL_BUILT=1
one() (   # a subshell: runs in its own slot
  T=$1; source "$ROOT/scripts/lib.sh"
  S=$ROOT/servers/$T; P=$S/server.properties; W=$S/whitelist.json
  cp "$P" "$P.botbak"; [ -f "$W" ] && cp "$W" "$W.botbak"
  sed -i "s/^server-port=.*/server-port=$SERVER_PORT/; s/^white-list=.*/white-list=true/" "$P"
  printf '[{"uuid":"00000000-0000-0000-0009-01eed05d100a","name":".Test_Gamer"},{"uuid":"00000000-0000-0000-0009-01eed05d1001","name":".BE_d98a"}]\n' > "$W"
  rm -f "$ROOT/run/results/split-$T.txt"   # never report an earlier run
  SLOT=$SLOT WL=1 timeout 600 bash "$ROOT/scripts/split-test.sh" "$T" "$SHIM" "$SKIN" > /dev/null 2>&1
  mv "$P.botbak" "$P"; if [ -f "$W.botbak" ]; then mv "$W.botbak" "$W"; else rm -f "$W"; fi
)
run_types one $TYPES
"$PY" "$ROOT/scripts/bot-matrix-summary.py" "$ROOT/run/results" $TYPES   # exits 1 unless every check passed
