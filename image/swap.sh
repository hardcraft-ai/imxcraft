#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# swap.sh root.tar – on a running board: puts a lean root (lean.sh) in the place of the one that runs, over any network and without a cable.
# The old one stays in /old until somebody removes it. swap.sh --back puts it in place again. Then the board starts again.
# What makes the board itself comes along: names, keys, network, what was paired. A power cut between the moves (well under a second)
# leaves a board that has to be written over USB.
set -e
KEEP="etc/imxcraft/name etc/imxcraft/product etc/imxcraft/remote etc/imxcraft/update.pub etc/imxcraft/tags.key etc/imxcraft/log-units etc/imxcraft/profile.json
 etc/default/hub-link etc/hostname etc/machine-id etc/wpa_supplicant etc/dropbear root/.ssh/authorized_keys var/lib/imxcraft opt/imxcraft
 usr/local/bin/hubd usr/local/bin/monitor-ui usr/local/bin/mcpd usr/local/bin/sensor-link usr/local/bin/hub-link usr/local/bin/nfc-tags usr/local/bin/hubctl usr/local/sbin/imxcraft-update
 home/imxagent/.ssh/authorized_keys $(cd / && ls etc/systemd/system/hubd.service etc/systemd/system/monitor-ui.service etc/systemd/system/sensor-link.service etc/systemd/system/hub-link.service etc/systemd/system/nfc-tags.service etc/systemd/system/imxcraft-update.service 2>/dev/null)
 $(cd / && for u in hubd monitor-ui sensor-link hub-link nfc-tags imxcraft-update; do ls etc/systemd/system/multi-user.target.wants/$u.service; done 2>/dev/null)"
# BusyBox on its own file system and without libraries: works while everything else moves. Its own shell answers "busybox" without a path
B=/tmp/busybox.swap; for b in "$(command -v busybox)" /bin/busybox /usr/bin/busybox; do case $b in /*) [ -f "$b" ] && break ;; esac; done; cp "$b" $B
DIRS="bin sbin lib usr etc var root home opt boot vmlinuz initrd.img"
if [ "$1" = --back ]; then [ -d /old/usr ] || { echo "no /old"; exit 1; }; N=/old; O=/lean.failed
else
  [ ! -e /old ] || { echo "/old is there from an earlier swap: remove it first"; exit 1; }
  N=/new; O=/old; rm -rf /new; mkdir /new; tar xf "$1" -C /new
  for k in $KEEP; do [ -e "/$k" ] || [ -L "/$k" ] || continue; mkdir -p "/new/$(dirname "$k")"; rm -rf "/new/$k"; cp -a "/$k" "/new/$k"; done
  # numbers of users may differ between the two
  chown -R 990:990 /new/home/imxagent; chmod 700 /new/home/imxagent /new/home/imxagent/.ssh 2>/dev/null || true
  [ -x /new/usr/lib/systemd/systemd ] && [ -s "/new/boot/$(basename "$(readlink /new/vmlinuz)")" ] && [ -s /new/root/.ssh/authorized_keys ] || { echo "the new root is not whole"; exit 1; }
fi
mkdir -p $O; sync; cat > /run/swap.go <<X
for d in $DIRS; do [ ! -e /\$d ] && [ ! -L /\$d ] || $B mv /\$d $O/\$d; [ ! -e $N/\$d ] && [ ! -L $N/\$d ] || $B mv $N/\$d /\$d; done
$B rm -rf /new; $B rmdir $N; $B sync; $B sleep 1; $B reboot -f
X
echo "swapping, the board starts again"; (trap "" HUP; exec $B sh /run/swap.go) < /dev/null > /dev/null 2>&1 &
sleep 1
