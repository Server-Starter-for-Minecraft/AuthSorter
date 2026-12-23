#!/usr/bin/env bash
# Split-login test without a real device: server (+agent) <- shim <- fakegeyser, where fakegeyser also
# plays the Geyser skin tap. Runs on separate ports so a running stack is not disturbed.
# Usage: scripts/split-test.sh <type> <shim-exe> <tap-skin-file>
#   tap-skin-file: one line "value signature" (a Mojang-signed textures property)
# Env: WL=1 adds case E (a player missing from whitelist.json must be refused; run with white-list=true),
#      JAVA_HOME (JDK 25), AGENT_JAR (default agent/build/authsorter-agent.jar), PORT (server port, default 25571; the server's server.properties must match)
set -uo pipefail
TYPE=$1; SHIM=$2; SKIN=$3
source "$(dirname "$0")/lib.sh"; geyser_target || exit 1   # tests speak the version Geyser speaks
RUN=$ROOT/run; SRV=$ROOT/servers/$TYPE
PORT=${PORT:-$SERVER_PORT}; LISTEN=127.0.0.1:$SHIM_PORT; CONTROL=127.0.0.1:$CONTROL_PORT
FG=$(dirname "$SHIM")/fakegeyser
AGENT_JAR=${AGENT_JAR:-$ROOT/agent/build/authsorter-agent.jar}
AGENT="-javaagent:$AGENT_JAR=control=$CONTROL;secret=$RUN/authsorter.secret"
server_cmd "$TYPE" "$AGENT" || exit 1
OUT=$RUN/results/split-$TYPE.txt; mkdir -p "$RUN/results"; : > "$OUT"
LOG=$RUN/split-$TYPE-console.log
AGENT_LOG=$SRV/logs/authsorter-agent.log; AL0=$( [ -f "$AGENT_LOG" ] && wc -l < "$AGENT_LOG" || echo 0)
cd "$SRV"; "${CMD[@]}" > "$LOG" 2>&1 & SRV_PID=$!
for i in $(seq 1 180); do grep -q "Done (" "$LOG" && break; sleep 1; done
grep -q "Done (" "$LOG" || { echo "server did not start" | tee -a "$OUT"; kill $SRV_PID; exit 1; }
cd "$RUN"; "$SHIM" --listen $LISTEN --server 127.0.0.1:$PORT --control $CONTROL --key key.pem --secret authsorter.secret > "$RUN/split-shim-$TYPE.log" 2>&1 & SHIM_PID=$!
sleep 1
run() { echo "=== $*" | tee -a "$OUT"; "$FG" --target $LISTEN --control $CONTROL --secret authsorter.secret --protocol "$MC_PROTOCOL" "$@" 2>&1 | tee -a "$OUT"; }
run --play --stay 1 --tap-skin "$SKIN" --tap-delay-ms 600 --dump-login "$RUN/split-login-dump-$TYPE.txt"   # A: skin arrives in time
# A': decode what the shim sent to "Geyser" with Geyser's own MCProtocolLib (catches layout mismatches).
GEYSER_JAR=$ROOT/servers/geyser/Geyser-Standalone.jar
[ -n "${MCPL_BUILT:-}" ] || bash "$ROOT/tools/mcpl-check/build.sh" "$GEYSER_JAR" >/dev/null   # (bot-matrix.sh builds it once)
echo "=== MCProtocolLib check" | tee -a "$OUT"
"$JAVA" -cp "$GEYSER_JAR$CPSEP$ROOT/tools/mcpl-check/build/classes" authsorter.mcpl.McplLoginCheck "$RUN/split-login-dump-$TYPE.txt" 2>/dev/null \
  | grep -E "^(ok|FAIL|MCPL|MCProtocolLib)" | tee -a "$OUT"
if [ -z "${ONLY_A:-}" ]; then   # ONLY_A=1: run case A only
run --play --stay 1 --tap-fail --tap-delay-ms 300                  # B: upload failed -> no wait
run --play --stay 1 --tap-skin "$SKIN" --tap-delay-ms 7000         # C: too late -> continue after 5 s
run --gamertag "マイクラ太郎" --xuid 2535400000000001 --play --stay 1 --tap-skin "$SKIN"   # D: lossy name
fi
if [ -n "${WL:-}" ]; then
run --gamertag "Not Listed" --xuid 2535400000000002 --play --stay 1 --tap-skin "$SKIN"   # E: not in whitelist.json
fi
echo "=== agent log" | tee -a "$OUT"; tail -n +$((AL0 + 1)) "$AGENT_LOG" | grep -a "accepted Bedrock\|hooked" | tee -a "$OUT"
echo "=== shim log" | tee -a "$OUT"; grep -a "skin\|split" "$RUN/split-shim-$TYPE.log" | tee -a "$OUT"
kill $SHIM_PID 2>/dev/null; kill $SRV_PID 2>/dev/null; sleep 3; kill -9 $SRV_PID 2>/dev/null
