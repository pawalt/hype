IMG=ubuntu:22.04                       # change as needed
ROOT=/srv/ch-rootfs

mkdir -p "$ROOT"
# Create a stopped container from the image
cid=$(docker create "$IMG")
# Export its merged filesystem into ROOT
docker export "$cid" | sudo tar -C "$ROOT" -xpf -
docker rm "$cid"

# Optional: ensure basic mountpoints
sudo mkdir -p "$ROOT"/{proc,sys,dev,run}
