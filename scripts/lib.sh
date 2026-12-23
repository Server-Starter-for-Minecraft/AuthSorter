# Shared by the test scripts (source it). Needs JAVA_HOME (JDK 25) or java on PATH.
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd); ROOT=$(cygpath -m "$ROOT" 2>/dev/null || echo "$ROOT")
PY=python3; "$PY" -c "" 2>/dev/null || PY=python   # (python3 can be a non-working Store alias on Windows)
JAVA="${JAVA_HOME:+$JAVA_HOME/bin/}java"
# Java class path separator and the Forge/NeoForge argument file name for this OS.
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) CPSEP=';'; ARGS_FILE=win_args.txt ;; *) CPSEP=':'; ARGS_FILE=unix_args.txt ;; esac

# Test ports. SLOT (0, 1, ...) moves all of them, so that different server types can be tested at the same time.
SLOT=${SLOT:-0}; O=$((SLOT * 10))
SERVER_PORT=$((25571 + O)); SHIM_PORT=$((30076 + O)); CONTROL_PORT=$((30077 + O)); API_PORT=$((30078 + O))
BEDROCK_PORT=$((19144 + O)); NETHERNET_PORT=$((19145 + O))

# Creates the test key and shared secret in run/ if missing (they are never committed).
test_keys() {
  mkdir -p "$ROOT/run"
  [ -s "$ROOT/run/key.pem" ] || "$PY" -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(16))" "$ROOT/run/key.pem"
  [ -s "$ROOT/run/authsorter.secret" ] || "$PY" -c "import os,sys; open(sys.argv[1],'w').write(os.urandom(32).hex())" "$ROOT/run/authsorter.secret"
}

# wait_done <pid> <log> <seconds>: waits for the server's "Done (" line; fails at once if the process ends first.
wait_done() {
  local i
  for i in $(seq 1 "$3"); do
    grep -q "Done (" "$2" && return 0
    kill -0 "$1" 2>/dev/null || break
    sleep 1
  done
  grep -q "Done (" "$2" && return 0
  tail -20 "$2"; return 1
}

# run_types <function> <types...>: calls the function for every type, JOBS (default 1) at a time, in slots from SLOT up.
# Each running type needs about 3 GB of memory.
run_types() {
  local fn=$1 first=$SLOT slot=$SLOT t; shift
  for t in "$@"; do
    echo "##### $t"; SLOT=$slot "$fn" "$t" &
    slot=$((slot + 1)); if [ $slot -ge $((first + ${JOBS:-1})) ]; then wait; slot=$first; fi
  done; wait
}

# Reads the Java Edition version that this Geyser build speaks from the jar itself, so tests always target the
# version Geyser supports (not Mojang's latest). Sets MC_VERSION and MC_PROTOCOL.
geyser_target() {
  local jar=${1:-$ROOT/servers/geyser/Geyser-Standalone.jar}
  read -r MC_VERSION MC_PROTOCOL < <("$JAVA" -cp "$jar" "$ROOT/tools/mcpl-check/GeyserTarget.java" 2>/dev/null | tr -d '\r')
  [ -n "${MC_PROTOCOL:-}" ] || { echo "cannot read the Java version from $jar" >&2; return 1; }
}

# Sets CMD to the start command of servers/$1 (run it from that folder). $2: the -javaagent argument.
server_cmd() {
  local args
  case $1 in
    vanilla|fabric|youer) CMD=("$JAVA" "$2" -Xmx2G -jar server.jar nogui) ;;
    paper|spigot) CMD=("$JAVA" "$2" -Xmx2G -jar server.jar --nogui) ;;
    neoforge|forge)
      args=$(cd "$ROOT/servers/$1" && ls -d libraries/net/{neoforged/neoforge,minecraftforge/forge}/*/"$ARGS_FILE" 2>/dev/null | sort -V | tail -1)
      [ -n "$args" ] || { echo "no $ARGS_FILE in servers/$1" >&2; return 1; }
      CMD=("$JAVA" "$2" @user_jvm_args.txt "@$args" nogui) ;;
    *) echo "unknown type $1" >&2; return 1 ;;
  esac
}
