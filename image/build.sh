#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# build.sh BOARD_DIR [--local DIR] [--out DIR] – Debian image for one i.MX board. Linux x86-64, no root needed.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); . "$HERE/host-tools.sh"
BOARD=$(cd "${1:?board directory}" && pwd); shift; LOCAL=; OUT=
while [ $# -gt 0 ]; do case $1 in --local) LOCAL=$(cd "$2" && pwd);; --out) OUT=$2;; *) echo "unknown: $1"; exit 2;; esac; shift 2; done
SNAPSHOT=20261224T000000Z; PRODUCT=; DTB=; DTS=; CMDLINE=; SERVICES=; COPY=; DISK=none; DEV_CONSOLE=no; BOOTLOADER=; KERNEL=stable; LEAN=no
. "$BOARD/board.conf"; : "${NAME:?}"; HOSTNAME=${BOARD_HOSTNAME:-$NAME}; PRODUCT=${PRODUCT:-$NAME}
OUT=${OUT:-$CACHE/out/$NAME}; mkdir -p "$OUT" "$CACHE/work"; W=$(mktemp -d "$CACHE/work/$NAME.XXXXXX")
MIRROR=https://snapshot.debian.org/archive/debian/$SNAPSHOT
step() { echo "== $(date +%T) $*"; }

vm() { # image inputs.tar
  if [ -n "${IMXCRAFT_VM_REMOTE:-}" ]; then # build-mac.sh runs the emulator and brings the image and the log back
    rm -f "$W/vm.done"; echo "VM-REQUEST $BASE.d $1 $2 $W"
    until [ -e "$W/vm.done" ]; do sleep 1; done
    grep -aq '^IMAGE-RESULT 0' "$W/vm.log" || { tail -40 "$W/vm.log"; echo "failed, whole log: $W/vm.log"; exit 1; }
    return
  fi
  nice -n 10 bash -c '. "$0"; qemu "$@"' "$HERE/host-tools.sh" -M virt -cpu cortex-a15 -smp 3 -m 2048 -nographic -no-reboot \
    -kernel "$BASE.d/vmlinuz" -initrd "$BASE.d/initrd" -append 'console=ttyAMA0 loglevel=4 panic=5' \
    -drive "file=$1,format=raw,if=none,id=a,cache=unsafe,discard=unmap" -device virtio-blk-device,drive=a,serial=image \
    -drive "file=$2,format=raw,if=none,id=b,readonly=on" -device virtio-blk-device,drive=b,serial=inputs \
    -netdev user,id=n -device virtio-net-device,netdev=n < /dev/null > "$W/vm.log" 2>&1 || true
  grep -aq '^IMAGE-RESULT 0' "$W/vm.log" || { tail -40 "$W/vm.log"; echo "failed, whole log: $W/vm.log"; exit 1; }
}

base() {
  local D=$W/root X=$W/x K=$W/k I=$W/i A V f m n s
  mkdir -p "$X" "$BASE.d"
  curl -sfL --retry 3 "$MIRROR/dists/trixie/main/binary-armhf/Packages.xz" | xz -dc > "$W/Packages"
  for f in debootstrap debian-archive-keyring; do
    read -r A s < <(awk -v p=$f '/^Package: /{q=($2==p)} q&&/^Filename:/{n=$2} q&&/^SHA256:/{print n,$2; exit}' "$W/Packages")
    curl -sfL --retry 3 -o "$X/$f.deb" "$MIRROR/$A"; echo "$s  $X/$f.deb" | sha256sum -c --quiet; dpkg-deb -x "$X/$f.deb" "$X"
  done
  step "Debian packages ($SNAPSHOT)"
  DEBOOTSTRAP_DIR=$X/usr/share/debootstrap fakeroot -s "$W/fr" "$X/usr/sbin/debootstrap" --foreign --arch=armhf --variant=minbase \
    --components=main,non-free-firmware --include="$(sed 's/#.*//' "$HERE/common/packages" | xargs | tr ' ' ,)" \
    --keyring="$(ls "$X"/usr/share/keyrings/debian-archive-keyring.*g* | head -1)" trixie "$D" "$MIRROR" > "$W/debootstrap.log" 2>&1 || { tail -20 "$W/debootstrap.log"; exit 1; }
  step "build machine: kernel and initrd"
  dpkg-deb -x "$D"/var/cache/apt/archives/linux-image-6.*-armmp_*_armhf.deb "$K"; dpkg-deb -x "$D"/var/cache/apt/archives/busybox-static_*_armhf.deb "$W/bb"
  M=$(find "$K" -type d -path '*lib/modules/*' -prune | head -1); V=$(basename "$M")
  mkdir -p "$W/m/lib/modules" "$I/bin" "$I/lib/modules/$V"; cp -r "$M" "$W/m/lib/modules/"; depmod -b "$W/m" "$V"
  : > "$I/modules.list"
  for m in virtio_mmio virtio_blk virtio_net ext4; do
    modprobe -d "$W/m" -S "$V" --show-depends $m > "$W/dep"; echo $m >> "$I/modules.list"
    awk '/^insmod/{print $2}' "$W/dep" | while read -r f; do n=lib/modules/${f#*/lib/modules/}; mkdir -p "$I/$(dirname "$n")"; case $f in *.xz) xz -dc "$f" > "$I/${n%.xz}";; *) cp "$f" "$I/$n";; esac; done
  done
  cp "$W/m/lib/modules/$V"/modules.{builtin,builtin.modinfo,order} "$I/lib/modules/$V/"; depmod -b "$I" "$V"
  cp "$(find "$W/bb" -name busybox -type f | head -1)" "$I/bin/busybox"; install -m 755 "$HERE/vm-init" "$I/init"
  (cd "$I" && find . | fakeroot cpio -o -H newc --quiet | gzip) > "$BASE.d/initrd"
  cp "$K/boot/vmlinuz-$V" "$BASE.d/vmlinuz"
  fakeroot -i "$W/fr" mkfs.ext4 -q -O ^metadata_csum_seed,^orphan_file -d "$D" "$W/base.img" 6G
  mkdir "$W/in0"; printf 'MODE=base\nSNAPSHOT=%s\n' "$SNAPSHOT" > "$W/in0/vars"; cp "$HERE/stage2.sh" "$W/in0/"
  tar c --owner=0 --group=0 -C "$W/in0" -f "$W/in.tar" .; truncate -s %1M "$W/in.tar"
  step "Debian second stage (emulated Arm)"; vm "$W/base.img" "$W/in.tar"
  debugfs -R 'stat /vmlinuz' "$W/base.img" 2>/dev/null | sed -n 's/.*vmlinuz-\([^"]*\)".*/\1/p' > "$BASE.d/version"; grep -q . "$BASE.d/version"
  cp "$W/vm.log" "$BASE.d/"; mv "$W/base.img" "$BASE.img"
}

# The board's device tree, with the headers of exactly the kernel in the image
get() { # local name, path in the kernel
  [ ! -s "$L/$1" ] || return 0
  mkdir -p "$(dirname "$L/$1")"
  curl -sfL --retry 3 -o "$W/fetched" "https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/plain/$2?h=$KV" || { echo "missing from $KV: $2"; exit 1; }
  mv "$W/fetched" "$L/$1"
}
scan() { # file: fetch what it includes
  local f
  for f in $(sed -n 's/^#include "\([^"]*\)".*/\1/p' "$1"); do
    if [ "$f" = linux-event-codes.h ]; then get include/dt-bindings/input/$f include/uapi/linux/input-event-codes.h
    elif [ ! -e "$BOARD/$(dirname "$DTS")/$f" ]; then get "$f" "arch/arm/boot/dts/nxp/imx/$f"; scan "$L/$f"; fi
  done
  for f in $(sed -n 's/^#include <\([^>]*\)>.*/\1/p' "$1"); do get "include/$f" "include/$f"; scan "$L/include/$f"; done
}
dts() {
  KV=$(cat "$BASE.d/version")
  [ "$KERNEL" != backports ] || KV=$(curl -sfL --retry 3 "$MIRROR/dists/trixie-backports/main/binary-armhf/Packages.xz" | xz -dc | awk '/^Package: linux-image-armmp$/{q=1} q&&/^Depends:/{sub(/.*linux-image-/,""); print $1; exit}')
  KV=v$(sed 's/[+-].*//' <<< "$KV"); L=$CACHE/dts-$KV; mkdir -p "$L/include"
  scan "$BOARD/$DTS"
  cpp -nostdinc -I "$BOARD/$(dirname "$DTS")" -I "$L/include" -I "$L" -undef -D__DTS__ -x assembler-with-cpp "$BOARD/$DTS" > "$W/board.dts"
  dtc -@ -I dts -O dtb -o "$W/in/board.dtb" "$W/board.dts" 2> "$W/dtc.log" || { cat "$W/dtc.log"; exit 1; }
}

KEY=$(cat "$HERE/common/packages" "$HERE/vm-init" <(sed "/^fi$/q" "$HERE/stage2.sh"; echo "$SNAPSHOT") | sha256sum | cut -c1-12); BASE=$CACHE/base-$KEY
[ -e "$BASE.img" ] || base
mkdir -p "$W/in/board" "$W/in/copy"
rev() { git -C "$1" describe --always --dirty 2>/dev/null || cat "$1/.revision" 2>/dev/null || echo unknown; }
{ echo MODE=board; printf 'REVISION=%q\n' "imxcraft $(rev "$HERE"), board $(rev "$BOARD")"; for v in SNAPSHOT NAME HOSTNAME PRODUCT DTB CMDLINE SERVICES DEV_CONSOLE KERNEL LEAN; do printf '%s=%q\n' $v "${!v}"; done; } > "$W/in/vars"
cp "$HERE/stage2.sh" "$HERE/lean.sh" "$W/in/"; cp -r "$HERE/common" "$HERE/lean" "$W/in/"
for f in packages files modules setup.sh lean.conf lean-files; do [ ! -e "$BOARD/$f" ] || cp -rL "$BOARD/$f" "$W/in/board/"; done
if [ -d "$BOARD/.copy" ]; then cp -r "$BOARD/.copy/." "$W/in/copy/"; COPY=; fi # collected by build-mac.sh
for c in $COPY; do mkdir -p "$W/in/copy$(dirname "${c#*:}")"; cp -L "$BOARD/${c%%:*}" "$W/in/copy${c#*:}"; done
[ -z "$LOCAL" ] || cp -r "$LOCAL" "$W/in/local"
[ -z "$DTS" ] || { step "device tree"; dts; }
tar c --owner=0 --group=0 --exclude='._*' --exclude=.DS_Store -C "$W/in" -f "$W/in.tar" .; truncate -s %1M "$W/in.tar"
step "board $NAME (emulated Arm)"; cp --sparse=always "$BASE.img" "$W/root.img"; vm "$W/root.img" "$W/in.tar"
step "finishing"; R=$W/root.img
e2fsck -fy "$R" > "$W/fsck.log" 2>&1 || [ $? -le 1 ] || { cat "$W/fsck.log"; exit 1; }
if [ "$LEAN" = yes ]; then # the whole Debian was only needed to take this from
  for f in root.tar sbom.cdx.json; do debugfs -R "dump /var/tmp/lean/$f $W/$f" "$R" 2> /dev/null; done; [ -s "$W/root.tar" ]
  F=$NAME-lean-rootfs.img; bash "$HERE/pack.sh" "$W/root.tar" "$NAME" "$OUT/$F"; mv "$W/sbom.cdx.json" "$OUT/$NAME-lean-sbom.cdx.json"
  cp "$W/root.tar" "$OUT/$NAME-lean-root.tar" # for swap.sh: a board that runs takes the same root over the network
  debugfs -R "dump /etc/imxcraft/packages $OUT/$NAME-lean-packages.txt" "$OUT/$F" 2> /dev/null
  (cd "$OUT"; sha256sum "$F" > "$F.sha256"); grep -a 'lean root' "$W/vm.log" || true; step "ready: $OUT/$F"; rm -rf "${W:?}"; exit 0
fi
tune2fs -L "$NAME" "$R" > /dev/null; resize2fs -M "$R" > /dev/null 2>&1
B=$(dumpe2fs -h "$R" 2>/dev/null | awk -F: '/^Block count/{print $2*4096}')
# About 64 MB of room, so that the first start works before the file system has grown
truncate -s $(( (B / 1048576 + 65) * 1048576 )) "$R"; resize2fs "$R" > /dev/null 2>&1; e2fsck -fn "$R" > /dev/null 2>&1
debugfs -R "dump /etc/imxcraft/packages $W/packages.txt" "$R" 2> /dev/null; mv "$W/packages.txt" "$OUT/$NAME-packages.txt"
case $DISK in
none) F=$NAME-rootfs.img; mv "$R" "$OUT/$F";;
mbr) # i.MX 6: the ROM reads the boot loader from 1 KiB, where a GPT would be
  F=$NAME-disk.img; D=$W/disk.img; truncate -s $(( $(stat -c %s "$R") + 4194304 )) "$D"
  echo 'start=8192, type=83, bootable' | sfdisk -q "$D"; dd if="$R" of="$D" bs=4M seek=1 conv=notrunc,sparse status=none
  [ -z "$BOOTLOADER" ] || dd if="$BOARD/$BOOTLOADER" of="$D" bs=1K seek=1 conv=notrunc status=none
  mv "$D" "$OUT/$F";;
esac
(cd "$OUT"; sha256sum "$F" > "$F.sha256"; ls -lsh "$F"); step "ready: $OUT/$F"
[ -z "${W:-}" ] || [ -n "${IMXCRAFT_KEEP:-}" ] || rm -rf "${W:?}"
