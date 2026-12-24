#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Sourced by the other scripts. QEMU and dtc without root: packages missing from this machine are unpacked into the cache.
CACHE=${IMXCRAFT_CACHE:-$HOME/.cache/imxcraft-image}; T=$CACHE/tools; mkdir -p "$T"
if [ ! -e "$T/.done" ]; then
  (cd "$T"; mkdir -p deb; apt-get install --print-uris -y --no-install-recommends qemu-system-arm device-tree-compiler | sed -n "s/^'\(http[^']*\)' \([^ ]*\) .*/\1 \2/p" > uris
   while read -r u f; do curl -sfL --retry 3 -o "deb/$f" "$u"; dpkg-deb -x "deb/$f" root; done < uris; touch .done)
fi
export PATH=$T/root/usr/bin:$PATH:/usr/sbin:/sbin
export LD_LIBRARY_PATH=$T/root/usr/lib/x86_64-linux-gnu:$T/root/lib/x86_64-linux-gnu
qemu() { local d=(); [ -d "$T/root/usr/share/qemu" ] && d=(-L "$T/root/usr/share/qemu"); qemu-system-arm "${d[@]}" "$@"; }
