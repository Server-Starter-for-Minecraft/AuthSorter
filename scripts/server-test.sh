#!/usr/bin/env bash
# Real-server test: servers/<type> must be prepared (jar/libraries, server.properties, eula.txt).
#   scripts/server-test.sh <vanilla|paper|spigot|fabric|neoforge|forge|youer> [enforce-secure-profile true|false]
# Starts the server with the agent, waits for "Done", starts the shim, then runs fakegeyser:
#   A) Bedrock login through the shim (+ play state + chat)
#   B) attacker: direct Java login with a prefixed name (must be rejected by Mojang)
#   C) attacker: forged Floodgate data via the shim (must be rejected by the shim)
set -uo pipefail
TYPE="$1"; ENFORCE="${2:-true}"
source "$(dirname "$0")/lib.sh"; geyser_target || exit 1
test_keys
SRV="$ROOT/servers/$TYPE"; RUN="$ROOT/run"; mkdir -p "$RUN"
SHIM="$ROOT/shim/target/release/authsorter-shim"
FAKE="$ROOT/shim/target/release/fakegeyser"
PORT=25570
AGENT="-javaagent:$ROOT/agent/build/authsorter-agent.jar=control=127.0.0.1:30067;secret=$RUN/authsorter.secret"
LOG="$SRV/console.log"

cd "$SRV"
[ -f eula.txt ] && grep -q "eula=true" eula.txt || { echo "eula.txt with eula=true missing in $SRV"; exit 1; }
sed -i "s/^enforce-secure-profile=.*/enforce-secure-profile=$ENFORCE/; s/^server-port=.*/server-port=$PORT/" server.properties

server_cmd "$TYPE" "$AGENT" || exit 1

: > "$LOG"
"${CMD[@]}" > "$LOG" 2>&1 < /dev/null &
SRV_PID=$!
echo "started $TYPE (pid $SRV_PID), waiting for Done..."
for i in $(seq 1 600); do
  grep -q "Done (" "$LOG" && break
  kill -0 $SRV_PID 2>/dev/null || { echo "server exited"; tail -40 "$LOG"; exit 1; }
  sleep 1
done
grep -q "Done (" "$LOG" || { echo "timeout"; kill $SRV_PID; exit 1; }

cd "$RUN"
"$SHIM" --listen 127.0.0.1:30066 --server 127.0.0.1:$PORT --control 127.0.0.1:30067 --key key.pem --secret authsorter.secret > "shim-$TYPE.log" 2>&1 &
SHIM_PID=$!
sleep 1
echo "== A) Bedrock login via shim (enforce-secure-profile=$ENFORCE)"
"$FAKE" --target 127.0.0.1:30066 --key key.pem --gamertag "Test Gamer" --xuid 2535400000000010 --protocol "$MC_PROTOCOL" --play --chat "hello from bedrock" --stay 8
echo "== B) attacker: direct Java login with prefixed name"
"$FAKE" --target 127.0.0.1:$PORT --gamertag x --name ".Test_Gamer" --protocol "$MC_PROTOCOL" --no-floodgate --direct
echo "== C) attacker: forged Floodgate data via shim"
"$FAKE" --target 127.0.0.1:30066 --gamertag "Evil" --xuid 1 --protocol "$MC_PROTOCOL" --wrong-key
sleep 2
kill $SHIM_PID 2>/dev/null
kill $SRV_PID 2>/dev/null; sleep 3; kill -9 $SRV_PID 2>/dev/null
echo "== agent / login lines from $TYPE console"
grep -aE "\[AuthSorter\]|joined the game|left the game|lost connection|Disconnecting|hello from bedrock|Failed to verify|secure chat|UUID of player|logged in with entity" "$LOG" | grep -v "^\s*at " | head -40
echo "== shim log"; cat "shim-$TYPE.log"
