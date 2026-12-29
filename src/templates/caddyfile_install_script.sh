{preamble}
dir={directory}
etc={etc}
lock={lock}
if $PRIV test -L "$etc"; then
  echo 'refusing symlink Caddy config directory' >&2
  exit 2
fi
if $PRIV test -L "$dir/Caddyfile"; then
  echo 'refusing symlink staged Caddyfile' >&2
  exit 2
fi
if $PRIV test -L "$etc/Caddyfile"; then
  echo 'refusing symlink live Caddyfile' >&2
  exit 2
fi
if [ ! -f "$dir/Caddyfile" ]; then
  echo 'bundle is missing Caddyfile' >&2
  exit 2
fi
$PRIV mkdir -p -- "$etc"
if $PRIV test -L "$etc"; then
  echo 'refusing symlink Caddy config directory' >&2
  exit 2
fi
$PRIV env DOCKER="$DOCKER" PRIV="$PRIV" flock "$lock" sh -s -- "$etc" "$dir" <<'CADDY_LOCK'
{inner}
CADDY_LOCK
