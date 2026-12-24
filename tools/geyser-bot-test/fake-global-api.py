"""TEST ONLY: a tiny stand-in for Geyser's Global API skin websocket (stdlib only, 127.0.0.1).

Answers every skin upload with SKIN_UPLOADED (event_id 3) after a delay, as api.geysermc.org does,
using a real Mojang-signed textures property from a file ("value signature" on one line).
The XUID is read from the uploaded login data (chain_data JWTs or token). XUIDs listed in
FAIL_XUIDS get success=false. "xuid=file" arguments give single players another skin.

Usage: python -I fake-global-api.py <port> <skin-file> [delay-ms] [fail-xuid,...] [xuid=skin-file ...]
"""
import base64
import hashlib
import json
import re
import socket
import struct
import sys
import threading
import time

port = int(sys.argv[1])


def read_skin(path):
    value, signature = open(path, encoding="utf-8").read().split()
    return {"signature": signature, "value": value}


default_skin = read_skin(sys.argv[2])
skins = {x: read_skin(f) for x, f in (a.split("=", 1) for a in sys.argv[5:])}
delay = int(sys.argv[3]) / 1000 if len(sys.argv) > 3 else 0.6
fail = set(sys.argv[4].split(",")) if len(sys.argv) > 4 and sys.argv[4] else set()


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, flush=True)


def recv_exact(conn, n):
    buf = b""
    while len(buf) < n:
        chunk = conn.recv(n - len(buf))
        if not chunk:
            raise ConnectionError("closed")
        buf += chunk
    return buf


def read_frame(conn):
    b1, b2 = recv_exact(conn, 2)
    op, masked, n = b1 & 0x0F, b2 & 0x80, b2 & 0x7F
    if n == 126:
        n = struct.unpack(">H", recv_exact(conn, 2))[0]
    elif n == 127:
        n = struct.unpack(">Q", recv_exact(conn, 8))[0]
    mask = recv_exact(conn, 4) if masked else b"\0\0\0\0"
    data = bytes(c ^ mask[i % 4] for i, c in enumerate(recv_exact(conn, n)))
    return op, data


def send_frame(conn, op, data):
    n = len(data)
    head = bytes([0x80 | op])
    if n < 126:
        head += bytes([n])
    elif n < 65536:
        head += bytes([126]) + struct.pack(">H", n)
    else:
        head += bytes([127]) + struct.pack(">Q", n)
    conn.sendall(head + data)


def jwt_payload(jwt):
    part = jwt.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(part + "=" * (-len(part) % 4)))


def xuid_of(upload):
    for jwt in upload.get("chain_data") or []:
        try:
            x = (jwt_payload(jwt).get("extraData") or {}).get("XUID")
            if x:
                return str(x)
        except Exception:
            pass
    tok = upload.get("token")
    if tok:
        try:
            p = jwt_payload(tok)
            return str(p.get("xid") or p.get("XUID") or (p.get("extraData") or {}).get("XUID"))
        except Exception:
            pass
    return None


def handle(conn):
    req = b""
    while b"\r\n\r\n" not in req:
        req += conn.recv(4096)
    key = re.search(rb"Sec-WebSocket-Key: *(\S+)", req, re.I).group(1)
    accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
    conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                 b"Sec-WebSocket-Accept: " + accept + b"\r\n\r\n")
    send_frame(conn, 1, json.dumps({"event_id": 0, "id": 1, "verify_code": "test", "allow_subscribers": False}).encode())
    log("Geyser connected")
    while True:
        op, data = read_frame(conn)
        if op == 8:
            return
        if op == 9:
            send_frame(conn, 10, data)
            continue
        if op != 1:
            continue
        upload = json.loads(data)
        xuid = xuid_of(upload)
        log(f"upload for xuid {xuid} ({'chain_data' if 'chain_data' in upload else 'token'})")

        def answer(x=xuid):
            time.sleep(delay)
            if x in fail:
                msg = {"event_id": 3, "xuid": x, "success": False}
            else:
                msg = {"event_id": 3, "xuid": x, "success": True,
                       "data": {"hash": "test", "is_steve": False, "texture_id": "test",
                                **skins.get(x, default_skin)}}
            send_frame(conn, 1, json.dumps(msg).encode())
            log(f"answered xuid {x} success={x not in fail}")

        threading.Thread(target=answer, daemon=True).start()


srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", port))
srv.listen()
log(f"fake Global API on ws://127.0.0.1:{port}/ws")
while True:
    c, _ = srv.accept()
    def run(conn=c):
        try:
            handle(conn)
        except Exception as e:
            log(f"connection ended: {e}")
    threading.Thread(target=run, daemon=True).start()
