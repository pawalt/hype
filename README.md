# Hype - Cloud Hypervisor VM Launcher

A Go-based launcher for cloud-hypervisor VMs with networking and virtiofs support.

## Prerequisites

Install cloud-hypervisor and virtiofsd:

```bash
wget https://github.com/cloud-hypervisor/cloud-hypervisor/releases/download/v48.0/cloud-hypervisor
chmod +x cloud-hypervisor
sudo mv cloud-hypervisor /usr/local/bin/
wget https://github.com/cloud-hypervisor/cloud-hypervisor/releases/download/v48.0/ch-remote
chmod +x ch-remote
sudo mv ch-remote /usr/local/bin/

wget https://gitlab.com/-/project/21523468/uploads/0298165d4cd2c73ca444a8c0f6a9ecc7/virtiofsd-v1.13.2.zip
unzip virtiofsd-v1.13.2.zip -d virtiofs
sudo mv virtiofs/target/x86_64-unknown-linux-musl/release/virtiofsd /usr/local/bin
rm -rf virtiofs*
```

Download the kernel:

```bash
wget https://github.com/cloud-hypervisor/linux/releases/download/ch-release-v6.12.8-20250613/vmlinux-x86_64
```

## Setup

Create the root filesystem and initramfs:

```bash
./create-docker-root.sh      # Creates Ubuntu 22.04 rootfs with iproute2, curl, ping
./create-busybox-initramfs.sh # Creates initramfs with DNS configured (8.8.8.8)
```

## Usage

Launch the VM:

```bash
go run main.go launch
# or simply
go run main.go
```

Stop the VM (from another terminal):

```bash
go run main.go stop
```

## Networking

The VM is automatically configured with:
- Bridge: `vmbr0` at `10.30.0.1/24`
- VM IP: `10.30.0.2`
- Gateway: `10.30.0.1`
- NAT to host's default interface
- DNS: `8.8.8.8`

## Example

```
$ go run main.go launch
Created bridge vmbr0
Added IP 10.30.0.1/24 to vmbr0
Added NAT rule for vmbr0 -> eth0
Deleted existing tap interface tap0
Created tap interface tap0
Attached tap0 to vmbr0
Started virtiofsd (PID: 12345)
Started cloud-hypervisor (PID: 12346)

# Inside VM:
root@10:/# apt update
Hit:1 http://security.ubuntu.com/ubuntu jammy-security InRelease
Hit:2 http://archive.ubuntu.com/ubuntu jammy InRelease
Hit:3 http://archive.ubuntu.com/ubuntu jammy-updates InRelease
Hit:4 http://archive.ubuntu.com/ubuntu jammy-backports InRelease
Reading package lists... Done
Building dependency tree... Done
Reading state information... Done
25 packages can be upgraded. Run 'apt list --upgradable' to see them.

root@10:/# ping -c 2 8.8.8.8
PING 8.8.8.8 (8.8.8.8) 56(84) bytes of data.
64 bytes from 8.8.8.8: icmp_seq=1 ttl=117 time=2.34 ms
64 bytes from 8.8.8.8: icmp_seq=2 ttl=117 time=2.28 ms
```

## Features

- Automatic bridge and NAT setup (idempotent)
- Tap interface management
- Virtiofs shared filesystem at `/srv/ch-rootfs`
- Clean shutdown via control socket
- Full internet connectivity from VM

## to get full tty

once you're in, run:

```
setsid sh -c 'exec </dev/ttyS0 >/dev/ttyS0 2>&1; exec /bin/sh -l'
```