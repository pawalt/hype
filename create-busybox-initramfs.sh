WORK=/tmp/ch-initrd
sudo rm -rf "$WORK" && mkdir -p "$WORK"/{bin,proc,sys,dev,new_root}

# ⚠️  Use x86_64 static busybox (NOT i686)
curl -L -o "$WORK/bin/busybox" https://busybox.net/downloads/binaries/1.35.0-x86_64-linux-musl/busybox
chmod +x "$WORK/bin/busybox"

for a in sh mount mkdir mknod switch_root; do ln -s /bin/busybox "$WORK/bin/$a"; done

cat >"$WORK/init" <<"INIT"
#!/bin/sh
set -eu
mount -t devtmpfs devtmpfs /dev || mkdir -p /dev
[ -e /dev/console ] || mknod -m 600 /dev/console c 5 1
[ -e /dev/null ]    || mknod -m 666 /dev/null c 1 3
mount -t proc none /proc
mount -t sysfs none /sys

mkdir -p /new_root
mount -t virtiofs rootfs /new_root

mkdir -p /new_root/{proc,sys,dev,etc}
mount --move /proc /new_root/proc
mount --move /sys  /new_root/sys
mount --move /dev  /new_root/dev

echo "nameserver 8.8.8.8" > /new_root/etc/resolv.conf

if [ -x /new_root/sbin/init ]; then
    exec switch_root /new_root /sbin/init
elif [ -x /new_root/usr/bin/bash ]; then
    exec switch_root /new_root /usr/bin/bash
else
    echo "[init] no /sbin/init or /usr/bin/bash found in rootfs"
    exec sh
fi
INIT
chmod +x "$WORK/init"

( cd "$WORK" && find . -print0 | cpio --null -ov --format=newc | gzip -9 > /tmp/initramfs-virtiofs.cpio.gz )
