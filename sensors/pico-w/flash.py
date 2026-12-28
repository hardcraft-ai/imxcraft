#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""flash.py build FILE --version V [--features F] --key KEY   builds the program and signs it: FILE.imxfw, for the server or for `write`
flash.py write FILE                                        puts the boot loader, FILE and the radio's files in a Pico W in BOOTSEL

KEY is the signing key and IMX_FIRMWARE_PUB, in the environment, the file with its public half (`imxcraft-update keys DIR` makes
both). `imxcraft-update` is taken from PATH or from IMXCRAFT_UPDATE. After the first `write` new programs come over the air.
The label's address and key at the end of the flash stay as they are (provision.py)."""
import argparse, glob, os, subprocess, sys, tempfile
here = os.path.dirname(os.path.abspath(__file__))
target = os.environ.get("CARGO_TARGET_DIR", os.path.join(here, "target"))
KB = 1024
BOOT, BOOK, SLOTS, RADIO, LARGEST = 0, 60 * KB, (64 * KB, 256 * KB), KB * KB, 188 * KB  # as in boot/src/lib.rs

def cargo(package, *more):
    subprocess.run(["cargo", "build", "--release", "-p", package, *more], check=True, cwd=here)
    elf, out = os.path.join(target, "thumbv6m-none-eabi/release", package), os.path.join(target, package + ".bin")
    subprocess.run([os.environ.get("OBJCOPY", "arm-none-eabi-objcopy"), "-O", "binary", elf, out], check=True)
    with open(out, "rb") as f: return f.read(), out

p = argparse.ArgumentParser(usage=__doc__)
s = p.add_subparsers(dest="do", required=True)
b = s.add_parser("build"); b.add_argument("file"); b.add_argument("--version", required=True); b.add_argument("--features", default=""); b.add_argument("--key", required=True)
w = s.add_parser("write"); w.add_argument("file")
a = p.parse_args()

if a.do == "build":
    program, at = cargo("pico-w-sensor", "--features", a.features)
    if len(program) > LARGEST: sys.exit(f"the program is {len(program)} bytes, at most {LARGEST} fit")
    subprocess.run([os.environ.get("IMXCRAFT_UPDATE", "imxcraft-update"), "firmware", os.path.abspath(a.file), at, "--key", a.key, "--target", "pico-w-sensor", "--version", a.version], check=True)
    sys.exit()

if "IMX_FIRMWARE_PUB" not in os.environ: sys.exit("IMX_FIRMWARE_PUB: the file with the public key")
boot, _ = cargo("pico-boot")
if len(boot) > BOOK: sys.exit(f"the boot loader is {len(boot)} bytes, at most {BOOK} fit")
with open(a.file, "rb") as f: signed = f.read()
if signed[:8] != b"IMXFW1\0\0": sys.exit(f"{a.file} is not a signed program")
radio = max(glob.glob(os.path.join(target, "thumbv6m-none-eabi/release/build/pico-w-sensor*/**/radio.bin"), recursive=True), key=os.path.getmtime)
with open(radio, "rb") as f: radio = f.read()
blank = b"\xff" * 4 * KB
with tempfile.TemporaryDirectory() as d:
    # the boot loader last: until it is there the board starts nothing half written
    for at, what in ((RADIO, radio), (BOOK, blank), (SLOTS[1], blank), (SLOTS[0], signed[:148].ljust(4 * KB, b"\xff") + signed[148:]), (BOOT, boot)):
        f = os.path.join(d, "part.bin")
        with open(f, "wb") as o: o.write(what)
        subprocess.run(["picotool", "load", "-v", f, "-t", "bin", "-o", hex(0x10000000 + at)], check=True, stdout=subprocess.DEVNULL)
subprocess.run(["picotool", "reboot"], check=True)
