{preamble}
dir={directory}
etc={etc}
lock={lock}
if $PRIV test -L "$etc" || $PRIV test -L "$dir/Caddyfile" || $PRIV test -L "$etc/Caddyfile"; then
  echo 'refusing symlink Caddy config path' >&2
  exit 2
fi
if [ ! -f "$dir/Caddyfile" ]; then
  echo 'bundle is missing Caddyfile' >&2
  exit 2
fi
$PRIV env DOCKER="$DOCKER" PRIV="$PRIV" flock "$lock" sh -s -- "$etc" "$dir" <<'CADDY_RELOAD'
{inner}
CADDY_RELOAD
