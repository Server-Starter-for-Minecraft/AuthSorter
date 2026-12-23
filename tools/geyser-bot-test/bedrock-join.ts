// TEST ONLY: one Bedrock bot joins through Geyser and reports whether it spawned or was kicked.
// Uses a patched bedrock-protocol (patch-bots.ts; offline login, so Geyser runs with validate-bedrock-login: false).
// Usage: bun bedrock-join.ts <port> <gamertag> <xuid> [stay-seconds]
// @ts-expect-error no types
import { createClient } from 'bedrock-protocol';

const [port, gamertag, xuid, stay = '2'] = process.argv.slice(2);

const t0 = performance.now();
const ms = () => Math.round(performance.now() - t0);
let done = false;
const finish = (line: string, code: number) => {
  if (done) return;
  done = true;
  console.log(line);
  try { client.close(); } catch { /* closed */ }
  setTimeout(() => process.exit(code), 300);
};

const client = createClient({
  host: '127.0.0.1', port: Number(port), username: gamertag, offline: true, offlineXuid: xuid,
  version: '1.26.70', raknetBackend: 'jsp-raknet', connectTimeout: 30000, skipPing: true, viewDistance: 4, conLog: null,
});
const reason = (e: unknown) => (e instanceof Error ? e.message : typeof e === 'object' && e ? JSON.stringify(e) : String(e));
client.on('start_game', (p: { player_gamemode?: string }) => console.log(`START_GAME ${ms()} ms`));
client.on('spawn', () => {
  console.log(`RESULT: SPAWNED ${ms()} ms`);
  setTimeout(() => finish(`RESULT: STAYED ${stay}s`, 0), Number(stay) * 1000);
});
client.on('kick', (e: unknown) => finish(`RESULT: KICKED ${reason(e)}`, 0));
client.on('error', (e: unknown) => finish(`RESULT: ERROR ${reason(e)}`, 1));
client.on('close', () => finish('RESULT: CLOSED', 0));
setTimeout(() => finish('RESULT: TIMEOUT', 1), 60000);
