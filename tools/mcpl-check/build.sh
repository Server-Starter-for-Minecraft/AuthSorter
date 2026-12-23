#!/usr/bin/env bash
# Compiles the MCProtocolLib check against the Geyser-Standalone.jar given as $1.
set -euo pipefail
cd "$(dirname "$0")"
JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
rm -rf build && mkdir -p build/classes
"$JAVAC" --release 25 -cp "$1" -d build/classes $(find src -name '*.java')
