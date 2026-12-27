#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# build.sh OUT.html – hub-phone and its page as one file, some 3 MB, for a program that shows it in a web view.
# Needs the wasm32 target and wasm-bindgen-cli 0.2.130.
set -e; [ $# = 1 ] || { sed -n '3,4p' "$0"; exit 1; }
O=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); cd "$(dirname "$0")"; D=${CARGO_TARGET_DIR:-$PWD/../target}
(cd .. && cargo build --release -p hub-phone --target wasm32-unknown-unknown --target-dir "$D") >&2
wasm-bindgen --target web --no-typescript --out-dir "$D/phone" "$D/wasm32-unknown-unknown/release/hub_phone.wasm" >&2
python3 - "$D/phone" "$O" <<'P'
import base64, gzip, re, sys
d, out = sys.argv[1:]
glue = open(d + '/hub_phone.js').read()
glue = re.sub(r'^export \{.*$', '', glue, flags=re.M); glue = re.sub(r'^export (default )?', '', glue, flags=re.M)
glue = glue.replace("new URL('hub_phone_bg.wasm', import.meta.url)", 'undefined') + '\nreturn { init: __wbg_init, Phone };\n'
wasm = base64.b64encode(gzip.compress(open(d + '/hub_phone_bg.wasm', 'rb').read(), 9, mtime=0)).decode()
page = open('page.js').read().replace('/*GLUE*/', glue).replace("/*WASM*/''", f"'{wasm}'")
assert '</script' not in page
open(out, 'w').write(open('index.html').read().replace('/*PROGRAM*/', page))
P
echo "$O $(wc -c < "$O") bytes"
