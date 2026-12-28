#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# build.sh – the page's WebAssembly into web/ and a static hub-server for x86-64 Linux; prints the program's path.
# Needs both Rust targets, wasm-bindgen-cli 0.2.130 and a clang that knows x86-64 (CLANG, LLVM_AR; Xcode's does not find its own headers here).
set -e; cd "$(dirname "$0")"; T=x86_64-unknown-linux-musl; D=${CARGO_TARGET_DIR:-$PWD/target}
export CC_x86_64_unknown_linux_musl="${CLANG:-clang}" AR_x86_64_unknown_linux_musl="${LLVM_AR:-llvm-ar}"
export CFLAGS_x86_64_unknown_linux_musl="--target=$T -ffreestanding -nostdlibinc -DRING_CORE_NOSTDLIBINC=1"
(cd .. && cargo build --release -p monitor-web --target wasm32-unknown-unknown --target-dir "$D") >&2
wasm-bindgen --target web --no-typescript --out-dir web "$D/wasm32-unknown-unknown/release/monitor_web.wasm" >&2
gzip -9kf web/monitor_web_bg.wasm web/monitor_web.js web/page.js web/map.js web/index.html
cargo build --release --target $T --target-dir "$D" >&2
echo "$D/$T/release/hub-server"
