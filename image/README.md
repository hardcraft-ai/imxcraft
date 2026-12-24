# Debian image for an i.MX board

One command makes the whole image from a board directory. The same directory and snapshot date give the same packages, whenever
and wherever it is built. Runs on Linux x86-64 **without root**: the Arm part of the installation runs in an emulator (QEMU),
which is also used to try the finished image.

    image/build.sh ~/myboard/debian [--local ~/.config/imxcraft/myboard]
    image/test-qemu.sh ~/.cache/imxcraft-image/out/myboard/myboard-disk.img      # i.MX 6UL/6ULL boards

From a Mac: `image/build-mac.sh LINUX_HOST BOARD_DIR ...`. The Linux machine prepares and finishes the image, the Mac runs the emulator;
an Apple M4 needs 7-15 minutes per board, plus about 15 once for each snapshot. An old PC takes several times longer.

Needed: `gcc` (for `cpp`), `fakeroot`, `rsync`, `curl`, `xz`, `e2fsprogs`, `kmod`, `cpio`. QEMU and `dtc` are fetched to the cache if missing.

## Board directory (in the board's own repository)

| File | |
|---|---|
| `board.conf` | name, snapshot date, device tree, kernel command line, services, disk layout |
| `packages` | Debian packages on top of `common/packages`; `name/trixie-backports` takes the newer version |
| `files/` | copied to the root of the image |
| `modules/` | extra kernel modules with `dkms.conf`: built into the image, and again by DKMS when apt brings a new kernel |
| `setup.sh` | runs inside the image at the end, for anything else |

`board.conf` settings: `NAME` (also the file system label), `SNAPSHOT` (a time at snapshot.debian.org), `DTS` (own device tree, compiled
against the headers of the kernel in the image) **or** `DTB` (one from Debian's kernel), `KERNEL=backports` (Debian's newest
kernel instead of the stable one), `CMDLINE`, `SERVICES`, `PRODUCT` (name on
USB), `COPY` (`from:/to`, extra files), `DEV_CONSOLE=yes` (root without a password on the USB console: development only),
`DISK=mbr` (whole SD/eMMC image, partition from 4 MiB) or `none` (root partition only), `BOOTLOADER` (U-Boot `.imx`, written at 1 KiB).

## What every image has

- USB network `192.168.77.1` with SSH, and a serial console, on the board's USB device port. DHCP on wired and wireless network.
- The root partition and file system grow to the size of the card at the first start. SSH host keys and machine-id are made then
  too, so an image can be written to many boards.
- `/etc/imxcraft/image` tells the snapshot and the source revision, `/etc/imxcraft/packages` every package version.
- After installation the board gets updates from Debian as usual. `/boot/extlinux/previous.conf` starts the previous kernel, once there is one.

Keys and Wi-Fi passwords go to a directory outside git, given with `--local` (`root/.ssh/authorized_keys`,
`etc/wpa_supplicant/wpa_supplicant-wlan0.conf`). An image built with it contains those secrets: do not hand it on.
