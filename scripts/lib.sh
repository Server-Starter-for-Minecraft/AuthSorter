# Shared by the test scripts (source it). Needs JAVA_HOME (JDK 25) or java on PATH.
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd); ROOT=$(cygpath -m "$ROOT" 2>/dev/null || echo "$ROOT")
PY=python3; "$PY" -c "" 2>/dev/null || PY=python   # (python3 can be a non-working Store alias on Windows)
JAVA="${JAVA_HOME:+$JAVA_HOME/bin/}java"
# Java class path separator and the Forge/NeoForge argument file name for this OS.
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) CPSEP=';'; ARGS_FILE=win_args.txt ;; *) CPSEP=':'; ARGS_FILE=unix_args.txt ;; esac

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
