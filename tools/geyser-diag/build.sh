#!/usr/bin/env bash
# Builds build/geyser-diag.jar (diagnostic javaagent for Geyser Standalone; see src/authsorter/diag/DiagAgent.java).
set -euo pipefail
cd "$(dirname "$0")"
JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
JAR="${JAVA_HOME:+$JAVA_HOME/bin/}jar"
rm -rf build && mkdir -p build/classes
"$JAVAC" --release 25 -d build/classes $(find src -name '*.java')
printf 'Premain-Class: authsorter.diag.DiagAgent\n' > build/MANIFEST.MF
"$JAR" --create --file build/geyser-diag.jar --manifest build/MANIFEST.MF -C build/classes .
echo "built $(pwd)/build/geyser-diag.jar"
