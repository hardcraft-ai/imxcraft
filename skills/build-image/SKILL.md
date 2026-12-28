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

## Fast start

Measure first: `systemd-analyze`, and the largest gaps in `dmesg`. On an i.MX7D this took the first picture from 26 to 5.6 s and the demo from 26 to 11.6 s after the kernel began:

- Put **every** driver the display needs (bridge, panel, backlight, PWM) in the initramfs. A display controller without its bridge waits, silently, until udev runs from the root file system.
- `MODULES=list` with the board's own list; keep the old initramfs and a boot entry that uses it until the new one has started.
- A script in `scripts/init-top` that loads the display drivers beside the rest and writes a raw picture to `/dev/fb0`.
- `quiet`, and **no `console=tty0`**: start-up text on the display scrolls the picture.
- The demo's units have `DefaultDependencies=no` and need only a writable root; network and sound come up behind the picture.

## A lean root for boards that ship

`LEAN=yes` in `board.conf` takes only what the board's `lean.conf` names out of the finished Debian: 53 MB instead of 834 MB on one
instrument, 56 packages instead of 255, no apt, shell login or D-Bus (`image/README.md`, "A lean root"). Do it last, when the whole image works:

1. Build and run the whole image first. List what the board really uses: its services, the programs they start, the modules in `lsmod`.
2. Name those in the board's `lean.conf`, build, write it to one board and keep a board with the whole image beside it.
3. `systemctl --failed`, then try every device by hand. What is missing is silent: a camera without its receiver module, a service without its drop-in.
4. Put what was missing into `lean.conf` and build again. Never mend the board by hand and leave it at that.
5. A board in use gets the new root without a cable: `swap.sh NAME-lean-root.tar` on the board. The old root stays in `/old`; `swap.sh --back` returns to it.

Say honestly what it gives: a smaller attack surface, fewer packages to follow, a faster start and a faster write. It does not save power.
