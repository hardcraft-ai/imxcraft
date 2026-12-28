#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Runs inside the image, on emulated Arm. MODE=base: Debian and the common packages. MODE=board: everything of one board.
set -euo pipefail
[ "$(uname -m)" = armv7l ] && [ -f /image/vars ] || { echo "only for the build machine"; exit 1; }
. /image/vars
export DEBIAN_FRONTEND=noninteractive LC_ALL=C HOME=/root PATH=/usr/sbin:/usr/bin:/sbin:/bin
S=https://snapshot.debian.org/archive
echo "deb $S/debian/$SNAPSHOT/ trixie main non-free-firmware
deb $S/debian/$SNAPSHOT/ trixie-updates main non-free-firmware
deb $S/debian-security/$SNAPSHOT/ trixie-security main non-free-firmware" > /etc/apt/sources.list
printf '#!/bin/sh\nexit 101\n' > /usr/sbin/policy-rc.d; chmod 755 /usr/sbin/policy-rc.d
mkdir -p /etc/dpkg/dpkg.cfg.d; echo 'force-unsafe-io' > /etc/dpkg/dpkg.cfg.d/build
echo 'Acquire::Retries "5"; Acquire::Check-Valid-Until "false"; APT::Install-Recommends "false";' > /etc/apt/apt.conf.d/99build
apt-get -q update
if [ "$MODE" = base ]; then
  apt-get -qy dist-upgrade
  # The release and its updates have different kernels: only the newer one stays
  V=$(readlink /vmlinuz); O=$(dpkg-query -W -f '${Package}\n' 'linux-image-6*' | grep -vx "linux-image-${V#*vmlinuz-}" || true)
  echo "linux-base linux-base/removing-running-kernel boolean false" | debconf-set-selections
  [ -z "$O" ] || apt-get -qy purge $O
  apt-get clean; exit 0
fi

B=/image/board
if [ "$KERNEL" = backports ]; then # the pin keeps image and headers from the same place
  echo "deb $S/debian/$SNAPSHOT/ trixie-backports main non-free-firmware" >> /etc/apt/sources.list; apt-get -q update
  O=$(readlink /vmlinuz); O=${O#*vmlinuz-}
  apt-get -qy install -t trixie-backports linux-image-armmp; apt-get -qy purge "linux-image-$O"
  printf 'Package: src:linux\nPin: release n=trixie-backports\nPin-Priority: 500\n' > /etc/apt/preferences.d/kernel
fi
P=; [ ! -f $B/packages ] || P=$(sed 's/#.*//' $B/packages)
[ -z "$P" ] || apt-get -qy install $P
[ "$LEAN" != yes ] || apt-get -qy install dropbear-bin
V=$(readlink /vmlinuz); V=${V#*vmlinuz-}

# Files only: copying a directory would give its mode to /etc and others
put() { [ -d "$1" ] || return 0; (cd "$1"; find . -type f -o -type l | while read -r f; do mkdir -p "/$(dirname "$f")"; cp -d --preserve=mode "$f" "/$f"; done); }
put /image/common/files; put $B/files; put /image/copy
[ "$DEV_CONSOLE" = yes ] || rm -f /etc/systemd/system/serial-getty@ttyGS0.service.d/login.conf

echo "$HOSTNAME" > /etc/hostname
printf '127.0.0.1 localhost\n127.0.1.1 %s\n::1 localhost\n' "$HOSTNAME" > /etc/hosts
echo "LABEL=$NAME / ext4 noatime,commit=30,x-systemd.growfs 0 1" > /etc/fstab
mkdir -p /etc/imxcraft /boot/extlinux
printf 'NAME=%s\nDTB=%s\nSNAPSHOT=%s\nREVISION="%s"\n' "$NAME" "$DTB" "$SNAPSHOT" "$REVISION" > /etc/imxcraft/image
printf 'PRODUCT="%s"\n' "$PRODUCT" > /etc/default/usb-gadget
if [ -n "$DTB" ]; then /etc/kernel/postinst.d/zz-imxcraft-dtb "$V"; else install -m 644 /image/board.dtb "/boot/$NAME.dtb"; fi
for e in extlinux: previous:.old; do cat > "/boot/extlinux/${e%%:*}.conf" <<X
default debian
timeout 1
label debian
  linux /vmlinuz${e#*:}
  initrd /initrd.img${e#*:}
  fdt /boot/$NAME.dtb
  append root=LABEL=$NAME ro rootwait $CMDLINE
X
done

# Kernel modules through DKMS: built here for this kernel, and on the board for every kernel that apt brings later
if [ -f $B/modules/dkms.conf ]; then
  eval "$(grep -E '^PACKAGE_(NAME|VERSION)=' $B/modules/dkms.conf)"
  cp -r --no-preserve=ownership $B/modules "/usr/src/$PACKAGE_NAME-$PACKAGE_VERSION"
  dkms install -m "$PACKAGE_NAME" -v "$PACKAGE_VERSION" -k "$V" || { cat "/var/lib/dkms/$PACKAGE_NAME/$PACKAGE_VERSION/build/make.log"; exit 1; }
fi
systemctl enable systemd-networkd usb-gadget grow-root serial-getty@ttyGS0 $SERVICES
systemctl disable systemd-networkd-wait-online || true
[ ! -f $B/setup.sh ] || bash $B/setup.sh
put /image/local; [ ! -d /root/.ssh ] || chmod -R go= /root/.ssh
update-initramfs -u -k "$V"

# Nothing that must differ between boards stays in the image: SSH host keys and machine-id are made at the first start
apt-get clean; find /var/lib/apt/lists -type f -delete; find /var/log -type f -delete
rm -f /etc/ssh/ssh_host_* /var/lib/dkms/mok.* /usr/sbin/policy-rc.d /etc/dpkg/dpkg.cfg.d/build /etc/apt/apt.conf.d/99build /var/lib/systemd/random-seed /var/lib/dbus/machine-id
: > /etc/machine-id
for l in /vmlinuz.old /initrd.img.old; do [ -e $l ] || rm -f $l; done
echo "deb http://deb.debian.org/debian trixie main non-free-firmware
deb http://deb.debian.org/debian trixie-updates main non-free-firmware
deb http://security.debian.org/debian-security trixie-security main non-free-firmware" > /etc/apt/sources.list
[ "$KERNEL" != backports ] || echo "deb http://deb.debian.org/debian trixie-backports main non-free-firmware" >> /etc/apt/sources.list
printf 'nameserver 9.9.9.9\nnameserver 1.1.1.1\n' > /etc/resolv.conf
/usr/lib/systemd/systemd-update-done # otherwise the first start rebuilds the library cache, which is slow on a small board
dpkg-query -W -f '${Package} ${Version}\n' > /etc/imxcraft/packages
[ "$(stat -c '%a%u' / /etc /etc/systemd/system /usr/local/bin /boot /root | xargs)" = "7550 7550 7550 7550 7550 7000" ] || { echo "wrong directory modes:"; stat -c '%a %u %n' / /etc /etc/systemd/system /usr/local/bin /boot /root; exit 1; }
[ "$LEAN" != yes ] || bash /image/lean.sh /image/lean $B/lean.conf /var/tmp/lean
