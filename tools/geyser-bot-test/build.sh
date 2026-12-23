#!/usr/bin/env bash
# Builds build/ws-redirect.jar (test-only agent). JAVA_HOME: a JDK 25.
set -euo pipefail
cd "$(dirname "$0")"
J="${JAVA_HOME:+$JAVA_HOME/bin/}"
rm -rf build && mkdir -p build/classes
"${J}javac" --release 25 -d build/classes $(find src -name '*.java')
printf 'Premain-Class: authsorter.wsredirect.WsRedirect\n' > build/MANIFEST.MF
"${J}jar" --create --file build/ws-redirect.jar --manifest build/MANIFEST.MF -C build/classes .
echo built build/ws-redirect.jar
