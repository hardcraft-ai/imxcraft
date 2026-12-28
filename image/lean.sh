#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# lean.sh LEAN_DIR LEAN_CONF OUT_DIR – runs on the finished Debian of a board (stage2.sh, or by hand on a board) and collects from it a
# root with only what is named: programs, the libraries they load, units, kernel modules. Nothing is removed from Debian and nothing is
# built again: every file is Debian's own, so Debian's security notices still tell what concerns it.
# OUT_DIR gets root.tar, packages.txt and sbom.cdx.json: the packages that at least one file came from.
set -euo pipefail
L=$(cd "$1" && pwd); CONF=$2; OUT=$3; R=$OUT/root; export LC_ALL=C PATH=/usr/sbin:/usr/bin:/sbin:/bin:/usr/local/sbin:/usr/local/bin
PROGRAMS=; FILES=; MODULES=; USERS=; UNITS=; APPLETS=; LIBRARIES=; EXCLUDE=
. "$L/lean.conf"; . "$CONF"
rm -rf "$R"; mkdir -p "$R"/{usr/{bin,sbin,lib},etc,var/{lib,log/journal,tmp,cache},proc,sys,dev,run,tmp,root,home,boot,mnt}; chmod 700 "$R/root"; chmod 1777 "$R/tmp" "$R/var/tmp"
for d in bin sbin lib; do ln -s usr/$d "$R/$d"; done; ln -s /run "$R/var/run"
V=$(readlink /vmlinuz); V=${V#*vmlinuz-}
# One path, as itself or through its links, at the place where it really is
add() {
  local p=$1 t
  case $p in /bin/*|/sbin/*|/lib/*) p=/usr$p;; esac
  [ -e "$p" ] || [ -L "$p" ] || { echo "missing: $p"; exit 1; }
  set -f; for t in $EXCLUDE; do case $p in $t) set +f; return 0;; esac; done; set +f
  if [ -d "$p" ] && [ ! -L "$p" ]; then find "$p" \( -type f -o -type l \) | while read -r t; do add "$t"; done; return; fi
  [ ! -e "$R$p" ] && [ ! -L "$R$p" ] || return 0
  mkdir -p "$R$(dirname "$p")"; cp -a "$p" "$R$p"; echo "$p" >> "$OUT/list"
  if [ -L "$p" ]; then t=$(readlink "$p"); case $t in /dev/*|/run/*|/proc/*) return 0;; /*) ;; *) t=$(dirname "$p")/$t;; esac; t=$(realpath -sm "$t"); [ ! -e "$t" ] || add "$t"; fi
}
: > "$OUT/list"
for p in $PROGRAMS; do f=$(command -v "$p") || { echo "no program: $p"; exit 1; }; add "$f"; done
for f in $FILES; do add "$f"; done
[ ! -f /root/.ssh/authorized_keys ] || { add /root/.ssh/authorized_keys; chmod 700 "$R/root/.ssh"; }
for u in $UNITS; do for d in /etc/systemd/system /usr/lib/systemd/system; do [ ! -e "$d/$u" ] || { add "$d/$u"; break; }; done; for d in /usr/lib/systemd/system /etc/systemd/system; do [ ! -d "$d/$u.d" ] || add "$d/$u.d"; done; done
# Libraries: what the loader says, and what is opened only when needed
D=/usr/lib/$(dpkg-architecture -qDEB_HOST_MULTIARCH 2>/dev/null || basename "$(dirname "$(find /usr/lib -maxdepth 2 -name 'libc.so.6' | head -1)")")
for l in $LIBRARIES; do add "$D/$l"; done
while read -r f; do [ -f "$f" ] && [ ! -L "$f" ] && head -c4 "$f" | grep -q ELF || continue; { ldd "$f" 2>/dev/null || true; } | awk '$2=="=>"{print $3} $1~/^\//{print $1}'; done < "$OUT/list" | sort -u > "$OUT/libs"
while read -r l; do add "$l"; done < "$OUT/libs"
# Kernel, its modules by name with what they need, start files
for f in "/boot/vmlinuz-$V" "/boot/initrd.img-$V" /vmlinuz /initrd.img /boot/extlinux/extlinux.conf $(ls /boot/*.dtb); do add "$f"; done
for m in $MODULES; do modprobe -S "$V" --show-depends "$m" > "$OUT/dep" 2>/dev/null || { echo "no module: $m"; exit 1; }; awk '/^insmod/{print $2}' "$OUT/dep"; done | sort -u > "$OUT/modules"
while read -r f; do add "$(realpath -s "$f")"; done < "$OUT/modules"
cp "/lib/modules/$V"/modules.{builtin,builtin.modinfo,order} "$R/usr/lib/modules/$V/"; depmod -b "$R" "$V" 2>/dev/null
# Units that were turned on, as far as they came along
for d in /etc/systemd/system /usr/lib/systemd/system; do
  find $d -type l -path '*.wants/*' | while read -r l; do n=$(basename "$l"); b=$(sed 's/@[^.]*\./@./' <<< "$n")
    if [ -e "$R/etc/systemd/system/$b" ] || [ -e "$R/usr/lib/systemd/system/$b" ]; then mkdir -p "$R$(dirname "$l")"; cp -a "$l" "$R$l"; fi; done
done
# BusyBox is one file; only the names that are used
add "$(command -v busybox)"; B=$(command -v busybox); B=${B#/bin/}; B=${B#/usr/bin/}
busybox --list > "$OUT/applets"
for a in $APPLETS; do grep -qxF -- "$a" "$OUT/applets" || { echo "BusyBox has no $a"; exit 1; }; [ -e "$R/usr/bin/$a" ] || [ -L "$R/usr/bin/$a" ] || [ -e "$R/usr/sbin/$a" ] || ln -s "$B" "$R/usr/bin/$a"; done
for a in reboot poweroff halt; do ln -sf ../bin/systemctl "$R/usr/sbin/$a"; done; ln -sfn ../lib/systemd/systemd "$R/usr/sbin/init"
# People: root without a password, and those that services run as
for u in root $USERS; do grep "^$u:" /etc/passwd || { echo "no user: $u" >&2; exit 1; }; done | sed 's#:[^:]*sh$#:/bin/sh#' > "$R/etc/passwd"
(umask 077; for u in root $USERS; do grep "^$u:" /etc/shadow || true; done > "$R/etc/shadow")
printf '/bin/sh\n' > "$R/etc/shells"; printf 'passwd: files\ngroup: files\nshadow: files\nhosts: files dns\n' > "$R/etc/nsswitch.conf"
# the AI agent's login of deploy.sh, which cannot make it without useradd
echo 'imxagent:x:990:990::/home/imxagent:/bin/sh' >> "$R/etc/passwd"; echo 'imxagent:*:20000::::::' >> "$R/etc/shadow"; grep -v ^imxagent: /etc/group > "$R/etc/group"; echo 'imxagent:x:990:' >> "$R/etc/group"; install -d -m 700 -o 990 -g 990 "$R/home/imxagent"
# files of every lean image, then the board's own
for d in "$L/files" "$(dirname "$CONF")/lean-files"; do [ ! -d "$d" ] || (cd "$d" && find . -type f -o -type l) | while read -r f; do mkdir -p "$R/$(dirname "$f")"; rm -f "$R/$f"; cp -d --preserve=mode "$d/$f" "$R/$f"; done; done
for u in ${ENABLE:-}; do mkdir -p "$R/etc/systemd/system/multi-user.target.wants"; ln -sf "../$u" "$R/etc/systemd/system/multi-user.target.wants/$u"; done
: > "$R/etc/machine-id"; ldconfig -r "$R"
# What it is made of
{ cat "$OUT/list"; } | sort -u | while read -r f; do echo "$f"; case $f in /usr/bin/*|/usr/sbin/*|/usr/lib/*) echo "${f#/usr}";; esac; done | { xargs dpkg -S 2>/dev/null || true; } | grep -v '^diversion' | sed 's/: .*//; s/, /\n/g; s/:[a-z0-9]*$//' | sort -u > "$OUT/names"
xargs dpkg-query -W -f '${Package} ${Version} ${source:Package} ${source:Version}\n' < "$OUT/names" > "$OUT/packages.txt"
{ printf '{"bomFormat":"CycloneDX","specVersion":"1.5","version":1,"metadata":{"component":{"type":"operating-system","name":"%s"}},"components":[' "$(cat /etc/hostname)"
  awk '{v=$2; gsub(/\+/,"%2B",v); gsub(/:/,"%3A",v); printf "%s{\"type\":\"library\",\"name\":\"%s\",\"version\":\"%s\",\"purl\":\"pkg:deb/debian/%s@%s?arch=armhf&distro=debian-13\"}", (NR>1?",":""), $1, $2, $1, v}' "$OUT/packages.txt"; printf ']}\n'; } > "$OUT/sbom.cdx.json"
install -D -m 644 "$OUT/packages.txt" "$R/etc/imxcraft/packages"
# Nothing may ask for a library that is not there
while read -r f; do [ -f "$R$f" ] && [ ! -L "$R$f" ] && head -c4 "$R$f" | grep -q ELF || continue; case $f in *.ko*|/usr/lib/firmware/*|*/systemd/libsystemd-*) continue;; esac; chroot "$R" "$(basename "$(find "$R/usr/lib" -maxdepth 1 -name 'ld-linux*' | head -1)" | sed 's#^#/usr/lib/#')" --list "$f" 2>&1 | grep -E 'not found|cannot open' | grep -v 'not a dynamic' | sed "s#^#$f: #" || true; done < "$OUT/list" > "$OUT/missing"
[ ! -s "$OUT/missing" ] || { cat "$OUT/missing"; exit 1; }
tar cf "$OUT/root.tar" --numeric-owner -C "$R" .
echo "lean root: $(du -sm --apparent-size "$R" | cut -f1) MB, $(find "$R" -type f | wc -l) files, $(wc -l < "$OUT/packages.txt") packages of $(dpkg-query -W | wc -l), $(wc -l < "$OUT/modules") kernel modules of $(find "/lib/modules/$V/" -name '*.ko*' | wc -l)"
