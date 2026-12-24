# AuthSorter

[![bot-tests](https://github.com/Server-Starter-for-Minecraft/AuthSorter/actions/workflows/bot-tests.yml/badge.svg)](https://github.com/Server-Starter-for-Minecraft/AuthSorter/actions/workflows/bot-tests.yml)

統合版（Bedrock）のプレイヤーを、[Geyser Standalone](https://geysermc.org/wiki/geyser/setup/?platform=standalone) 経由で、
**オンラインモードのまま任意の種別の Java 版サーバー**に参加させます。プレイヤーに Java アカウントは要らず、
サーバーにプラグインや Mod を入れる必要もありません。

[English](README.en.md)

## 既存の方法との違い

| 方法 | Java アカウント不要 | オンラインモード | Vanilla | Paper / Spigot | Fabric | Forge | NeoForge | ハイブリッド（Mohist, Youer） |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Geyser + Floodgate（プラグイン/Mod） | ✅ | ✅ | ❌ | ✅ | ✅ | ❌ | ✅ | ⚠️ |
| Geyser `auth-type: online` | ❌ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Geyser `auth-type: offline` | ✅ | ❌ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| **AuthSorter** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |

⚠️ そのハイブリッドで Floodgate の Spigot プラグインが動く場合のみ。

## 仕組み

```mermaid
flowchart LR
  BE[統合版クライアント] -->|UDP| G["Geyser Standalone<br/>auth-type: floodgate<br/>+ agent（skin tap）"]
  G -->|Floodgate データ| S["authsorter-shim<br/>(127.0.0.1)"]
  S -->|オンラインモードのログイン| J["Java サーバー（任意の種別）<br/>+ agent（-javaagent）"]
  JE[Java 版クライアント] --> J
  J -->|Java 版プレイヤー| M[Mojang セッションサーバー]
  J -.->|統合版ログインの確認| S
  G -.->|スキンのアップロード結果| S
```

- 統合版プレイヤーは `.<gamertag>` という名前で、Floodgate と同じ形式の UUID（`00000000-0000-0000-` + XUID の 16 進）で参加します。
  `[A-Za-z0-9_]` 以外の文字は削除し、XUID 由来の 16 進 4 桁を付けます（例: `マイクラ太郎` → `.BE_d98a`）。
- 初回参加では、Geyser のスキンアップロードが終わるまで shim がログインを待たせるので（通常 1 秒未満、最大 5 秒）、最初からスキンが付きます。
- 統合版プレイヤーから見たほかのプレイヤーのスキンも、Geyser が取得し終えてから表示させます（待つのは最大 1.5 秒）。
- Java 版プレイヤーは従来どおり Mojang が確認します。

## 必要なもの

- `online-mode=true` の Minecraft Java 版 **26.3** サーバー。
- **JDK 25 以降**（agent 用。26.x のサーバー自体が Java 25 を必要とします）。
- `auth-type: floodgate` の **Geyser Standalone 2.12.2** 以降。`validate-bedrock-login: true`（既定値）のままにしてください。
  false にすると誰でも任意の gamertag で入れるうえ、Geyser がスキンをアップロードしなくなります。
- shim のビルドに Rust（stable）。

## ビルド

```sh
cd shim && cargo build --release          # shim/target/release/authsorter-shim(.exe)
JAVA_HOME=<JDK 25> bash agent/build.sh     # agent/build/authsorter-agent.jar
```

Windows では `.\scripts\build-all.ps1` で両方ビルドできます。

## 使い方

1. **shim を起動します。** 初回起動時に `key.pem`（Floodgate 鍵）と `authsorter.secret` を作ります。どちらも秘密にしてください。
   ```sh
   authsorter-shim --listen 127.0.0.1:30066 --server 127.0.0.1:25565 --control 127.0.0.1:30067 \
     --key key.pem --secret authsorter.secret --log shim.log --status shim-status.json
   ```
2. **Java サーバーを agent 付きで起動します**（Forge/NeoForge では `@user_jvm_args.txt` の前に書きます）。
   ```sh
   java "-javaagent:/path/authsorter-agent.jar=control=127.0.0.1:30067;secret=/path/authsorter.secret" -jar server.jar nogui
   ```
3. **Geyser Standalone を agent 付きで起動します。** `config.yml` で `java.address: 127.0.0.1`、`java.port: 30066`、
   `java.auth-type: floodgate`、`advanced.floodgate-key-file: key.pem` とし、shim の `key.pem` を Geyser のフォルダへコピーします。
   ```sh
   java "-javaagent:/path/authsorter-agent.jar=role=geyser;control=127.0.0.1:30067;secret=/path/authsorter.secret" -jar Geyser-Standalone.jar --nogui
   ```
4. 統合版プレイヤーは Geyser のアドレスとポートへ接続します。

**許可リスト:** `whitelist add .名前` は Mojang に問い合わせるので統合版プレイヤーには使えません。`whitelist.json` に Floodgate 形式の
UUID で書いて `whitelist reload` してください:
`{"uuid": "00000000-0000-0000-0009-01eed05d1001", "name": ".BE_d98a"}`。

## 組み込む側が拾える状態

初回参加でのスキンは Geyser への 1 か所のフックに依存します。Geyser 側の agent がフックの成否を報告し、shim は成功したときだけスキンを待ちます。
失敗していても参加はでき、スキンは既定のものになります。

| code | 意味 |
|---|---|
| `TAP_OK` | フック成功。スキンを待つ |
| `TAP_NOT_FOUND` | 起動から 60 秒以内に Geyser のスキンアップロード処理が読み込まれなかった（Geyser の変更、または floodgate モードでない） |
| `TAP_ERROR` | 見つかったがフックできなかった |
| `TAP_UNKNOWN` | まだ報告がない（Geyser に agent がない、shim の再起動直後など） |

- ログ（shim の `--log`、Geyser の `logs/authsorter-agent.log`）: `SKIN_TAP_OK ...` / `SKIN_TAP_FAILED code=<code> ...`
- 状態ファイル（shim の `--status`）。変わるたびに書き換え:
  `{"skin_tap": {"state": "hooked|failed|unknown", "code": "TAP_...", "detail": "...", "updated": "..."}}`

## 性能

同じ Paper 26.3 サーバーで、「Geyser と Floodgate をどちらもプラグインで入れた構成」と比べた結果です（統合版プレイヤー 1 / 4 / 8 人）。

| 項目 | Geyser + Floodgate プラグイン | AuthSorter |
|---|---|---|
| 初回参加（秒） | 2.9–3.8 / 1.8 / 1.8 | 2.5–2.7 / 1.8 / 1.8 |
| 再参加（秒） | 1.7 / 1.7 / 1.7 | 1.7 / 1.7 / 1.7 |
| コマンド往復 中央値（ms） | 10–11 / 8–9 / 8–20 | 9–10 / 9–10 / 10 |
| コマンド往復 95% 値（ms） | 14–15 / 13 / 13–31 | 13–15 / 14–15 / 15 |
| CPU（1 コア = 100%） | 6 / 7–11 / 13–14% | 6–7 / 7–8 / 8% |
| メモリ合計（GB） | 2.4 / 2.4 / 2.5 | 2.7 / 2.8 / 2.8 |

参加時間に差は見られず、遅延も同程度です。メモリは、Geyser を別プロセスで動かす分、約 0.3 GB 増えます（shim は 10 MB 未満）。

<sub>1 台の Windows PC 上でボットを使い、各構成 2 回測定（AuthSorter の 8 人のみ 1 回）。範囲は 2 回の値です。サーバーのヒープは 2 GB 固定、CPU とメモリは関係する全プロセスの合計。
ボットは Xbox アカウントを持たないため、スキンのアップロードは 0.5 秒で応答する模擬サーバーで代用しています。
コマンド往復は `/list` を送ってからサーバーの応答が届くまでの時間です。プラグイン構成では、一覧の代わりにサーバーからの拒否（Chat disabled in client options）が返るため、応答の中身が異なり、厳密な比較ではありません。8 人の測定では、どちらの構成でも毎回 1 体が接続タイムアウトで参加できませんでした。</sub>

## 制限

- 対応は Minecraft Java 26.3 のみ。shim のログイン処理はバージョンに依存します。
- 初回参加でのスキンは Geyser の内部 1 か所（`FloodgateSkinUploader$1.onMessage`）に依存します。更新で壊れた場合は `SKIN_TAP_FAILED` が出て、
  スキンは既定のものになります。CI が最新の Geyser と、その Geyser が対応する Minecraft バージョンのサーバーで毎日確認します。
- ほかのプレイヤーのスキンを先に取得する処理も Geyser の内部（`JavaPlayerInfoUpdateTranslator` と `SkinProvider`）に依存します。
  壊れた場合は Geyser のログに `SKIN_PRELOAD_FAILED` が出て、統合版プレイヤーが再接続するまで既定のスキンに見えることがあります。
- サーバーからは統合版プレイヤー全員が `127.0.0.1` に見えるため、IP BAN や IP ごとの制限は効きません。
- 統合版プレイヤーにはチャット署名の鍵がありません。`enforce-secure-profile=true` では参加はできますがチャットできません。
- `key.pem` と `authsorter.secret` を持つ人は任意の統合版プレイヤーとして参加できます。秘密にし、ポートは 127.0.0.1 のままにしてください。
- 実機での確認は Vanilla と Forge のみ。ASCII 以外の gamertag、許可リスト、多数の同時接続、切れた接続の後始末は今のところボットでのみ確認しています。
