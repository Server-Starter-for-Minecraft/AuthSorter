#!/usr/bin/env bash
# Real-Geyser path with Bedrock bots: server (+agent, whitelist on) <- shim <- Geyser Standalone (+skin tap)
# <- bedrock-protocol bots (tools/geyser-bot-test; run "bun install" there once). Bots have no Xbox account, so Geyser runs with
# validate-bedrock-login: false and its skin uploads go to a local fake Global API (tools/geyser-bot-test),
# which answers with a real signed texture. Nothing is sent to api.geysermc.org.
# Usage: scripts/geyser-bot-test.sh <type> <shim-exe> <skin-file>
# Ports: see scripts/lib.sh.
set -uo pipefail
TYPE=$1; SHIM=$2; SKIN=$3
source "$(dirname "$0")/lib.sh"
RUN=$ROOT/run; SRV=$ROOT/servers/$TYPE; GB=$RUN/geyser-bot/$TYPE; T=$ROOT/tools/geyser-bot-test
AGENT_JAR=${AGENT_JAR:-$ROOT/agent/build/authsorter-agent.jar}
test_keys
OUT=$RUN/results/geyser-bot-$TYPE.txt; mkdir -p "$RUN/results" "$GB"; : > "$OUT"
say() { echo "$*" | tee -a "$OUT"; }
uuid() { local h; h=$(printf '%016x' "$1"); echo "00000000-0000-0000-${h:0:4}-${h:4}"; }

# Players: name|xuid|expected Java name|whitelisted
A="Bot Gamer|2535400000000011|.Bot_Gamer|yes"
D="マイクラ太郎|2535400000000001|.BE_d98a|yes"
F="Fail Gamer|2535400000000013|.Fail_Gamer|yes"
E="Not Listed|2535400000000002|.Not_Listed|no"

# --- server: test port, whitelist on (restored at the end)
P=$SRV/server.properties; W=$SRV/whitelist.json
cp "$P" "$P.gbbak"; [ -f "$W" ] && cp "$W" "$W.gbbak"
restore() { mv "$P.gbbak" "$P"; if [ -f "$W.gbbak" ]; then mv "$W.gbbak" "$W"; else rm -f "$W"; fi; }
sed -i "s/^server-port=.*/server-port=$SERVER_PORT/; s/^white-list=.*/white-list=true/" "$P"
wl="["; for p in "$A" "$D" "$F"; do IFS='|' read -r _ x n _ <<<"$p"; wl+="{\"uuid\":\"$(uuid "$x")\",\"name\":\"$n\"},"; done
echo "${wl%,}]" > "$W"
AGENT="-javaagent:$AGENT_JAR=control=127.0.0.1:$CONTROL_PORT;secret=$RUN/authsorter.secret"
server_cmd "$TYPE" "$AGENT" || { restore; exit 1; }
AGENT_LOG=$SRV/logs/authsorter-agent.log; AL0=$( [ -f "$AGENT_LOG" ] && wc -l < "$AGENT_LOG" || echo 0)
SLOG=$RUN/geyser-bot-$TYPE-console.log
cd "$SRV"; "${CMD[@]}" > "$SLOG" 2>&1 & SRV_PID=$!
wait_done $SRV_PID "$SLOG" 180 || { say "server did not start"; kill $SRV_PID; restore; exit 1; }

# --- shim, fake Global API, Geyser
SHIM_LOG=$RUN/geyser-bot-shim-$TYPE.log; rm -f "$SHIM_LOG"
cd "$RUN"; "$SHIM" --listen 127.0.0.1:$SHIM_PORT --server 127.0.0.1:$SERVER_PORT --control 127.0.0.1:$CONTROL_PORT --key key.pem \
  --secret authsorter.secret --log "$SHIM_LOG" --status "$GB/shim-status.json" > /dev/null 2>&1 & SHIM_PID=$!
SIGNED_X=$(IFS='|' read -r _ x _ _ <<<"$D"; echo "$x")   # Geyser shows other players' skins only with a valid Mojang signature
FAIL_X=$(IFS='|' read -r _ x _ _ <<<"$F"; echo "$x")
"$PY" -I "$T/fake-global-api.py" $API_PORT "$SKIN" 600 "$FAIL_X" "$SIGNED_X=$ROOT/tests/fixtures/signed-skin.txt" > "$GB/fake-api.log" 2>&1 & API_PID=$!
cp "$ROOT/servers/geyser/Geyser-Standalone.jar" "$GB/"
cp "$RUN/key.pem" "$GB/key.pem"
rm -f "$GB/config.yml"   # Geyser writes its defaults; the settings below come from the environment
GLOG=$GB/geyser-console.log; rm -rf "$GB/logs"
# Geyser 2.12: RakNet (used by the bots) needs transport "both"; no STUN queries; NetherNet is unused.
cd "$GB"; GEYSER_JAVA_ADDRESS=127.0.0.1 GEYSER_JAVA_PORT=$SHIM_PORT GEYSER_JAVA_AUTH_TYPE=floodgate GEYSER_ADVANCED_FLOODGATE_KEY_FILE=key.pem \
  GEYSER_BEDROCK_ADDRESS=127.0.0.1 GEYSER_BEDROCK_PORT=$BEDROCK_PORT GEYSER_ADVANCED_BEDROCK_VALIDATE_BEDROCK_LOGIN=false \
  GEYSER_BEDROCK_TRANSPORT=both GEYSER_BEDROCK_WEBRTC_PORT=$NETHERNET_PORT GEYSER_BEDROCK_SIGNALING_STUN_DISCOVERY=false \
  GEYSER_ENABLE_METRICS=false GEYSER_NOTIFY_ON_NEW_BEDROCK_UPDATE=false "$JAVA" -Duser.language=en -Duser.country=US "-javaagent:$T/build/ws-redirect.jar=ws://127.0.0.1:$API_PORT/ws" \
  "-javaagent:$AGENT_JAR=role=geyser;control=127.0.0.1:$CONTROL_PORT;secret=$RUN/authsorter.secret" \
  -jar Geyser-Standalone.jar --nogui > "$GLOG" 2>&1 & G_PID=$!
for i in $(seq 1 90); do grep -q "Done (" "$GLOG" && grep -q "SKIN_TAP_" "$SHIM_LOG" 2>/dev/null && break; sleep 1; done
grep -q "Done (" "$GLOG" || { say "Geyser did not start"; tail -20 "$GLOG"; kill $G_PID $SHIM_PID $API_PID $SRV_PID; sleep 4; kill -9 $SRV_PID $G_PID 2>/dev/null; restore; exit 1; }
say "=== hook status"; grep -a "SKIN_TAP_" "$SHIM_LOG" | tee -a "$OUT"; grep -a "ws-redirect" "$GLOG" | tee -a "$OUT"

# --- bots
join() { local stay=${2:-2}; IFS='|' read -r g x n w <<<"$1"; say "=== bot '$g' xuid $x (expect $n, whitelisted=$w)"
  (cd "$T" && bun bedrock-join.ts $BEDROCK_PORT "$g" "$x" "$stay") 2>&1 | grep -a --line-buffered "RESULT\|START_GAME\|FIRST_SKIN" | tee -a "$OUT"; sleep 1; }
# A is still in the game when D joins, so A sees a new player whose skin Geyser does not have yet.
AOUT=$GB/bot-a.txt; rm -f "$AOUT"; (OUT=$AOUT; join "$A" 12) > /dev/null & A_PID=$!
for i in $(seq 1 40); do grep -q "SPAWNED\|KICKED\|ERROR" "$AOUT" 2>/dev/null && break; sleep 0.5; done
join "$D"; wait $A_PID; cat "$AOUT" >> "$OUT"
join "$F"; join "$E"

say "=== agent log"; tail -n +$((AL0 + 1)) "$AGENT_LOG" | grep -a "accepted Bedrock\|refused\|whitelist" | tee -a "$OUT"
say "=== shim log"; grep -a "skin for\|split=" "$SHIM_LOG" | tee -a "$OUT"
say "=== fake API"; cat "$GB/fake-api.log" | tee -a "$OUT"
say "=== server console (joins/kicks)"; grep -a -i "joined the game\|left the game\|whitelist\|white-list\|lost connection" "$SLOG" | tail -12 | tee -a "$OUT"
kill $G_PID $SHIM_PID $API_PID 2>/dev/null; kill $SRV_PID 2>/dev/null; sleep 4; kill -9 $SRV_PID $G_PID 2>/dev/null
restore
# --- verdicts
blk() { awk -v h="=== bot '$1'" 'index($0,h)==1{f=1;next} /^=== /{f=0} f' "$OUT"; }
v() { if eval "$2"; then r=PASS; else r=FAIL; fi; echo "VERDICT $TYPE $1 $r" | tee -a "$OUT"; }
v hook_ok        'grep -q "SKIN_TAP_OK" "$OUT"'
v A_join_skin    'blk "Bot Gamer" | grep -q SPAWNED && grep -q "accepted Bedrock player .Bot_Gamer .*from Geyser upload" "$OUT"'
v A_sees_D_skin  'blk "Bot Gamer" | grep -q "FIRST_SKIN .BE_d98a https://textures.minecraft.net/"'   # not a default skin first
v D_BE_name_skin 'blk "マイクラ太郎" | grep -q SPAWNED && grep -q "accepted Bedrock player .BE_d98a .*from Geyser upload" "$OUT"'
v F_fail_no_wait 'blk "Fail Gamer" | grep -q SPAWNED && grep -Eq "skin for .\.Fail_Gamer. not available after [0-9]{1,4} ms" "$OUT"'
v E_wl_refused   'blk "Not Listed" | grep -qi "KICKED.*white" && ! blk "Not Listed" | grep -q SPAWNED'
