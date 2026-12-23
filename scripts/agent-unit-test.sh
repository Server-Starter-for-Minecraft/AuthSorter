#!/usr/bin/env bash
# Builds the agent and runs its plain-Java unit checks (no test framework needed).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"; JAVA="${JAVA_HOME:+$JAVA_HOME/bin/}java"
B="${BUILD_DIR:-$ROOT/agent/build}"
BUILD_DIR="$B" bash "$ROOT/agent/build.sh" > /dev/null
OUT="$B/unit"; rm -rf "$OUT"; mkdir -p "$OUT"
CP="$B/main"; CP=$(cygpath -m "$CP" 2>/dev/null || echo "$CP"); OUTW=$(cygpath -m "$OUT" 2>/dev/null || echo "$OUT")
"$JAVAC" --release 25 -cp "$CP" -d "$OUTW" "$ROOT/agent/src/test/java/authsorter/agent/SkinTapParseTest.java"
"$JAVA" -cp "$OUTW;$CP" authsorter.agent.SkinTapParseTest 2>/dev/null || "$JAVA" -cp "$OUTW:$CP" authsorter.agent.SkinTapParseTest
