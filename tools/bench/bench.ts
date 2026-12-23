// Benchmark: Geyser + Floodgate as Paper plugins vs AuthSorter (Geyser Standalone + shim + agent), same Paper 26.3.
// Usage: bun tools/bench/bench.ts <floodgate|authsorter> [--counts 1,4,8]
// Env: JAVA_HOME (JDK 25). Needs servers/paper (EULA accepted by the owner), run/bench/dl/{Geyser-Spigot,floodgate-spigot}.jar,
// servers/geyser/Geyser-Standalone.jar, built shim/agent, tools/geyser-bot-test/build/ws-redirect.jar, a skin file.
// Everything binds to 127.0.0.1: server 25571, Geyser (either) 19146 (+NetherNet 19147), shim 30076/30077, fake API 30078.
// Bots have no Xbox account: Geyser runs with validate-bedrock-login=false, and the test agent forces its skin
// uploader on and points it at the local fake Global API, which answers after SKIN_DELAY_MS (default 500 ms).
// servers/paper is restored afterwards (server.properties and any plugin files this run added).
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import type { Subprocess } from 'bun';

const path = process.argv[2] as 'floodgate' | 'authsorter';
if (!['floodgate', 'authsorter'].includes(path)) throw new Error('usage: bun bench.ts <floodgate|authsorter>');
const ci = process.argv.indexOf('--counts');
const counts = ci > 0 ? process.argv[ci + 1].split(',').map(Number) : [1, 4, 8];
const SKIN_DELAY_MS = Number(process.env.SKIN_DELAY_MS ?? 500);
const IDLE_S = Number(process.env.IDLE_S ?? 30);
const MEASURE_S = Number(process.env.MEASURE_S ?? 40);

const ROOT = resolve(import.meta.dir, '..', '..');
const RUN = join(ROOT, 'run');
const SRV = join(ROOT, 'servers', 'paper');
const DL = join(RUN, 'bench', 'dl');
const java = join(process.env.JAVA_HOME ?? '', 'bin', 'java.exe');
const agentJar = join(ROOT, 'agent', 'build', 'authsorter-agent.jar');
const redirect = `-javaagent:${join(ROOT, 'tools', 'geyser-bot-test', 'build', 'ws-redirect.jar')}=ws://127.0.0.1:30078/ws`;
const skinFile = process.env.SKIN_FILE ?? join(RUN, 'tapskin.txt');
const JVM = ['-Dstdout.encoding=UTF-8', '-Dstderr.encoding=UTF-8', '-Duser.language=en', '-Duser.country=US'];
const HEAP = ['-Xms2G', '-Xmx2G'];
const geyserEnv = {
  GEYSER_BEDROCK_ADDRESS: '127.0.0.1', GEYSER_BEDROCK_PORT: '19146', GEYSER_BEDROCK_TRANSPORT: 'both',
  GEYSER_BEDROCK_WEBRTC_PORT: '19147', GEYSER_BEDROCK_SIGNALING_STUN_DISCOVERY: 'false',
  GEYSER_ADVANCED_BEDROCK_VALIDATE_BEDROCK_LOGIN: 'false', GEYSER_ENABLE_METRICS: 'false', GEYSER_NOTIFY_ON_NEW_BEDROCK_UPDATE: 'false',
};

const outDir = join(RUN, 'bench', `${path}-${new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19)}`);
mkdirSync(outDir, { recursive: true });
const log = (...a: unknown[]) => { const l = `[${new Date().toISOString().slice(11, 19)}] ${a.join(' ')}`; console.log(l); appendFileSync(join(outDir, 'bench.log'), `${l}\n`); };

// ---------- processes ----------
type Managed = { proc: Subprocess<'pipe', 'pipe', 'pipe'>; lines: string[]; wait: (re: RegExp, ms: number) => Promise<number> };
function start(label: string, cmd: string[], cwd: string, env: Record<string, string> = {}): Managed {
  const t0 = performance.now();
  const proc = Bun.spawn(cmd, { cwd, env: { ...process.env, ...env }, stdin: 'pipe', stdout: 'pipe', stderr: 'pipe' });
  const lines: string[] = [];
  const pump = async (s: ReadableStream<Uint8Array>) => {
    const dec = new TextDecoder(); let buf = '';
    for await (const c of s) {
      const t = dec.decode(c, { stream: true }); appendFileSync(join(outDir, `${label}.log`), t); buf += t;
      let i: number; while ((i = buf.indexOf('\n')) >= 0) { lines.push(buf.slice(0, i)); buf = buf.slice(i + 1); }
    }
  };
  void pump(proc.stdout); void pump(proc.stderr);
  const wait = async (re: RegExp, ms: number) => {
    const end = Date.now() + ms;
    while (Date.now() < end) { if (lines.some((l) => re.test(l))) return performance.now() - t0; await Bun.sleep(200); }
    throw new Error(`${label}: timeout waiting for ${re}`);
  };
  return { proc, lines, wait };
}
async function stop(m: Managed | undefined, cmd?: string) {
  if (!m) return;
  if (cmd) { m.proc.stdin.write(`${cmd}\n`); m.proc.stdin.flush(); if (await Promise.race([m.proc.exited.then(() => true), Bun.sleep(30000).then(() => false)])) return; }
  m.proc.kill(); await m.proc.exited;
}

// ---------- sampler (sampler.ps1) ----------
type Sample = { t: number; label: string; pid: number; cpu: number; ws: number };
const pidFile = join(outDir, 'pids.txt');
const pids = new Map<string, number[]>();
const samples: Sample[] = [];
const setPids = (label: string, list: number[]) => { pids.set(label, list); writeFileSync(pidFile, [...pids].map(([l, p]) => `${l}=${p.join(',')}`).join('\n')); };
writeFileSync(pidFile, '');
const sampler = Bun.spawn(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(import.meta.dir, 'sampler.ps1'), '-PidFile', pidFile, '-IntervalMs', '1000'], { stdout: 'pipe', stderr: 'ignore' });
void (async () => {
  const dec = new TextDecoder(); let buf = '';
  for await (const c of sampler.stdout) {
    buf += dec.decode(c, { stream: true }); let i: number;
    while ((i = buf.indexOf('\n')) >= 0) { const [t, label, pid, cpu, ws] = buf.slice(0, i).trim().split(','); buf = buf.slice(i + 1); if (ws) samples.push({ t: +t, label, pid: +pid, cpu: +cpu, ws: +ws }); }
  }
})();
/** CPU in % of one core and working set in MB, summed over every sampled process of the path. */
function usage(t0: number, t1: number) {
  const s = samples.filter((x) => x.t >= t0 && x.t <= t1);
  const per: Record<string, { cpuPct: number; wsMB: number }> = {};
  let cpuTotal = 0; let wsTotal = 0;
  for (const label of new Set(s.map((x) => x.label))) {
    const ls = s.filter((x) => x.label === label);
    let cpu = 0; let span = 0;
    for (const pid of new Set(ls.map((x) => x.pid))) {
      const ps = ls.filter((x) => x.pid === pid);
      cpu += ps[ps.length - 1].cpu - ps[0].cpu; span = Math.max(span, (ps[ps.length - 1].t - ps[0].t) / 1000);
    }
    const byT = new Map<number, number>();
    for (const x of ls) byT.set(Math.round(x.t / 1000), (byT.get(Math.round(x.t / 1000)) ?? 0) + x.ws);
    const ws = [...byT.values()].reduce((a, b) => a + b, 0) / byT.size / 2 ** 20;
    per[label] = { cpuPct: +(span ? cpu / span * 100 : 0).toFixed(1), wsMB: Math.round(ws) };
    cpuTotal += per[label].cpuPct; wsTotal += per[label].wsMB;
  }
  return { cpuPct: +cpuTotal.toFixed(1), wsMB: wsTotal, per };
}
const pct = (a: number[], p: number) => (a.length ? Math.round([...a].sort((x, y) => x - y)[Math.min(a.length - 1, Math.floor((a.length - 1) * p))]) : null);

// ---------- servers/paper: temporary changes, always restored ----------
const props = join(SRV, 'server.properties');
const propsBak = readFileSync(props, 'utf8');
const pluginsDir = join(SRV, 'plugins');
const ops = join(SRV, 'ops.json');
const opsBak = existsSync(ops) ? readFileSync(ops, 'utf8') : null;
const pluginsBefore = new Set(existsSync(pluginsDir) ? readdirSync(pluginsDir) : []);
const restore = () => {
  writeFileSync(props, propsBak);
  if (opsBak === null) rmSync(ops, { force: true }); else writeFileSync(ops, opsBak);
  for (const f of readdirSync(pluginsDir)) if (!pluginsBefore.has(f)) rmSync(join(pluginsDir, f), { recursive: true, force: true });
};
let server: Managed | undefined; let shim: Managed | undefined; let geyser: Managed | undefined; let api: Managed | undefined;
const procs: Managed[] = [];
try {
  writeFileSync(props, propsBak.replace(/^server-port=.*$/m, 'server-port=25571').replace(/^online-mode=.*$/m, 'online-mode=true').replace(/^white-list=.*$/m, 'white-list=false'));
  // Bots are ops for the run so that "/list" is allowed; Floodgate-format UUIDs from their XUIDs.
  const uuid = (x: number) => { const h = x.toString(16).padStart(16, '0'); return `00000000-0000-0000-${h.slice(0, 4)}-${h.slice(4)}`; };
  writeFileSync(ops, JSON.stringify(Array.from({ length: 8 }, (_, i) => ({ uuid: uuid(2535400000000101 + i), name: `.bbot${i + 1}`, level: 4, bypassesPlayerLimit: false }))));
  api = start('fake-api', ['python', '-I', join(ROOT, 'tools', 'geyser-bot-test', 'fake-global-api.py'), '30078', skinFile, String(SKIN_DELAY_MS)], RUN);
  await api.wait(/fake Global API/, 10000);
  const serverReady = /Done \(([\d.]+)s\)/;
  if (path === 'floodgate') {
    copyFileSync(join(DL, 'Geyser-Spigot.jar'), join(pluginsDir, 'Geyser-Spigot.jar'));
    copyFileSync(join(DL, 'floodgate-spigot.jar'), join(pluginsDir, 'floodgate-spigot.jar'));
    // Keep Floodgate local: no global account-linking lookups at api.geysermc.org.
    mkdirSync(join(pluginsDir, 'floodgate'), { recursive: true });
    writeFileSync(join(pluginsDir, 'floodgate', 'config.yml'), 'player-link:\n  enable-global-linking: false\n');
    server = start('server', [java, ...JVM, ...HEAP, redirect, '-jar', 'server.jar', '--nogui'], SRV, geyserEnv);
    await server.wait(serverReady, 300000);
    await server.wait(/Started Geyser on/i, 120000);
    setPids('server', [server.proc.pid]);
  } else {
    server = start('server', [java, ...JVM, ...HEAP, `-javaagent:${agentJar}=control=127.0.0.1:30077;secret=${join(RUN, 'authsorter.secret')}`, '-jar', 'server.jar', '--nogui'], SRV);
    await server.wait(serverReady, 300000);
    shim = start('shim', [join(ROOT, 'shim', 'target', 'release', 'authsorter-shim.exe'), '--listen', '127.0.0.1:30076', '--server', '127.0.0.1:25571', '--control', '127.0.0.1:30077',
      '--key', 'key.pem', '--secret', 'authsorter.secret', '--log', join(outDir, 'shim-file.log'), '--status', join(outDir, 'shim-status.json')], RUN);
    const gdir = join(RUN, 'bench', 'geyser'); mkdirSync(gdir, { recursive: true });
    if (!existsSync(join(gdir, 'Geyser-Standalone.jar'))) copyFileSync(join(ROOT, 'servers', 'geyser', 'Geyser-Standalone.jar'), join(gdir, 'Geyser-Standalone.jar'));
    copyFileSync(join(RUN, 'key.pem'), join(gdir, 'key.pem'));
    copyFileSync(join(ROOT, 'servers', 'geyser', 'config.yml'), join(gdir, 'config.yml'));
    geyser = start('geyser', [java, ...JVM, redirect, `-javaagent:${agentJar}=role=geyser;control=127.0.0.1:30077;secret=${join(RUN, 'authsorter.secret')}`, '-jar', 'Geyser-Standalone.jar', '--nogui'], gdir,
      { ...geyserEnv, GEYSER_JAVA_ADDRESS: '127.0.0.1', GEYSER_JAVA_PORT: '30076', GEYSER_JAVA_AUTH_TYPE: 'floodgate' });
    await geyser.wait(serverReady, 120000);
    await geyser.wait(/SKIN_TAP_OK/, 30000);
    setPids('server', [server.proc.pid]); setPids('shim', [shim.proc.pid]); setPids('geyser', [geyser.proc.pid]);
  }
  log(`${path}: ready`);
  await Bun.sleep(15000);
  const i0 = Date.now(); await Bun.sleep(IDLE_S * 1000);
  const results: Record<string, unknown> = { path, skinDelayMs: SKIN_DELAY_MS, idle: usage(i0, Date.now()), loads: [] as unknown[] };
  log('idle', JSON.stringify(results.idle));

  for (const n of counts) {
    const measureStart = Date.now() + 15000 + n * 1500;
    const measureEnd = measureStart + MEASURE_S * 1000;
    const bots = Array.from({ length: n }, (_, i) => i).map(async (i) => {
      await Bun.sleep(i * 1500);
      const out = join(outDir, `n${n}-bot${i + 1}.json`);
      const p = start(`n${n}-bot${i + 1}`, ['bun', join(import.meta.dir, 'bench-bot.ts'), '19146', String(i), String(measureStart), String(measureEnd), out], RUN);
      await p.proc.exited;
      return JSON.parse(readFileSync(out, 'utf8'));
    });
    const res = await Promise.all(bots);
    const firsts = res.map((b) => b.first).filter((x) => x !== null);
    const repeats = res.map((b) => b.repeat).filter((x) => x !== null);
    const rtts = res.flatMap((b) => b.rtts);
    const row = {
      n, joinFirstP50: pct(firsts, 0.5), joinFirstMax: pct(firsts, 1), joinRepeatP50: pct(repeats, 0.5), joinRepeatMax: pct(repeats, 1),
      rttP50: pct(rtts, 0.5), rttP95: pct(rtts, 0.95), rttN: rtts.length, chatTimeouts: res.reduce((a, b) => a + b.chatTimeouts, 0),
      retries: res.reduce((a, b) => a + (b.attempts ?? []).reduce((x: number, y: number) => x + y - 1, 0), 0), failed: res.filter((b) => b.disconnect).map((b) => `${b.name}: ${b.disconnect}`), usage: usage(measureStart, measureEnd),
    };
    (results.loads as unknown[]).push(row);
    log(JSON.stringify(row));
    await Bun.sleep(20000);   // let the server process every leave before the next load
  }
  writeFileSync(join(outDir, 'results.json'), JSON.stringify(results, null, 2));
  log(`done -> ${outDir}`);
} finally {
  await stop(geyser); await stop(shim); await stop(server, 'stop'); await stop(api);
  sampler.kill();
  restore();
  writeFileSync(join(outDir, 'samples.csv'), samples.map((s) => `${s.t},${s.label},${s.pid},${s.cpu},${s.ws}`).join('\n'));
}
process.exit(0);
