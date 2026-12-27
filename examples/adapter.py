#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""adapter.py [seconds] – smallest possible sensor adapter: a separate program that feeds hubd.

Start hubd with `--source external` first. Replace `measure()` by reading the radio module's serial port; everything
hubd needs is in the five messages below (crate hub-ipc, enum FromSource). The adapter shares no code with imxCraft."""
import json, math, socket, sys, time

s = socket.socket(socket.AF_UNIX); s.connect("/run/imxcraft/source.sock")
def send(**m): s.sendall(json.dumps(m).encode() + b"\n")

def measure(t):
    """Values and 40 ms of a trace, here invented. Names are those of the hub's profile."""
    return {"AIR": 21.5, "RH": 58, "SOIL": 37}, [int(500 + 300 * math.sin(t + i * 0.004)) for i in range(10)]

send(t="hello", protocol=1, name="example adapter", version="1.0")
send(t="link", up=True)
start, seq = time.monotonic(), 0
while time.monotonic() - start < float((sys.argv[1:] or ["1e9"])[0]):
    values, light = measure(seq * 0.04)
    send(t="wave", kind="light", period_us=4000, seq=seq, samples=light, age_ms=40)
    if seq % 25 == 0:
        for name, value in values.items(): send(t="metric", name=name, value=value, validity="valid", age_ms=0)
        # sensor off: send(t="metric", name="AIR", value=None, validity="sensor_off")
    seq += 1
    time.sleep(max(0, start + seq * 0.04 - time.monotonic()))
