#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# test-qemu.sh IMAGE-disk.img – starts an i.MX 6 image twice in QEMU (NXP i.MX6UL EVK) and checks it. The image is not changed.
# QEMU has no 6ULL: the processor and the device tree are those of the 6UL. U-Boot, DDR, USB and CAAM are not tested. Takes 5-15 minutes on an old PC.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); . "$HERE/host-tools.sh"
IMG=$(readlink -f "${1:?image}"); W=$(mktemp -d "$CACHE/test.XXXXXX"); PORT=${PORT:-2622}; P=
trap '[ -z "$P" ] || kill $P 2>/dev/null || true' EXIT
cp --sparse=always "$IMG" "$W/sd.img"; truncate -s 4G "$W/sd.img"; FS="$W/sd.img?offset=4194304"
name() { debugfs -R "cat /etc/imxcraft/image" "$FS" 2>/dev/null | sed -n 's/^NAME=//p'; }; N=$(name)
link() { debugfs -R "stat /$1" "$FS" 2>/dev/null | sed -n 's/^Fast link dest: "\(.*\)"/\1/p'; }
K=$(link vmlinuz); V=${K#*vmlinuz-}
debugfs -R "dump /$K $W/vmlinuz" "$FS" 2>/dev/null; debugfs -R "dump /$(link initrd.img) $W/initrd" "$FS" 2>/dev/null
for d in "usr/lib/linux-image-$V/nxp/imx" "usr/lib/modules/$V/dtb"; do [ -s "$W/dtb" ] || debugfs -R "dump /$d/imx6ul-14x14-evk.dtb $W/dtb" "$FS" 2>/dev/null; done
# QEMU has no memory controller (MMDC) and no fuses (OCOTP); the drivers of newer kernels stop on them
M=$(dtc -I dtb -O dts "$W/dtb" 2>/dev/null | sed -n 's/.*\(memory-controller@21b0000\) {.*/\1/p'); [ -z "$M" ] || fdtput -t s "$W/dtb" "/soc/bus@2100000/$M" status disabled
fdtput -t s "$W/dtb" /soc/bus@2100000/efuse@21bc000 compatible none
# QEMU does not model the USB wrapper or the crypto block (CAAM) either: their drivers crash the module loader and the start then hangs
for n in crypto@2140000 usb@2184000 usb@2184200 usbmisc@2184800; do fdtput -t s "$W/dtb" /soc/bus@2100000/$n status disabled; done
# Ethernet waits for a MAC address from the fuses, and on this EVK for a supply behind a shift register that Debian has no driver for
for n in bus@2000000/ethernet@20b4000 bus@2100000/ethernet@2188000; do for a in nvmem-cells nvmem-cell-names; do fdtput -d "$W/dtb" /soc/$n $a; done; done
fdtput -d "$W/dtb" /regulator-peri-3v3 gpio
ssh-keygen -q -t ed25519 -N '' -f "$W/key"
debugfs -w -f /dev/stdin "$FS" > /dev/null 2>&1 <<X
mkdir /root/.ssh
cd /root/.ssh
rm authorized_keys
write $W/key.pub authorized_keys
sif authorized_keys uid 0
sif authorized_keys gid 0
sif authorized_keys mode 0100600
X
start() {
  nice -n 10 bash -c '. "$0"; d=(); [ -d "$T/root/usr/share/qemu" ] && d=(-L "$T/root/usr/share/qemu"); exec qemu-system-arm "${d[@]}" "$@"' "$HERE/host-tools.sh" -M mcimx6ul-evk -m 512 -nographic -no-reboot -kernel "$W/vmlinuz" -initrd "$W/initrd" -dtb "$W/dtb" \
    -append "$(debugfs -R 'cat /boot/extlinux/extlinux.conf' "$FS" 2>/dev/null | sed -n 's/^ *append //p') earlycon" -drive "file=$W/sd.img,format=raw,if=sd,index=${SD:-1},cache=unsafe" \
    -nic "user,hostfwd=tcp:127.0.0.1:$PORT-:22" -nic "user,hostfwd=tcp:127.0.0.1:$((PORT+1))-:22" < /dev/null > "$W/console$1.log" 2>&1 & P=$!
}
on() { local p; for p in $PORT $((PORT+1)); do ssh -p $p -i "$W/key" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5 -o BatchMode=yes root@127.0.0.1 "$@" && return 0; [ $? = 255 ] || return 1; done; return 255; }
up() { local e=$((SECONDS+900)); until on true 2>/dev/null; do kill -0 $P 2>/dev/null && [ $SECONDS -lt $e ] || { tail -30 "$W/console$1.log"; echo "FAILED: no SSH, see $W"; exit 1; }; sleep 2; done; echo "start $1: SSH answers after $SECONDS s"; }
down() { on 'sync; systemctl poweroff' || true; for _ in $(seq 60); do grep -aq 'Power down\|System halted\|reboot: ' "$W/console$1.log" && break; sleep 1; done; kill $P 2>/dev/null || true; wait $P 2>/dev/null || true; P=; }
SECONDS=0; start 1; up 1
on 'timeout 400 systemctl is-system-running --wait || systemctl --failed --no-legend
q() { if sh -c "$2" >/dev/null 2>&1; then echo "ok      $1"; else echo "FAILED  $1"; fi; }
q "root is writable and has grown" "touch /root/t && [ \$(df -BM --output=size / | tail -1 | tr -dc 0-9) -gt 3000 ]"
q "own SSH host key" "test -s /etc/ssh/ssh_host_ed25519_key"
q "own machine-id" "test -s /etc/machine-id"
q "no root password" "passwd -S root | grep -q \"root L\""
q "watchdog device" "test -e /dev/watchdog"
q "package database" "dpkg --audit && apt-get check"
q "device tree for U-Boot" "test -s /boot/$(sed -n "s/^NAME=//p" /etc/imxcraft/image).dtb"
q "previous-kernel entry" "test -s /boot/extlinux/previous.conf"
q "no failed services" "[ -z \"\$(systemctl --failed --no-legend)\" ]"
cat /etc/ssh/ssh_host_ed25519_key.pub /etc/machine-id > /root/id; uname -r; cat /proc/device-tree/model; echo; df -h / | tail -1; free -m | sed -n 2p; systemd-analyze | head -1' | tee "$W/result"
down 1; SECONDS=0; start 2; up 2
on 'cat /etc/ssh/ssh_host_ed25519_key.pub /etc/machine-id | cmp - /root/id && echo "ok      second start, same identity" || echo "FAILED  identity changed"' | tee -a "$W/result"
down 2; e2fsck -fn "$FS" > "$W/fsck.log" 2>&1 && echo "ok      file system clean" | tee -a "$W/result" || { echo "FAILED  file system"; exit 1; }
if grep -q FAILED "$W/result"; then echo "$N: FAILED, see $W"; exit 1; fi
echo "$N: all passed"; rm -rf "${W:?}"
