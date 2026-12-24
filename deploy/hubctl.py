#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""hubctl.py state | scenario ID | ack ID | watch SECONDS – talks to hubd with an agent's rights."""
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("/run/imxcraft/agent.sock"); f = s.makefile("r")
c, *a = sys.argv[1:] or ["state"]
if c == "scenario": s.sendall(json.dumps({"t": "scenario", "id": a[0]}).encode() + b"\n")
if c == "ack": s.sendall(json.dumps({"t": "acknowledge", "id": int(a[0])}).encode() + b"\n")
end, old = time.time() + (float(a[0]) if c == "watch" else 0.3), None
while time.time() < end:
    m = json.loads(f.readline())
    if m["t"] == "refused": print("refused:", m["why"])
    if m["t"] == "state":
        line = f'{m["scenario"]} link={m["link"]} ' + " ".join(f'{v["name"]}={v["value"]}/{v["status"]}' for v in m["values"]) + f' alerts={[(x["id"], x["priority"], x["phase"]) for x in m["alerts"]]} sound={m["sound"]} lamp={m["lamp"]} pause={m["audio_pause_left_s"]}'
        if c != "watch": last = line
        else:
            key = (m["scenario"], str(m["alerts"]), m["sound"])
            if key != old: print(f'{m["now_ms"]/1000:.1f}', line, flush=True)
            old = key
if c != "watch": print(last)
