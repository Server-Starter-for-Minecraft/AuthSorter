#!/usr/bin/env bash
# Downloads test servers and Geyser Standalone from their official sources into servers/<type>/ (CI and fresh checkouts).
#   geyser: GeyserMC (latest build)   vanilla: Mojang   paper: PaperMC   fabric: FabricMC
#   forge, neoforge: their official installers   youer: MohistMC
# Spigot (BuildTools, a long local build) is tested locally only.
# Usage: scripts/ci/fetch-servers.sh <types...>     "geyser" must be fetched first: the servers are downloaded for the
# Minecraft version that this Geyser build supports, read from its jar. That is often NOT Mojang's latest version.
# Exit code 78: the server type has no (stable enough) build for that version yet.
#
# EULA: the Minecraft servers will not start until the server owner accepts the Minecraft EULA
# (https://aka.ms/MinecraftEULA). This script writes eula=true ONLY if MINECRAFT_EULA=true is set explicitly by the
# repository owner (in CI: the repository variable MINECRAFT_EULA_ACCEPTED). It never accepts it on its own.
set -euo pipefail
source "$(dirname "$0")/../lib.sh"
UA="AuthSorter-tests (https://github.com/Server-Starter-for-Minecraft/AuthSorter)"
MC=
get() { curl -fsSL --retry 3 -A "$UA" "$@"; }
no_build() { echo "::warning::$1 has no build for Minecraft $MC (the version Geyser supports); skipped" >&2; exit 78; }
json() { "$PY" -I -c "import json,sys; d=json.load(sys.stdin); print($1)" | tr -d "\r"; }   # no CR from Windows Python
sha_ok() { echo "$2  $1" | sha256sum -c --quiet - || { echo "checksum mismatch: $1" >&2; exit 1; }; }

server_dir() {
  local d=$ROOT/servers/$1; mkdir -p "$d"
  # Test settings used by scripts/split-test.sh and bot-matrix.sh (flat world for a quick start).
  [ -f "$d/server.properties" ] || printf 'server-port=25571\nonline-mode=true\nwhite-list=false\nnetwork-compression-threshold=256\nlevel-type=minecraft\\:flat\nspawn-protection=0\n' > "$d/server.properties"
  if [ "${MINECRAFT_EULA:-}" = "true" ]; then echo "eula=true" > "$d/eula.txt"; fi
  echo "$d"
}

for t in "$@"; do
  if [ "$t" != geyser ] && [ -z "$MC" ]; then geyser_target; MC=$MC_VERSION; echo "Geyser supports Minecraft $MC (protocol $MC_PROTOCOL)"; fi
  case $t in
    vanilla)
      d=$(server_dir vanilla)
      meta=$(get https://piston-meta.mojang.com/mc/game/version_manifest_v2.json | json "[v['url'] for v in d['versions'] if v['id']=='$MC'][0]")
      read -r url sha1 < <(get "$meta" | json "d['downloads']['server']['url']+' '+d['downloads']['server']['sha1']")
      get -o "$d/server.jar" "$url"; echo "$sha1  $d/server.jar" | sha1sum -c --quiet - ;;
    paper)
      d=$(server_dir paper)
      get -o /dev/null "https://fill.papermc.io/v3/projects/paper/versions/$MC" || no_build paper
      read -r url sha < <(get "https://fill.papermc.io/v3/projects/paper/versions/$MC/builds/latest" \
        | json "d['downloads']['server:default']['url']+' '+d['downloads']['server:default']['checksums']['sha256']")
      get -o "$d/server.jar" "$url"; sha_ok "$d/server.jar" "$sha" ;;
    fabric)
      d=$(server_dir fabric)
      get https://meta.fabricmc.net/v2/versions/game | json "'\n'.join(v['version'] for v in d)" | grep -qxF "$MC" || no_build fabric
      loader=$(get https://meta.fabricmc.net/v2/versions/loader | json "[v['version'] for v in d if v['stable']][0]")
      inst=$(get https://meta.fabricmc.net/v2/versions/installer | json "[v['version'] for v in d if v['stable']][0]")
      get -o "$d/server.jar" "https://meta.fabricmc.net/v2/versions/loader/$MC/$loader/$inst/server/jar" ;;
    forge)
      ver=$(get https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json | json "d['promos'].get('$MC-recommended') or d['promos'].get('$MC-latest') or ''")
      [ -n "$ver" ] || no_build forge
      d=$(server_dir forge); u=https://maven.minecraftforge.net/net/minecraftforge/forge/$MC-$ver/forge-$MC-$ver-installer.jar
      get -o "$d/installer.jar" "$u"; echo "$(get "$u.sha1")  $d/installer.jar" | sha1sum -c --quiet -
      (cd "$d" && "$JAVA" -jar installer.jar --installServer > install.log 2>&1) || { tail -20 "$d/install.log"; exit 1; } ;;
    neoforge)
      # NeoForge versions are <mc>.<build>, with <mc> padded to three parts (26.3 -> 26.3.0.x). Stable first, then beta.
      ver=$(get https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge | json "(lambda v: ([x for x in v if '-' not in x] or v or [''])[-1])([x for x in d['versions'] if x.startswith('.'.join(('$MC'.split('.')+['0','0'])[:3])+'.')])")
      [ -n "$ver" ] || no_build neoforge
      d=$(server_dir neoforge); u=https://maven.neoforged.net/releases/net/neoforged/neoforge/$ver/neoforge-$ver-installer.jar
      get -o "$d/installer.jar" "$u"; sha_ok "$d/installer.jar" "$(get "$u.sha256")"
      (cd "$d" && "$JAVA" -jar installer.jar --installServer > install.log 2>&1) || { tail -20 "$d/install.log"; exit 1; } ;;
    youer)
      read -r id sha < <(get "https://api.mohistmc.com/project/youer/$MC/builds" 2>/dev/null | json "(lambda b: str(b['id'])+' '+b['file_sha256'])(max(d, key=lambda b: b['id']))" 2>/dev/null) || no_build youer
      d=$(server_dir youer)
      get -o "$d/server.jar" "https://api.mohistmc.com/project/youer/$MC/builds/$id/download"; sha_ok "$d/server.jar" "$sha" ;;
    geyser)
      d=$ROOT/servers/geyser; mkdir -p "$d"
      read -r ver build sha < <(get https://download.geysermc.org/v2/projects/geyser/versions/latest/builds/latest \
        | json "d['version']+' '+str(d['build'])+' '+d['downloads']['standalone']['sha256']")
      get -o "$d/Geyser-Standalone.jar" "https://download.geysermc.org/v2/projects/geyser/versions/$ver/builds/$build/downloads/standalone"
      sha_ok "$d/Geyser-Standalone.jar" "$sha"; echo "Geyser $ver build $build"; MC= ;;
    *) echo "unsupported type for download: $t" >&2; exit 1 ;;
  esac
  echo "fetched $t"
done
