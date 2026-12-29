{preamble}
root={remote_root}
workloads_root={workloads_root}
dir={directory}
data_root={data_root}
data={data_directory}
if $PRIV test -L "$root"; then
  echo 'refusing symlink remote root directory' >&2
  exit 2
fi
if $PRIV test -L "$workloads_root"; then
  echo 'refusing symlink workloads directory' >&2
  exit 2
fi
if $PRIV test -L "$dir"; then
  echo 'refusing symlink bundle directory' >&2
  exit 2
fi
if $PRIV test -L "$data_root"; then
  echo 'refusing symlink data root directory' >&2
  exit 2
fi
if $PRIV test -L "$data"; then
  echo 'refusing symlink data directory' >&2
  exit 2
fi
bundle_exists=
if $PRIV test -e "$dir"; then
  bundle_exists=1
else
  inspect_status=$?
  if [ "$inspect_status" -ne 1 ]; then
    echo 'cannot inspect bundle directory' >&2
    exit 2
  fi
fi
if [ -n "$bundle_exists" ]; then
  compose_file=
  if $PRIV test -f "$dir/{primary_compose_file}"; then
    compose_file={primary_compose_file}
  elif $PRIV test -f "$dir/{secondary_compose_file}"; then
    compose_file={secondary_compose_file}
  else
    echo 'bundle directory has no compose file' >&2
    exit 2
  fi
  (cd "$dir" && $DOCKER compose -f "$compose_file" down --remove-orphans)
fi
$PRIV rm -rf -- "$dir"
{data_removal}
