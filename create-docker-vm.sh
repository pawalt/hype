#!/usr/bin/env bash
set -euxo pipefail

# 1) Serve your root directory via virtiofsd
ROOT=/srv/ch-rootfs   # directory with your unpacked Docker image (or any rootfs)
SOCK=/tmp/vu-virtiofs-rootfs.sock

rm $SOCK || true

# If using the QEMU virtiofsd:
sudo virtiofsd \
  --socket-path="$SOCK" \
  --shared-dir="$ROOT" \
  --cache=auto --sandbox=none --announce-submounts &

# 2) Boot Cloud Hypervisor and point --fs at the socket
KERNEL=./vmlinux-x86_64
INITRD=/tmp/initramfs-virtiofs.cpio.gz   # your tiny initramfs that mounts tag=rootfs

sudo cloud-hypervisor \
  --kernel "$KERNEL" \
  --initramfs "$INITRD" \
  --cmdline "console=ttyS0 rw rootfstype=virtiofs" \
  --fs tag=rootfs,socket=/tmp/vu-virtiofs-rootfs.sock,num_queues=1,queue_size=1024 \
  --serial tty --console off \
  --memory size=2048M,shared=on \
  --cpus boot=4

