#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# pack.sh root.tar LABEL OUT.img – a root file system image from lean.sh's tar. Linux, no root needed: fakeroot keeps the owners.
set -euo pipefail; export PATH=$PATH:/usr/sbin:/sbin
[ -n "${FAKEROOTKEY:-}" ] || exec fakeroot bash "$0" "$@"
T=$1; N=$2; O=$3; W=$(mktemp -d); trap 'rm -rf "${W:?}"' EXIT
tar xf "$T" --numeric-owner -C "$W"
# room for the first start; the file system then grows to the size of the partition (x-systemd.growfs). Without -i and -b a small one gets
# blocks of 1 KiB, which it would keep for good
M=$(( $(du -sm "$W" | cut -f1) + 48 )); rm -f "$O"
mkfs.ext4 -q -L "$N" -b 4096 -i 16384 -J size=16 -O ^metadata_csum_seed,^orphan_file -d "$W" "$O" "${M}M"
e2fsck -fn "$O" > /dev/null 2>&1; ls -lh "$O"
