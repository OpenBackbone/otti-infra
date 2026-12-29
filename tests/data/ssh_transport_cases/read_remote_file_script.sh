set -eu
INVOKER_UID=$(id -u)
INVOKER_GID=$(id -g)
if [ "$(id -u)" -eq 0 ]; then
  PRIV=
else
  PRIV=sudo
fi
if [ "$(id -u)" -eq 0 ] || docker info >/dev/null 2>&1; then
  DOCKER=docker
else
  DOCKER="sudo docker"
fi
if [ "0" = 1 ] && [ "$(id -u)" -ne 0 ]; then
  DOCKER="sudo docker"
fi
path=/opt/homelab/workloads/demo/.env
if $PRIV test -f "$path"; then
  $PRIV cat -- "$path"
else
  exit 3
fi
