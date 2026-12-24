# AuthSorter

[![bot-tests](https://github.com/Server-Starter-for-Minecraft/AuthSorter/actions/workflows/bot-tests.yml/badge.svg)](https://github.com/Server-Starter-for-Minecraft/AuthSorter/actions/workflows/bot-tests.yml)

Let Bedrock Edition players join an **online-mode Java Edition server of any type** through
[Geyser Standalone](https://geysermc.org/wiki/geyser/setup/?platform=standalone), without a Java account and
without any plugin or mod on the server.

[日本語（メイン）](README.md)

## How it differs from existing setups

| Setup | No Java account needed | Online mode | Vanilla | Paper / Spigot | Fabric | Forge | NeoForge | Hybrids (Mohist, Youer) |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Geyser + Floodgate plugin/mod | ✅ | ✅ | ❌ | ✅ | ✅ | ❌ | ✅ | ⚠️ |
| Geyser, `auth-type: online` | ❌ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Geyser, `auth-type: offline` | ✅ | ❌ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| **AuthSorter** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |

⚠️ Only if the hybrid can run Floodgate's Spigot plugin.

## How it works

```mermaid
flowchart LR
  BE[Bedrock client] -->|UDP| G["Geyser Standalone<br/>auth-type: floodgate<br/>+ agent (skin tap)"]
  G -->|Floodgate data| S["authsorter-shim<br/>(127.0.0.1)"]
  S -->|online-mode login| J["Java server, any type<br/>+ agent (-javaagent)"]
  JE[Java client] --> J
  J -->|Java players| M[Mojang session server]
  J -.->|checks Bedrock logins| S
  G -.->|skin upload result| S
```

- Bedrock players join as `.<gamertag>` with Floodgate's UUID format (`00000000-0000-0000-` + XUID in hex).
  Characters outside `[A-Za-z0-9_]` are dropped and a 4-hex suffix from the XUID is added, e.g. `マイクラ太郎` → `.BE_d98a`.
- On the first join, the shim holds the login until Geyser's skin upload is done (usually under 1 s, at most 5 s),
  so the player has their skin right away.
- Bedrock players also see other players' skins right away: Geyser gets the skin before it shows the player (waits at most 1.5 s).
- Java players are checked by Mojang exactly as before.

## Requirements

- A Minecraft Java Edition **26.3** server with `online-mode=true`.
- **JDK 25 or later** (for the agent; 26.x servers already need Java 25).
- **Geyser Standalone 2.12.2** or later with `auth-type: floodgate`. Keep `validate-bedrock-login: true` (the default):
  turning it off lets anyone join under any gamertag, and Geyser then stops uploading skins.
- Rust (stable) to build the shim.

## Build

```sh
cd shim && cargo build --release          # shim/target/release/authsorter-shim(.exe)
JAVA_HOME=<JDK 25> bash agent/build.sh     # agent/build/authsorter-agent.jar
```

On Windows, `.\scripts\build-all.ps1` does both.

## Usage

1. **Start the shim.** On first start it creates `key.pem` (the Floodgate key) and `authsorter.secret`. Keep both private.
   ```sh
   authsorter-shim --listen 127.0.0.1:30066 --server 127.0.0.1:25565 --control 127.0.0.1:30067 \
     --key key.pem --secret authsorter.secret --log shim.log --status shim-status.json
   ```
2. **Start the Java server with the agent** (for Forge/NeoForge, put it before `@user_jvm_args.txt`):
   ```sh
   java "-javaagent:/path/authsorter-agent.jar=control=127.0.0.1:30067;secret=/path/authsorter.secret" -jar server.jar nogui
   ```
3. **Start Geyser Standalone with the agent.** In `config.yml`, set `java.address: 127.0.0.1`, `java.port: 30066`,
   `java.auth-type: floodgate` and `advanced.floodgate-key-file: key.pem`, and copy the shim's `key.pem` next to Geyser.
   ```sh
   java "-javaagent:/path/authsorter-agent.jar=role=geyser;control=127.0.0.1:30067;secret=/path/authsorter.secret" -jar Geyser-Standalone.jar --nogui
   ```
4. Bedrock players connect to Geyser's address and port.

**Whitelist:** `whitelist add .Name` does not work for Bedrock players, because it asks Mojang. Add them to `whitelist.json`
with their Floodgate UUID and run `whitelist reload`:
`{"uuid": "00000000-0000-0000-0009-01eed05d1001", "name": ".BE_d98a"}`.

## Status signals for integrators

Skins on the first join rely on one hook into Geyser. The agent in Geyser reports whether the hook worked, and the
shim waits for skins only if it did. Otherwise players still join, with a default skin.

| Code | Meaning |
|---|---|
| `TAP_OK` | hooked; skins are waited for |
| `TAP_NOT_FOUND` | Geyser's skin-upload handler did not load within 60 s (a changed Geyser, or not in floodgate mode) |
| `TAP_ERROR` | the handler was found but could not be hooked |
| `TAP_UNKNOWN` | no report yet (no agent in Geyser, or the shim just restarted) |

- Log lines (shim `--log`, Geyser's `logs/authsorter-agent.log`): `SKIN_TAP_OK ...` / `SKIN_TAP_FAILED code=<code> ...`.
- Status file (shim `--status`), rewritten on every change:
  `{"skin_tap": {"state": "hooked|failed|unknown", "code": "TAP_...", "detail": "...", "updated": "..."}}`.

## Performance

Compared with Geyser and Floodgate both installed as plugins, on the same Paper 26.3 server (1 / 4 / 8 Bedrock players):

| | Geyser + Floodgate plugins | AuthSorter |
|---|---|---|
| First join (s) | 2.9–3.8 / 1.8 / 1.8 | 2.5–2.7 / 1.8 / 1.8 |
| Rejoin (s) | 1.7 / 1.7 / 1.7 | 1.7 / 1.7 / 1.7 |
| Command round trip, median (ms) | 10–11 / 8–9 / 8–20 | 9–10 / 9–10 / 10 |
| Command round trip, 95th percentile (ms) | 14–15 / 13 / 13–31 | 13–15 / 14–15 / 15 |
| CPU (one core = 100%) | 6 / 7–11 / 13–14% | 6–7 / 7–8 / 8% |
| Total memory (GB) | 2.4 / 2.4 / 2.5 | 2.7 / 2.8 / 2.8 |

Join time shows no difference, and latency is similar. Memory is about 0.3 GB higher, because Geyser runs as its own process (the shim uses under 10 MB).

<sub>Bots on one Windows PC, two runs per setup (one run for AuthSorter with 8 players); ranges are the two runs. The server heap is fixed at 2 GB; CPU and memory are totals over all processes involved.
Bots have no Xbox account, so a mock server that answers after 0.5 s stands in for the skin upload.
The command round trip is the time from sending `/list` to the server's reply. With the plugins, the server replies with a refusal (Chat disabled in client options) instead of the list, so the replies differ and this is not a strict comparison. With 8 players, one bot timed out while connecting in every run of both setups.</sub>

## Limits

- Supports Minecraft Java 26.3 only. The shim's login handling is version-specific.
- Skins on the first join depend on one Geyser internal (`FloodgateSkinUploader$1.onMessage`). If an update breaks it,
  you see `SKIN_TAP_FAILED` and players join with a default skin. The CI checks this every day against the latest Geyser and servers of the Minecraft version that Geyser supports.
- Getting other players' skins first also depends on Geyser internals (`JavaPlayerInfoUpdateTranslator` and `SkinProvider`).
  If an update breaks it, Geyser's log shows `SKIN_PRELOAD_FAILED`, and Bedrock players may see a default skin until they reconnect.
- The server sees every Bedrock player as `127.0.0.1`, so IP bans and per-IP limits do not work for them.
- Bedrock players have no chat signing key. With `enforce-secure-profile=true` they can join but not chat.
- `key.pem` and `authsorter.secret` let their holder join as any Bedrock player. Keep them private, and keep the ports on 127.0.0.1.
- Real devices have been tested on Vanilla and Forge only. Non-ASCII gamertags, the whitelist, many concurrent
  players and dropped connections have so far been tested with bots only.
