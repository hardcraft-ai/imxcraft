#!/bin/sh
# deploy.sh root@board – builds for Armv7 and installs hubd and monitor-ui as services
set -e; cd "$(dirname "$0")/.."; T=armv7-unknown-linux-musleabihf
cargo build --release -p hubd -p monitor-ui --target $T
D=${CARGO_TARGET_DIR:-target}/$T/release
scp -q "$D/hubd" "$D/monitor-ui" "$1:/tmp/"; scp -q deploy/*.service "$1:/etc/systemd/system/"; scp -q deploy/hubctl.py "$1:/usr/local/bin/hubctl"
ssh "$1" 'systemctl stop monitor-ui hubd 2>/dev/null; chmod +x /usr/local/bin/hubctl; mv /tmp/hubd /tmp/monitor-ui /usr/local/bin/; systemctl daemon-reload; systemctl mask -q --now getty@tty1; systemctl enable -q --now hubd monitor-ui; sleep 1; systemctl is-active hubd monitor-ui'
