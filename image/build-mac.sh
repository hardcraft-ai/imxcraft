#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# build-mac.sh LINUX_HOST BOARD_DIR [--local DIR] [--out DIR] – the same build from a Mac: files are prepared on the Linux machine
# over SSH, the slow emulated part runs here. An Apple M chip emulates Arm many times faster than an old PC.
set -euo pipefail; export COPYFILE_DISABLE=1
HERE=$(cd "$(dirname "$0")" && pwd); H=${1:?linux host}; BOARD=$(cd "${2:?board directory}" && pwd); shift 2; LOCAL=; OUT=
while [ $# -gt 0 ]; do case $1 in --local) LOCAL=$(cd "$2" && pwd);; --out) OUT=$2;; *) echo "unknown: $1"; exit 2;; esac; shift 2; done
C=${IMXCRAFT_CACHE:-$HOME/.cache/imxcraft-image}; N=$(basename "$(dirname "$BOARD")")-$(basename "$BOARD"); mkdir -p "$C"
# QEMU: an installed one, otherwise Homebrew's package unpacked into the cache without installing or upgrading anything
Q=$(command -v qemu-system-arm || true); L=
if [ -z "$Q" ]; then
  M=$C/mac
  if [ ! -e "$M/.done" ]; then
    export HOMEBREW_NO_AUTO_UPDATE=1; mkdir -p "$M/lib"; brew fetch -q qemu libslirp snappy vde > /dev/null 2>&1
    for f in qemu libslirp snappy vde; do tar xzf "$(brew --cache $f)" -C "$M"; done
    for d in libslirp snappy vde; do cp -a "$M/$d"/*/lib/*.dylib "$M/lib/"; done; chmod -R u+w "$M/lib" "$M/qemu"
    for f in "$M"/lib/*.dylib "$M"/qemu/*/bin/qemu-system-arm; do
      [ ! -L "$f" ] || continue
      otool -L "$f" | awk '/@@HOMEBREW/{print $1}' | while read -r l; do n=$(basename "$l")
        if [ -e "$M/lib/$n" ]; then t=$M/lib/$n; else t=$(echo "$l" | sed "s|@@HOMEBREW_PREFIX@@|$(brew --prefix)|; s|@@HOMEBREW_CELLAR@@|$(brew --cellar)|"); fi
        [ -e "$t" ] || { echo "missing: $t (brew install qemu)"; exit 1; }
        install_name_tool -change "$l" "$t" "$f" 2>/dev/null; done
      codesign -f -s - "$f" 2>/dev/null
    done; touch "$M/.done"
  fi
  Q=$(ls "$M"/qemu/*/bin/qemu-system-arm); L=$(dirname "$(dirname "$Q")")/share/qemu
fi
W=$(mktemp -d "$C/vm.XXXXXX"); trap 'rm -rf "${W:?}"' EXIT
R=.cache/imxcraft-image/src
ssh "$H" "mkdir -p $R/image '$R/$N' && mkdir -p -m 700 $R/local"
rsync -a --delete "$HERE/" "$H:$R/image/"
mkdir -p "$W/board/.copy"; cp -RL "$BOARD/" "$W/board/"
for x in $(. "$BOARD/board.conf"; echo ${COPY:-}); do mkdir -p "$W/board/.copy$(dirname "${x#*:}")"; cp -L "$BOARD/${x%%:*}" "$W/board/.copy${x#*:}"; done
rsync -a --delete --exclude=.DS_Store "$W/board/" "$H:$R/$N/"
for d in "$HERE:image" "$BOARD:$N"; do git -C "${d%%:*}" describe --always --dirty | ssh "$H" "cat > '$R/${d##*:}/.revision'"; done
A=; if [ -n "$LOCAL" ]; then rsync -a --delete "$LOCAL/" "$H:$R/local/$N/"; A="--local $R/local/$N"; fi
vm() { # base.d image inputs work, all on the Linux machine
  ssh "$H" "tar cSf - -C '$1' vmlinuz initrd -C '$(dirname "$2")' '$(basename "$2")' -C '$(dirname "$3")' in.tar" < /dev/null | tar xSf - -C "$W"
  local i=$W/$(basename "$2")
  nice -n 10 "$Q" ${L:+-L "$L"} -M virt -cpu cortex-a15 -smp 3 -m 2048 -nographic -no-reboot -kernel "$W/vmlinuz" -initrd "$W/initrd" -append 'console=ttyAMA0 loglevel=4 panic=5' \
    -drive "file=$i,format=raw,if=none,id=a,cache=unsafe,discard=unmap,detect-zeroes=unmap" -device virtio-blk-device,drive=a,serial=image \
    -drive "file=$W/in.tar,format=raw,if=none,id=b,readonly=on" -device virtio-blk-device,drive=b,serial=inputs \
    -netdev user,id=n -device virtio-net-device,netdev=n < /dev/null > "$W/vm.log" 2>&1 || true
  tar cSf - --no-xattrs -C "$W" "$(basename "$i")" vm.log | ssh "$H" "cd '$4' && tar xSf - && touch vm.done"
  rm -f "$i"
}
F=
while read -r a b c d e; do case $a in VM-REQUEST) vm "$b" "$c" "$d" "$e";; *) echo "$a $b $c $d $e"; [ "$c" != ready: ] || F=$d;; esac
done < <(ssh "$H" "IMXCRAFT_VM_REMOTE=1 bash $R/image/build.sh '$R/$N' $A 2>&1" < /dev/null)
[ -n "$F" ] || { echo "build failed"; exit 1; }
OUT=${OUT:-$C/out}; mkdir -p "$OUT"; ssh "$H" "cd '$(dirname "$F")' && tar cSf - *" | tar xSf - -C "$OUT"
(cd "$OUT" && shasum -a 256 -c "$(basename "$F").sha256")
