#!/usr/bin/env bash
# Runs scripts/geyser-bot-test.sh on every type and prints the verdict table.
# Usage: scripts/geyser-bot-matrix.sh <shim-exe> <skin-file> [types...]
set -uo pipefail
SHIM=$(realpath "$1"); SKIN=$(realpath "$2"); shift 2
TYPES=${*:-vanilla paper spigot fabric forge neoforge youer}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
for T in $TYPES; do echo "##### $T"; rm -f "$ROOT/run/results/geyser-bot-$T.txt"; timeout 600 bash "$ROOT/scripts/geyser-bot-test.sh" "$T" "$SHIM" "$SKIN" > /dev/null 2>&1; done
echo "| type | hook TAP_OK | A join + skin | D マイクラ太郎 → .BE_d98a + skin | F upload failed, no wait | E unlisted refused |"
echo "|---|---|---|---|---|---|"
for T in $TYPES; do
  f=$ROOT/run/results/geyser-bot-$T.txt
  row="| $T"; for k in hook_ok A_join_skin D_BE_name_skin F_fail_no_wait E_wl_refused; do
    r=$(grep -a "^VERDICT $T $k " "$f" 2>/dev/null | awk '{print $4}'); row+=" | ${r:-no result}"; [ "$r" = PASS ] || bad=1; done
  echo "$row |"
done
exit ${bad:-0}
