// Benchmark bot: one Bedrock client (bedrock-protocol from tools/geyser-bot-test, offline login) that
//   1. joins (connect -> spawn = "first join"), sends "/list" every 2 s inside the measuring window (RTT),
//   2. leaves at the end of the window, waits 3 s and joins again (connect -> spawn = "repeat join").
// Usage: bun bench-bot.ts <port> <index> <measureStartMs> <measureEndMs> <out.json>
import { createRequire } from 'node:module';
import { join } from 'node:path';

const [port, idx, mStart, mEnd, out] = process.argv.slice(2);
const require = createRequire(join(import.meta.dir, '..', 'geyser-bot-test', 'package.json'));
const { createClient } = require('bedrock-protocol');
const index = Number(idx);
const measureStart = Number(mStart);
const measureEnd = Number(mEnd);
const now = () => performance.now();

const res = { name: `bbot${index + 1}`, first: null as number | null, repeat: null as number | null, rtts: [] as number[], chatTimeouts: 0, disconnect: null as string | null };
const reason = (e: unknown) => (e instanceof Error ? e.message : typeof e === 'object' && e ? JSON.stringify(e) : String(e));

/** One connection attempt; connect -> spawn in ms, or null. */
function attempt(): Promise<{ client: any; ms: number | null; why?: string }> {
  return new Promise((resolve) => {
    const t0 = now();
    const client = createClient({
      host: '127.0.0.1', port: Number(port), username: res.name, offline: true, offlineXuid: String(2535400000000101 + index),
      version: '1.26.70', raknetBackend: 'jsp-raknet', connectTimeout: 30000, skipPing: true, viewDistance: 6, conLog: null,
    });
    let done = false;
    const finish = (ms: number | null, why?: string) => {
      if (done) return; done = true;
      if (ms === null) { try { client.close(); } catch { /* closed */ } }
      resolve({ client, ms, why });
    };
    client.on('spawn', () => finish(now() - t0));
    client.on('kick', (e: unknown) => finish(null, `kick ${reason(e)}`));
    client.on('error', (e: unknown) => finish(null, `error ${reason(e)}`));
    setTimeout(() => finish(null, 'spawn timeout'), 60000);
  });
}

/**
 * Join with up to 4 attempts, 2 s apart : Geyser throttles new RakNet connections from
 * one address, and a rejoin can come before the server has processed the previous leave ("already logged in").
 * The time is that of the successful attempt; `attempts` records how many were needed.
 */
const attempts: number[] = [];
async function join1() {
  for (let i = 1; i <= 4; i++) {
    const r = await attempt();
    if (r.ms !== null) { attempts.push(i); return r; }
    if (i === 4) { res.disconnect ??= r.why ?? 'failed'; attempts.push(i); return r; }
    await Bun.sleep(2000);
  }
  throw new Error('unreachable');
}

const a = await join1();
res.first = a.ms;
if (a.ms !== null) {
  let sentAt = -1;
  a.client.on('text', (p: { message?: string; parameters?: string[] }) => {
    if (sentAt < 0) return;
    // The server's answer to the command: the /list result, or (Floodgate path on Paper) "Chat disabled in client options".
    if (/players online|commands\.list|Chat disabled/i.test(`${p.message ?? ''} ${(p.parameters ?? []).join(' ')}`)) {
      res.rtts.push(now() - sentAt);
      sentAt = -1;
    }
  });
  while (Date.now() < measureEnd) {
    if (Date.now() >= measureStart) {
      if (sentAt >= 0 && now() - sentAt > 5000) { res.chatTimeouts++; sentAt = -1; }
      if (sentAt < 0) {
        sentAt = now();
        a.client.write('command_request', {
          command: '/list', origin: { type: 'player', uuid: a.client.profile?.uuid ?? '00000000-0000-0000-0000-000000000000', request_id: '', player_entity_id: 0n },
          internal: false, version: 'latest',
        });
      }
    }
    await Bun.sleep(2000);
  }
  try { a.client.disconnect(); } catch { /* closed */ }
  await Bun.sleep(5000 + index * 300);
  const b = await join1();
  res.repeat = b.ms;
  await Bun.sleep(1500);
  try { b.client.disconnect(); } catch { /* closed */ }
}
await Bun.write(out, JSON.stringify({ ...res, attempts }));
process.exit(0);
