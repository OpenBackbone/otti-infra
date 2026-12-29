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
umask 077
path=/data/demo/.env
parent=/data/demo
if $PRIV test -L "$parent"; then
  echo 'refusing symlink parent directory' >&2
  exit 2
fi
if $PRIV test -L "$path"; then
  echo 'refusing symlink destination path' >&2
  exit 2
fi
$PRIV mkdir -p -- "$parent"
if $PRIV test -L "$parent"; then
  echo 'refusing symlink parent directory' >&2
  exit 2
fi
tmp=$($PRIV mktemp -- "$parent/.tmp.XXXXXX")
cleanup() { $PRIV rm -f -- "$tmp"; }
trap cleanup EXIT
$PRIV chmod 0600 -- "$tmp"
$PRIV sh -c 'cat > "$1"' _ "$tmp"
if [ "$INVOKER_UID" -ne 0 ]; then
  $PRIV chown "$INVOKER_UID:$INVOKER_GID" -- "$tmp"
fi
$PRIV mv -f -- "$tmp" "$path"
trap - EXIT
