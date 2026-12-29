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
dir=/opt/homelab/ingress/traefik
if ! $PRIV test -d "$dir"; then
  exit 0
fi
umask 022
$PRIV tar -C "$dir" --exclude='./.env' --exclude='./.stage.*' -cf - .
