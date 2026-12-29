{preamble}cd {directory}
state={config_path}
old_hash=
had_config=0
if $PRIV test -L "$state"; then
  echo 'refusing symlink Authelia configuration' >&2
  exit 2
fi
if $PRIV test -e "$state"; then
  had_config=1
  old_hash=$($PRIV sha256sum -- "$state" | awk '{print $1}')
fi
$PRIV mkdir -p -- {state_directory}
$PRIV env AUTHELIA_RENDER_ONLY=1 ./deploy.sh
$PRIV chown {owner} -- "$state"
$PRIV chmod 0600 -- "$state"
new_hash=$($PRIV sha256sum -- "$state" | awk '{print $1}')
if [ "$had_config" -eq 0 ] || [ "$old_hash" != "$new_hash" ]; then
  printf '%s\n' {changed_marker}
else
  printf '%s\n' {unchanged_marker}
fi
