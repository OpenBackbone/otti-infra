set -eu
etc=$1
dir=$2
cd "$dir"
if [ -f "$etc/Caddyfile" ] && cmp -s -- "$etc/Caddyfile" "$dir/Caddyfile"; then
  exit 0
fi
umask 022
candidate=$(mktemp -- "$etc/.ingress.XXXXXX")
cleanup() {
  if [ -n "${candidate:-}" ]; then $PRIV rm -f -- "$candidate"; fi
}
trap cleanup EXIT
$PRIV cp -- "$dir/Caddyfile" "$candidate"
$PRIV chmod 0644 -- "$candidate"
image=$($DOCKER inspect caddy --format '{{.Image}}' 2>/dev/null || true)
if [ -z "$image" ] && [ -f .env ]; then
  image=$(sed -n 's/^CADDY_IMAGE=//p' .env 2>/dev/null | head -n 1 | tr -d '\r')
  image=$(printf '%s' "$image" | tr -d '"\047')
fi
if [ -z "$image" ]; then
  image=caddy:latest
fi
$DOCKER run --rm --network host --entrypoint caddy -v "$etc:/etc/caddy:ro" "$image" validate --config "/etc/caddy/${candidate##*/}" --adapter caddyfile >&2
$DOCKER exec caddy caddy reload --config "/etc/caddy/${candidate##*/}" --adapter caddyfile
$PRIV mv -f -- "$candidate" "$etc/Caddyfile"
$PRIV chmod 0644 -- "$etc/Caddyfile"
candidate=""