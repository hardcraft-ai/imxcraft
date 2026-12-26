#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""provision.py LABELFILE – gives a Pico W in BOOTSEL its own Bluetooth address and key, once, and writes what its label says.

The text in LABELFILE is the QR code's content. It is the sensor's secret: keep the file and the label, not in git."""
import os, secrets, subprocess, sys, tempfile
if len(sys.argv) != 2: sys.exit(__doc__)
address = bytearray(secrets.token_bytes(6)); address[0] |= 0xC0  # a static random address
key = secrets.token_bytes(16)
body = bytes(address) + key
with tempfile.TemporaryDirectory() as d:
    f = os.path.join(d, "key.bin")
    with open(f, "wb") as o: o.write((b"IMXCKEY1" + body + sum(body).to_bytes(2, "little")).ljust(256, b"\xff"))
    subprocess.run(["picotool", "load", "-v", f, "-t", "bin", "-o", "0x101ff000"], check=True, stdout=subprocess.DEVNULL)
with os.fdopen(os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as o: o.write(f"IMXC1:{address.hex().upper()}:{key.hex().upper()}\n")
print("address", address.hex(":").upper(), "- label text in", sys.argv[1])
