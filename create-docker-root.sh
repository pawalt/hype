IMG=ubuntu:22.04                       # change as needed
ROOT=/srv/ch-rootfs

mkdir -p "$ROOT"

# Start a container and install iproute2, curl, and ping
cid=$(docker run -d "$IMG" sleep infinity)
docker exec "$cid" apt-get update
docker exec "$cid" apt-get install -y iproute2 curl iputils-ping dumb-init

# Export its merged filesystem into ROOT
docker export "$cid" | sudo tar -C "$ROOT" -xpf -

# Stop and remove container
docker stop "$cid"
docker rm "$cid"

# Optional: ensure basic mountpoints
sudo mkdir -p "$ROOT"/{proc,sys,dev,run}
