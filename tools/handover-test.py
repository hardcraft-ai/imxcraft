#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Moves a real sensor from hub to hub without hands, and fails if one move does: for a test bench or a CI runner with boards.

    tools/handover-test.py SENSOR root@hub-1 root@hub-2 [--moves 10] [--slowest 4]

SENSOR is the address, twelve hexadecimal digits. The hubs run `sensor-link --nearby`, have the same tags.key and a server between
them, and the sensor has been paired at one of them. The address is shown to a hub as an NFC tag's number, which no tag has.
Several moves are needed: a fault of the radio's timing showed in four of ten."""
import argparse, statistics, subprocess, sys, time

HUB = r'''
import json, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect("/run/imxcraft/pair.sock"); s.settimeout(.1)
t, b = time.time(), b""
s.sendall(json.dumps({"t": "tag", "uid": sys.argv[1]}).encode() + b"\n")
while time.time() - t < 18:
    try: b += s.recv(4096)
    except TimeoutError: pass
    p = [json.loads(l)["phase"] for l in b.split(b"\n")[:-1]]
    if len(p) > 1 and p[-1] in ("paired", "not_found", "refused", "already", "tag_unknown", "full") and (p[-1] != "not_found" or "connecting" in p):
        print(p[-1], round(time.time() - t, 2)); break
else: print("no_answer 18")
'''

a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
a.add_argument("sensor"); a.add_argument("hubs", nargs="+"); a.add_argument("--moves", type=int, default=10); a.add_argument("--slowest", type=float, default=4)
a = a.parse_args()
if len(a.hubs) < 2: sys.exit("at least two hubs")
if len(a.sensor) != 12 or any(c not in "0123456789abcdefABCDEF" for c in a.sensor): sys.exit("SENSOR is twelve hexadecimal digits")

def show(hub):
    r = subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=5", hub, "python3 - " + a.sensor], input=HUB, capture_output=True, text=True, timeout=30)
    if r.returncode: sys.exit(f"{hub}: {r.stderr.strip()}")
    how, seconds = r.stdout.split(); return how, float(seconds)

show(a.hubs[-1])  # wherever it was, it starts from the last one
took, bad = [], 0
for i in range(a.moves):
    time.sleep(2.5)  # the window closes, and the first hub notices that the sensor has gone
    hub = a.hubs[i % len(a.hubs)]
    how, seconds = show(hub)
    ok = how == "paired" and seconds <= a.slowest
    bad += not ok
    if how == "paired": took.append(seconds)
    print(f"{i + 1:3} {hub}: {how} {seconds:.2f} s{'' if ok else '   FAILED'}", flush=True)
print(f"{a.moves - bad} of {a.moves} moves" + (f", median {statistics.median(took):.2f} s, slowest {max(took):.2f} s" if took else ""))
sys.exit(bad > 0)
