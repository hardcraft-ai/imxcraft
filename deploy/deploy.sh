#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# deploy.sh root@board [profile.json] – builds for Armv7, installs hubd and monitor-ui as services and mcpd for AI agents.
# The profile says what the board measures; without one the board keeps what it has, or shows the greenhouse built in.
# Agents log in as imxagent with the same keys as root, and that login can run nothing but mcpd.
set -e; cd "$(dirname "$0")/.."; T=armv7-unknown-linux-musleabihf
# TLS of hub-link has some C and assembler: any clang does but Xcode's (then CC_armv7_unknown_linux_musleabihf=…/llvm/bin/clang)
export CC_armv7_unknown_linux_musleabihf="${CC_armv7_unknown_linux_musleabihf:-clang}" CFLAGS_armv7_unknown_linux_musleabihf="--target=$T -ffreestanding"
cargo build --release -p hubd -p monitor-ui -p mcpd -p sensor-link -p hub-link -p nfc-tags -p hubctl -p updater --target $T
D=${CARGO_TARGET_DIR:-target}/$T/release
scp -q "$D/hubd" "$D/monitor-ui" "$D/mcpd" "$D/sensor-link" "$D/hub-link" "$D/imxcraft-update" "$D/nfc-tags" "$D/hubctl" deploy/*.service "$1:/tmp/"
if [ -n "$2" ]; then scp -q "$2" "$1:/tmp/profile.json"; fi
ssh "$1" 'set -e; cd /tmp
id imxagent >/dev/null 2>&1 || useradd --system --create-home --shell /bin/sh imxagent
install -d -m 700 -o imxagent -g imxagent /home/imxagent/.ssh
sed "s|^|restrict,command=\"/usr/local/bin/mcpd\" |" /root/.ssh/authorized_keys > /home/imxagent/.ssh/authorized_keys
chown imxagent:imxagent /home/imxagent/.ssh/authorized_keys; chmod 600 /home/imxagent/.ssh/authorized_keys
for s in hubd monitor-ui sensor-link hub-link nfc-tags imxcraft-update; do install -m 644 $s.service /etc/systemd/system/; done
systemctl daemon-reload; systemctl mask -q --now getty@tty1
systemctl stop nfc-tags imxcraft-update monitor-ui sensor-link hub-link hubd 2>/dev/null || true
# the programs live in /opt/imxcraft/releases, one directory for each version; /usr/local/bin leads to the one in use
install -D -m 755 imxcraft-update /usr/local/sbin/imxcraft-update
install -m 755 nfc-tags hubctl /usr/local/bin/
chmod 755 hubd monitor-ui mcpd sensor-link hub-link
imxcraft-update local --number "'"$(git rev-list --count HEAD 2>/dev/null || echo 0)"'" "'"$(git describe --always --dirty 2>/dev/null || echo local)"'" hubd monitor-ui mcpd sensor-link hub-link
for p in hubd monitor-ui mcpd sensor-link hub-link; do ln -sfn /opt/imxcraft/current/bin/$p /usr/local/bin/$p; done
rm -f hubd monitor-ui mcpd sensor-link hub-link imxcraft-update nfc-tags hubctl nfc-tags.service hubd.service monitor-ui.service sensor-link.service hub-link.service imxcraft-update.service
if [ -f profile.json ]; then hubd=/usr/local/bin/hubd; $hubd --check profile.json; install -D -m 644 profile.json /etc/imxcraft/profile.json; rm profile.json; fi
systemctl enable -q --now hubd monitor-ui sensor-link hub-link nfc-tags imxcraft-update; sleep 1; systemctl is-active hubd monitor-ui'
