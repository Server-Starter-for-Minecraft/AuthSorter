#!/usr/bin/env bash
# Builds $BUILD_DIR/authsorter-agent.jar (default build/) with a plain JDK 25 (javac + jar), no Gradle needed.
# JAVA_HOME may point to any JDK >= 25 (java.lang.classfile is final since 24).
set -euo pipefail
cd "$(dirname "$0")"
# BUILD_DIR (default: build) lets tests build elsewhere while a running server/Geyser holds build/authsorter-agent.jar.
B="${BUILD_DIR:-build}"
JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
JAR="${JAVA_HOME:+$JAVA_HOME/bin/}jar"
rm -rf "$B" && mkdir -p "$B/bridge" "$B/main" "$B/res"
"$JAVAC" --release 25 -d $B/bridge $(find src/bridge/java -name '*.java')
"$JAR" --create --file $B/res/authsorter-bridge.jar -C $B/bridge .
"$JAVAC" --release 25 -d $B/main $(find src/main/java -name '*.java')
cp $B/res/authsorter-bridge.jar $B/main/
cat > $B/MANIFEST.MF <<EOF
Premain-Class: authsorter.agent.AuthSorterAgent
Agent-Class: authsorter.agent.AuthSorterAgent
Can-Redefine-Classes: false
Can-Retransform-Classes: false
Implementation-Title: AuthSorter agent (PoC)
EOF
"$JAR" --create --file $B/authsorter-agent.jar --manifest $B/MANIFEST.MF -C $B/main .
echo "built $(pwd)/$B/authsorter-agent.jar"
