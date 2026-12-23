// Local test-only patches for the Bedrock bot (node_modules). Re-run after every `bun install`.
//
// 1) jsp-raknet: teach it (bedrock-protocol's pure-JS RakNet) RakNet protocol 11.
// Geyser 2.12 (CloudburstMC netty-raknet) only accepts protocol 11 and runs in cookie mode:
//   OpenConnectionReply1  = id, magic, guid, security(bool), [cookie(int) if security], mtu(short)
//   OpenConnectionRequest2 = id, magic, [cookie(int), clientWroteChallenge(bool) if security], address, mtu, guid
// jsp-raknet 3.x sends protocol 10 and ignores the cookie, so the handshake never completes.
//
// 2) bedrock-protocol encryption: it decrypts via a crypto *stream* and assumes one "data" event per write.
//    Under Bun the stream may merge/split writes, so checksums are computed over the wrong bytes
//    ("Checksum mismatch"). Use synchronous update() per packet instead (same AES-GCM keystream).
import { join } from 'node:path';
const ROOT = import.meta.dir;

const modules = join(ROOT, 'node_modules');
const dir = join(modules, 'jsp-raknet', 'js');

async function patch(file: string, edits: [string, string][]) {
  const path = file.startsWith('/') ? join(modules, file) : join(dir, file);
  let src = await Bun.file(path).text();
  for (const [from, to] of edits) {
    if (src.includes(to)) continue;
    if (!src.includes(from)) throw new Error(`${file}: pattern not found: ${from}`);
    src = src.replace(from, to);
  }
  await Bun.write(path, src);
}

await patch('Client.js', [
  // 512 KiB overflows during Geyser's chunk bursts on loopback.
  ["recvBufferSize: 1024 * 256 * 2,", 'recvBufferSize: 8 * 1024 * 1024,'],
  ['const RAKNET_PROTOCOL = 10;', 'const RAKNET_PROTOCOL = 11;'],
  ['        packet.serverAddress = this.address;\n        // debug',
    '        packet.serverAddress = this.address;\n        packet.cookie = decodedPacket.security ? decodedPacket.cookie : undefined;\n        // debug'],
]);
// Receive windows of 256 overflow during Geyser's chunk bursts; out-of-window packets were dropped *after*
// their datagram was ACKed, so they were lost for good (=> encryption checksum mismatch).
// Widen the windows and leave out-of-window datagrams un-ACKed so the server resends them.
await patch('Connection.js', [
  ['this.receiveWindow = new SlidingReceiveWindow(256);', 'this.receiveWindow = new SlidingReceiveWindow(8192);'],
  ['this.reliableReceiveWindow = new SlidingOrderedWindow(256);', 'this.reliableReceiveWindow = new SlidingOrderedWindow(8192);'],
  ['        // this.inLog(\'Reading datagram\', buffer, dataPacket)\n        this.ackQueue.push(dataPacket.sequenceNumber);',
    '        // this.inLog(\'Reading datagram\', buffer, dataPacket)\n        if (dataPacket.sequenceNumber > this.receiveWindow.windowEnd) return; // not ACKed: peer resends\n        this.ackQueue.push(dataPacket.sequenceNumber);'],
  // ReliableOrdered (3) / ReliableOrderedWithAck (7) must be delivered by orderIndex per channel, not by
  // messageIndex. CloudburstMC can send orderIndex N+1 before N; jsp-raknet left this as a TODO.
  ['        this.reliableReceiveWindow = new SlidingOrderedWindow(8192);',
    '        this.reliableReceiveWindow = new SlidingOrderedWindow(8192);\n        this.orderQueues = new Map();\n        this.nextOrderIndex = new Map();'],
  ['    async handlePacket(packet) {\n        if (packet.split) {\n            this.inLog(\'reading split\');\n            this.handleSplit(packet);\n            return;\n        }',
    '    handleOrdered(packet) {\n        const ch = packet.orderChannel;\n        let next = this.nextOrderIndex.get(ch) ?? 0;\n        if (packet.orderIndex < next) return;\n        let q = this.orderQueues.get(ch);\n        if (!q) this.orderQueues.set(ch, q = new Map());\n        q.set(packet.orderIndex, packet);\n        while (q.has(next)) {\n            const pk = q.get(next);\n            q.delete(next);\n            next++;\n            this.nextOrderIndex.set(ch, next);\n            pk._ordered = true;\n            this.handlePacket(pk);\n        }\n    }\n    async handlePacket(packet) {\n        if (packet.split) {\n            this.inLog(\'reading split\');\n            this.handleSplit(packet);\n            return;\n        }\n        if ((packet.reliability === 3 || packet.reliability === 7) && !packet._ordered) {\n            this.handleOrdered(packet);\n            return;\n        }'],
  // update() handled only 4 datagrams per 10 ms tick (~300/s): chunk bursts queued up inside the bot and
  // inflated every latency. Handle everything that arrived.
  ['            const messages = this.recvQueue.splice(0, 4);', '            const messages = this.recvQueue.splice(0);'],
  // ...and handle each datagram the moment it arrives instead of on the next tick (10-15 ms later).
  ['    recieve(buffer) {\n        this.recvQueue.push(buffer);', '    recieve(buffer) {\n        this.receiveOnline(buffer);'],
  // The datagram window waited for every sequence number, but CloudburstMC resends lost data under a NEW
  // sequence number, so one lost datagram stalled delivery forever. Datagram numbers are only for ACK/NACK:
  // dedupe them, NACK holes once, and deliver at once. Reliable packets are deduped by messageIndex;
  // ordering is done by orderIndex in handleOrdered (as the protocol requires), with no window limit.
  [`    handleDatagram(buffer) {
        const dataPacket = DataPacket_1.DataPacket.from(buffer);`, `    handleDatagram(buffer) {
        const dataPacket = DataPacket_1.DataPacket.from(buffer);
        const seq = dataPacket.sequenceNumber;
        this.ackQueue.push(seq);
        this.seenSeq ??= new Set();
        this.highestSeq ??= -1;
        if (this.seenSeq.has(seq)) return;
        this.seenSeq.add(seq);
        for (let s = this.highestSeq + 1; s < seq && seq - s < 1024; s++) if (!this.seenSeq.has(s)) this.nackQueue.add(s);
        this.nackQueue.delete(seq);
        if (seq > this.highestSeq) this.highestSeq = seq;
        if (this.seenSeq.size > 60000) for (const s of this.seenSeq) if (s < this.highestSeq - 30000) this.seenSeq.delete(s);
        for (const packet of dataPacket.packets) this.recievePacket(packet);
    }
    handleDatagramOld(buffer) {
        const dataPacket = DataPacket_1.DataPacket.from(buffer);`],
  [`    recievePacket(packet) {
        // this.inLog('-> Encapsulated', packet, packet.isReliable())
        if (packet.isReliable()) {`, `    recievePacket(packet) {
        if (packet.isReliable()) {
            this.seenMsg ??= new Set();
            this.highestMsg ??= -1;
            const mi = packet.messageIndex;
            if (this.seenMsg.has(mi) || mi < this.highestMsg - 30000) return;
            this.seenMsg.add(mi);
            if (mi > this.highestMsg) this.highestMsg = mi;
            if (this.seenMsg.size > 60000) for (const m of this.seenMsg) if (m < this.highestMsg - 30000) this.seenMsg.delete(m);
        }
        this.handlePacket(packet);
    }
    recievePacketOld(packet) {
        // this.inLog('-> Encapsulated', packet, packet.isReliable())
        if (packet.isReliable()) {`],
  // Diagnostics only (a counter and one log line per 5 s): datagram holes (= loss seen by the bot),
  // duplicate datagrams and duplicate reliable messages (= resends by Geyser).
  [`        this.seenSeq ??= new Set();
        this.highestSeq ??= -1;
        if (this.seenSeq.has(seq)) return;`, `        this.seenSeq ??= new Set();
        this.highestSeq ??= -1;
        if (!this.st) {
            this.st = { dgrams: 0, holes: 0, dupDgrams: 0, dupMsgs: 0 };
            const t = setInterval(() => console.log('RAKSTAT ' + JSON.stringify(this.st)), 5000);
            t.unref?.();
        }
        this.st.dgrams++;
        if (this.seenSeq.has(seq)) { this.st.dupDgrams++; return; }
        for (let s = this.highestSeq + 1; s < seq && seq - s < 1024; s++) if (!this.seenSeq.has(s)) this.st.holes++;`],
  ['            if (this.seenMsg.has(mi) || mi < this.highestMsg - 30000) return;',
    '            if (this.seenMsg.has(mi) || mi < this.highestMsg - 30000) { if (this.st) this.st.dupMsgs++; return; }'],
  ['            encapsulated.buffer = Buffer.concat(bufs);',
    '            encapsulated.buffer = Buffer.concat(bufs);\n            encapsulated.reliability = packet.reliability;\n            encapsulated.orderIndex = packet.orderIndex;\n            encapsulated.orderChannel = packet.orderChannel;'],
]);
await patch('protocol/OpenConnectionReply1.js', [
  ['        this.readByte(); // Secure\n        this.mtuSize = this.readShort();',
    '        this.security = this.readByte() !== 0; // Secure\n        if (this.security) this.cookie = this.readInt();\n        this.mtuSize = this.readShort();'],
]);
await patch('protocol/OpenConnectionRequest2.js', [
  ['        this.writeMagic();\n        this.writeAddress(this.serverAddress);',
    '        this.writeMagic();\n        if (this.cookie !== undefined) { this.writeInt(this.cookie); this.writeByte(0); }\n        this.writeAddress(this.serverAddress);'],
]);
await patch('/bedrock-protocol/src/transforms/encryption.js', [
  ['    client.cipher.write(packet)', '    client.onEncryptedPacket(client.cipher.update(packet))'],
  ['  client.cipher.on(\'data\', client.onEncryptedPacket)', '  // patched: cipher.update() is called directly'],
  ['  client.decipher.on(\'data\', verify)', '  // patched: decipher.update() is called directly'],
  ['    client.decipher.write(blob)', '    verify(client.decipher.update(blob))'],
]);
// 3) Offline sessions always send XUID 0; Geyser treats equal XUIDs as the same player and kicks
//    ("<name> is already logged in!"). Let the bot pass a distinct fake XUID.
await patch('/bedrock-protocol/src/client/auth.js', [
  ['    uuid: uuidFrom(options.username), // random\n    xuid: 0', '    uuid: uuidFrom(options.username), // random\n    xuid: options.offlineXuid ?? 0'],
]);
// 4) Encrypted packets were queued until the next RakNet tick (~10-15 ms) before going out; send at once.
await patch('/bedrock-protocol/src/connection.js', [
  ['    this.sendMCPE(packet)\n  }', '    this.sendMCPE(packet, true)\n  }'],
]);
console.log('[patch] jsp-raknet: RakNet 11, cookies, receive path, ordering; bedrock-protocol: sync AES-GCM, XUID, immediate send');
