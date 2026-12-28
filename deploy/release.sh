#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# release.sh KEY PRODUCT VERSION OUT.imxup ["what is new, Finnish" "…, English"] – builds for Armv7 and signs one update package.
# KEY comes from `imxcraft-update keys DIR` and never leaves your own machine. The number that must grow is the number of commits;
# NUMBER= overrides it. A package is made from committed work only. Beside it: OUT.cdx.json, what the programs are made of.
set -e; cd "$(dirname "$0")/.."; T=armv7-unknown-linux-musleabihf; : "${4:?KEY PRODUCT VERSION OUT}"
[ -n "$ALLOW_DIRTY" ] || [ -z "$(git status --porcelain)" ] || { echo "there are changes that are not committed"; exit 1; }
export CC_armv7_unknown_linux_musleabihf="${CC_armv7_unknown_linux_musleabihf:-clang}" CFLAGS_armv7_unknown_linux_musleabihf="--target=$T -ffreestanding"
cargo build --release -p hubd -p monitor-ui -p mcpd -p sensor-link -p hub-link --target $T
cargo build --release -p updater
D=${CARGO_TARGET_DIR:-target}; B=$D/$T/release
"$D/release/imxcraft-update" pack "$4" --key "$1" --product "$2" --number "${NUMBER:-$(git rev-list --count HEAD)}" --version "$3" --notes-fi "$5" --notes-en "${6:-$5}" \
  "$B/hubd" "$B/monitor-ui" "$B/mcpd" "$B/sensor-link" "$B/hub-link"
python3 tools/bom.py make "$(dirname "$4")" "$(basename "$4" .imxup)=$PWD@$T:hubd,monitor-ui,mcpd,sensor-link,hub-link"
