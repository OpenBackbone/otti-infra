{preamble}
root={remote_root}
workloads_root={workloads_root}
dir={directory}
data_root={data_root}
data={data_directory}
bundle_name={bundle_name}
workloads_name={workloads_name}
contains_entry() {
  saved_ifs=$IFS
  IFS='
'
  set -f
  for entry in $1; do
    if [ "$entry" = "$2" ]; then
      IFS=$saved_ifs
      set +f
      return 0
    fi
  done
  IFS=$saved_ifs
  set +f
  return 1
}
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
if $PRIV test -d "$workloads_root"; then
  listing=$($PRIV ls -A "$workloads_root") || {
    echo 'cannot inspect bundle directory' >&2
    exit 2
  }
  if contains_entry "$listing" "$bundle_name"; then
    bundle_exists=1
  fi
elif $PRIV test -d "$root"; then
  listing=$($PRIV ls -A "$root") || {
    echo 'cannot inspect bundle directory' >&2
    exit 2
  }
  if contains_entry "$listing" "$workloads_name"; then
    echo 'cannot inspect bundle directory' >&2
    exit 2
  fi
  bundle_exists=
else
  echo 'cannot inspect bundle directory' >&2
  exit 2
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
