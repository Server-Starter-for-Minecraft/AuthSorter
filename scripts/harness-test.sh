#!/usr/bin/env bash
# End-to-end test without a Minecraft server:
#   fakegeyser --(floodgate handshake)--> shim --(online-mode login)--> FakeServerHarness(+agent, real authlib)
# Requires: JAVA_HOME (JDK 25), built shim (cargo build --release) and agent (agent/build.sh),
# authlib + deps jars in run/harness-libs.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if command -v cygpath >/dev/null; then ROOT="$(cygpath -m "$ROOT")"; fi
JAVA="${JAVA_HOME:+$JAVA_HOME/bin/}java"
RUN="$ROOT/run"; mkdir -p "$RUN"; cd "$RUN"
SHIM="$ROOT/shim/target/release/authsorter-shim"
FAKE="$ROOT/shim/target/release/fakegeyser"
PORT=25599
# The harness loads authlib reflectively at run time, so it compiles without the libs.
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" --release 25 -d "$ROOT/agent/build/test" "$ROOT/agent/src/test/java/authsorter/harness/FakeServerHarness.java" || exit 1

"$SHIM" --listen 127.0.0.1:30066 --server 127.0.0.1:$PORT --control 127.0.0.1:30067 --key key.pem --secret authsorter.secret > shim-harness.log 2>&1 &
SHIM_PID=$!
sleep 1
"$JAVA" "-javaagent:$ROOT/agent/build/authsorter-agent.jar=control=127.0.0.1:30067;secret=$RUN/authsorter.secret" \
  -cp "$ROOT/agent/build/test" authsorter.harness.FakeServerHarness "$RUN/harness-libs" $PORT 3 > harness.log 2>&1 &
H_PID=$!
sleep 2
echo "== 1) legit Bedrock login via shim"
"$FAKE" --target 127.0.0.1:30066 --key key.pem --gamertag "Test Gamer" --xuid 2535400000000010 --protocol 777
echo "== 2) forged Floodgate data (wrong key) via shim"
"$FAKE" --target 127.0.0.1:30066 --key key.pem --gamertag "Evil" --xuid 1 --protocol 777 --wrong-key
echo "== 3) no Floodgate data via shim"
"$FAKE" --target 127.0.0.1:30066 --gamertag "Evil" --protocol 777 --no-floodgate
echo "== 4) attacker Java client straight to the server, prefixed name"
"$FAKE" --target 127.0.0.1:$PORT --gamertag "x" --name ".Test_Gamer" --protocol 777 --no-floodgate --direct
sleep 1
kill $SHIM_PID $H_PID 2>/dev/null
echo "== shim log"; cat shim-harness.log
echo "== harness log"; cat harness.log
