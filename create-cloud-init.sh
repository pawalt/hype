#!/usr/bin/env bash
set -ex

rm -f /tmp/ubuntu-cloudinit.img
mkdosfs -n CIDATA -C /tmp/ubuntu-cloudinit.img 8192
mcopy -oi /tmp/ubuntu-cloudinit.img - ::user-data <<'EOF'
#cloud-config
users:
  - name: cloud
    passwd: $6$7125787751a8d18a$sHwGySomUA1PawiNFWVCKYQN.Ec.Wzz0JtPPL1MvzFrkwmop2dq7.4CYf03A5oemPQ4pOFCCrtCelvFBEle/K.
    sudo: ALL=(ALL) NOPASSWD:ALL
    lock_passwd: False
    inactive: False
    shell: /bin/bash

ssh_pwauth: True
EOF
mcopy -oi /tmp/ubuntu-cloudinit.img - ::meta-data <<EOF
instance-id: cloud
local-hostname: cloud
EOF
mcopy -oi /tmp/ubuntu-cloudinit.img - ::network-config <<EOF
version: 2
ethernets:
  ens4:
    match:
       macaddress: 12:34:56:78:90:ab
    addresses: [192.168.249.2/24]
    gateway4: 192.168.249.1
EOF