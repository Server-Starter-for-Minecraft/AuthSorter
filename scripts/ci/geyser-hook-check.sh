#!/usr/bin/env bash
# Starts a copy of Geyser Standalone (servers/geyser/Geyser-Standalone.jar) with the AuthSorter skin tap and a shim, and passes if the tap
# reports SKIN_TAP_OK, i.e. it still hooks this Geyser build's skin-upload websocket. No Minecraft server
# (and no EULA) is needed. Geyser's skin uploader connects to api.geysermc.org/ws as it does for any user;
# no player data is sent because no player joins.
# Usage: scripts/ci/geyser-hook-check.sh   (JAVA_HOME: a JDK 25; shim and agent built)
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd); ROOT=$(cygpath -m "$ROOT" 2>/dev/null || echo "$ROOT")
RUN=$ROOT/run/hook-check; G=$RUN/geyser; mkdir -p "$G"
cp "$ROOT/servers/geyser/Geyser-Standalone.jar" "$G/"   # a private copy: never touches servers/geyser
JAVA="${JAVA_HOME:+$JAVA_HOME/bin/}java"
EXE=$ROOT/shim/target/release/authsorter-shim; [ -f "$EXE.exe" ] && EXE=$EXE.exe
rm -f "$RUN/shim.log" "$RUN/status.json"
cd "$RUN"; "$EXE" --listen 127.0.0.1:30086 --server 127.0.0.1:25599 --control 127.0.0.1:30087 --key key.pem \
  --secret authsorter.secret --log "$RUN/shim.log" --status "$RUN/status.json" > /dev/null 2>&1 & SHIM=$!
sleep 1; cp "$RUN/key.pem" "$G/key.pem"
cd "$G"; GEYSER_JAVA_AUTH_TYPE=floodgate GEYSER_ADVANCED_FLOODGATE_KEY_FILE=key.pem GEYSER_BEDROCK_ADDRESS=127.0.0.1 GEYSER_BEDROCK_PORT=19148 \
  GEYSER_BEDROCK_TRANSPORT=both GEYSER_BEDROCK_WEBRTC_PORT=19149 GEYSER_BEDROCK_SIGNALING_STUN_DISCOVERY=false \
  GEYSER_JAVA_ADDRESS=127.0.0.1 GEYSER_JAVA_PORT=30086 GEYSER_ENABLE_METRICS=false \
  "$JAVA" "-javaagent:$ROOT/agent/build/authsorter-agent.jar=role=geyser;control=127.0.0.1:30087;secret=$RUN/authsorter.secret;tapDeadline=90" \
  -jar Geyser-Standalone.jar --nogui > "$RUN/geyser.log" 2>&1 & GEY=$!
for i in $(seq 1 120); do grep -q "SKIN_TAP_" "$RUN/shim.log" 2>/dev/null && break; sleep 1; done
kill $GEY $SHIM 2>/dev/null; sleep 2; kill -9 $GEY 2>/dev/null
grep -a "SKIN_TAP_" "$RUN/shim.log"; cat "$RUN/status.json" 2>/dev/null; echo
if grep -q "SKIN_TAP_OK" "$RUN/shim.log"; then echo "HOOK_CHECK_PASSED"; else echo "HOOK_CHECK_FAILED"; tail -20 "$RUN/geyser.log"; exit 1; fi
