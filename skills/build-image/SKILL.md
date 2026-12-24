---
name: build-image
description: Build a Debian image for an i.MX board from its board directory, add a new board, add packages, files or kernel modules to the image, move it to a newer Debian snapshot, and try it in QEMU before writing it to a board. Use when the user asks for an image, SD card, a fresh board, "make this permanent", a new board, a kernel module that must survive updates, or a newer Debian.
---

# Build a Debian image

Read `image/README.md` first: it lists the files of a board directory.

1. **What was done by hand on a board is lost with the next image.** Put it in the board directory: package → `packages`, file → `files/`,
   driver → `modules/` + `dkms.conf`, anything else → `setup.sh`. Secrets only in the `--local` directory.
2. Build: `image/build.sh BOARD_DIR`. The base takes some minutes once per snapshot, a board some minutes more. On failure the script prints the end of the log
   and its path.
3. i.MX 6UL/6ULL: `image/test-qemu.sh IMAGE` must end with `all passed`. It starts the image twice on NXP's 6UL board. It does not test
   U-Boot, DDR, the board's own device tree or any peripheral of it: say so when you report.
4. Writing an image erases the target. Ask first, and save from the board what is not in the board directory. Then test on the real
   board: every peripheral, a second cold start, `systemctl --failed`.

## New board

Start with `DTB=` of the nearest evaluation board, get it to start, then write an own device tree (`DTS=`). Compare the pin list with
the schematic, not with another board.

## Newer Debian

Change `SNAPSHOT`, build, and compare `NAME-packages.txt` with the old one. If the kernel changed, DKMS modules must build; the build stops if they
do not. A device tree is compiled against the new kernel's headers automatically.
