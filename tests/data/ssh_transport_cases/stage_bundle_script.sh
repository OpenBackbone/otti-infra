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
umask 022
dir=/opt/homelab/ingress/traefik
if $PRIV test -L "$dir"; then
  echo 'refusing symlink target directory' >&2
  exit 2
fi
$PRIV mkdir -p -- "$dir"
if $PRIV test -L "$dir"; then
  echo 'refusing symlink target directory' >&2
  exit 2
fi
check_rel_path() {
  rel=$1
  [ -n "$rel" ] || {
    echo 'unsafe managed path: empty' >&2; exit 2
  }
  case "$rel" in
    /*|*/|*//*|*\\*)
      echo "unsafe managed path: $rel" >&2; exit 2 ;;
  esac
  remaining=$rel
  prefix=$dir
  while [ -n "$remaining" ]; do
    case "$remaining" in
      */*) segment=${remaining%%/*}; remaining=${remaining#*/} ;;
      *) segment=$remaining; remaining= ;;
    esac
    case "$segment" in
      ''|.|..)
        echo "unsafe managed path: $rel" >&2; exit 2 ;;
    esac
    prefix="$prefix/$segment"
    if $PRIV test -L "$prefix"; then
      echo "refusing symlink in managed path: $rel" >&2
      exit 2
    fi
  done
}
stage=$($PRIV mktemp -d -- "$dir/.stage.XXXXXX")
cleanup() { $PRIV rm -rf -- "$stage"; }
trap cleanup EXIT
$PRIV tar -C "$stage" -xf -
new_list="$stage/.managed-files.new"
old_list="$dir/.managed-files"
$PRIV test -f "$new_list" || {
  echo 'bundle is missing .managed-files.new' >&2
  exit 2
}
new_content=$($PRIV cat -- "$new_list")
if $PRIV test -f "$old_list"; then
  old_content=$($PRIV cat -- "$old_list" || true)
  while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    check_rel_path "$rel"
    if ! printf '%s\n' "$new_content" | grep -Fqx -- "$rel"; then
      $PRIV rm -f -- "$dir/$rel"
    fi
  done <<EOF
$old_content
EOF
fi
while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  check_rel_path "$rel"
  parent=$(dirname -- "$rel")
  $PRIV mkdir -p -- "$dir/$parent"
  $PRIV mv -f -- "$stage/$rel" "$dir/$rel"
done <<EOF
$new_content
EOF
$PRIV mv -f -- "$new_list" "$old_list"
$PRIV chmod 0644 -- "$old_list"
