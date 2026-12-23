"""Summarises run/results/split-<type>.txt files written by split-test.sh (WL=1) into a table."""
import re
import sys
from pathlib import Path

res_dir = Path(sys.argv[1])
types = sys.argv[2:]


def refused_by_whitelist(body):
    """The unlisted player must be disconnected (never reach play) with a whitelist reason."""
    if "JOINED_PLAY" in body:
        return False
    for line in body.splitlines():
        if line.startswith("RESULT: DISCONNECTED"):
            reason = line.split(" ", 2)[2] if line.count(" ") >= 2 else ""
            try:
                reason = bytes.fromhex(reason).decode("utf-8", "replace")
            except ValueError:
                pass
            r = reason.lower().replace("-", "").replace("_", "").replace(" ", "")
            if "whitelist" in r:
                return True
    return False


def cases(text):
    """Splits the output into (header, body) blocks per '=== ' header."""
    out = []
    for block in re.split(r"^=== ", text, flags=re.M)[1:]:
        head, _, body = block.partition("\n")
        out.append((head, body))
    return out


rows = []
for t in types:
    f = res_dir / f"split-{t}.txt"
    if not f.exists():
        rows.append((t, ["no result"] * 7))
        continue
    text = f.read_text(encoding="utf-8", errors="replace")
    blocks = cases(text)
    get = lambda pred: next((b for h, b in blocks if pred(h)), "")
    a = get(lambda h: "--tap-delay-ms 600" in h)
    mc = get(lambda h: h.startswith("MCProtocolLib"))
    b = get(lambda h: "--tap-fail" in h)
    c = get(lambda h: "--tap-delay-ms 7000" in h)
    d = get(lambda h: "2535400000000001" in h)
    e = get(lambda h: "2535400000000002" in h)
    agent = get(lambda h: h.startswith("agent log"))
    joined = lambda body: "RESULT: JOINED_PLAY" in body
    accepted = [l for l in agent.splitlines() if "accepted Bedrock" in l]
    a_skin = any(".Test_Gamer" in l and "from Geyser upload" in l for l in accepted[:1])
    d_skin = any(".BE_d98a" in l and "from Geyser upload" in l for l in accepted)
    rows.append((t, [
        "PASS" if joined(a) and a_skin else "FAIL",
        "PASS" if "MCPL_CHECK_PASSED" in mc else "FAIL",
        "PASS" if joined(b) else "FAIL",
        "PASS" if joined(c) else "FAIL",
        "PASS" if joined(d) and "name=.BE_d98a" in d and d_skin else "FAIL",
        "PASS" if joined(a) else "FAIL",
        "PASS" if refused_by_whitelist(e) else "FAIL",
    ]))

head = ["type", "A split+skin", "MCPL decode", "B upload failed", "C 5 s cap", "D .BE_xxxx + skin", "WL listed", "WL unlisted refused"]
print("| " + " | ".join(head) + " |")
print("|" + "---|" * len(head))
for t, r in rows:
    print("| " + " | ".join([t] + r) + " |")

if any(c != "PASS" for _, r in rows for c in r):
    sys.exit(1)
