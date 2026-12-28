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
| `modules/` | extra kernel modules with `dkms.conf`: built into the image, and again by DKMS when apt brings a new kernel; `modules/imx7-rest` of this repository is one to copy there (bus clocks at rest, skill `save-power`) |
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

## A lean root (`LEAN=yes`)

The whole Debian is built first, as above, and then only what is named is taken out of it into a root of its own: programs with the
libraries they load, systemd units with their drop-ins, kernel modules with what they depend on, BusyBox for the shell. Nothing else comes
along: no apt, bash, Python, Perl, D-Bus, login on the console or daemons that nobody asked for. SSH is dropbear, with keys only.

What it gave on one i.MX7Dual instrument with a display, Wi-Fi, Bluetooth, NFC, camera and sound (Debian 13, same kernel):

| | whole | lean |
|---|---|---|
| root on the disk | 834 MB | 53 MB |
| image | 960 MB | 99 MB |
| Debian packages with any file in the root | 255 | 56 |
| kernel modules | 3653 | 102 |
| memory in use, demo running | 95–109 MB | 40–51 MB |
| from the kernel's start to all services | 28.8 s | 20.9 s |
| listening | sshd, D-Bus and others | TCP 22 and DHCP |

Fewer packages are fewer security notices to read: the build writes the list as a bill of materials. **Power does not change**: the same
drivers and programs run, and idle load and interrupts stayed where they were.

| File | |
|---|---|
| `lean/lean.conf` | what every lean board has |
| board's `lean.conf` | what this board adds: `PROGRAMS`, `FILES`, `UNITS`, `LIBRARIES`, `MODULES`, `APPLETS`, `ENABLE`, `USERS`, `EXCLUDE` |
| board's `lean-files/` | copied over the lean root, for settings that differ from the whole image |
| `lean.sh` | runs inside the finished image and makes the root; also runs on a board with the whole Debian |
| `pack.sh` | the root as an ext4 image, without root rights |
| `swap.sh` | on a running board: the lean root in the place of the one that runs, over the network; `--back` puts the one before in place again. Tried from the whole Debian and from one lean root to the next: the board answers again 35 s later, with the same SSH key |

The build gives `NAME-lean-rootfs.img`, `NAME-lean-root.tar` (for `swap.sh`), `NAME-lean-packages.txt` and `NAME-lean-sbom.cdx.json`
(CycloneDX: every Debian package with a file in the root, with version and source).

Adding something: name it in the board's `lean.conf` and build again. A program brings its libraries by itself (`ldd`); what it opens only
when it runs (`dlopen`, plug-ins, data files) has to be named. `lean.sh` stops with a list if a library of a named program is missing.

What to know:

- **Develop on the whole image, ship the lean one.** `LEAN=no` (the default) gives the whole Debian with apt.
- **No apt on the board.** A fix to Debian's part comes as a new image or a new root; the board's own programs keep their own updates.
- BusyBox runs its own applets before `PATH`, so in a shell `depmod` and `modprobe` are BusyBox's. Its `depmod` does not write the binary
  index that udev reads: on the board use `/usr/sbin/depmod -a`. `reboot` is BusyBox's too and only signals systemd: use `systemctl reboot`.
- Without D-Bus, `systemctl` talks to systemd directly. It prints that the bus is not there and then does what was asked.
  The exception is sleep: `systemctl suspend` asks logind, which is not there, and nothing happens. Use `systemctl start suspend.target`,
  and set the alarm with `echo +25 > /sys/class/rtc/rtc0/wakealarm` (no `rtcwake`). No `nohup` either: `setsid`.
- Bluetooth without `bluetoothd`: the program that uses the radio starts it itself (`sensor-link --own-radio`).
- Something set by a write to `/sys` at start may come before its driver: use a udev rule on the driver's `bind`, not `tmpfiles.d`.
- After the first start check `systemctl --failed`, then every device the board has: display, touch, sound, camera, radios. A missing
  drop-in or module shows only as a device that stays silent.
