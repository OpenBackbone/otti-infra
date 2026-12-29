{preamble}
dir={directory}
target={target}
if $PRIV test -L "$target"; then
  echo 'refusing symlink Traefik dynamic directory' >&2
  exit 2
fi
$PRIV mkdir -p -- "$target"
if $PRIV test -L "$target"; then
  echo 'refusing symlink Traefik dynamic directory' >&2
  exit 2
fi
if $PRIV test -L "$dir/dynamic"; then
  echo 'refusing symlink staged dynamic directory' >&2
  exit 2
fi
manifest=/data/homelab-ingress/traefik/.managed-files
if $PRIV test -L "$manifest"; then
  echo 'refusing symlink Traefik managed-files manifest' >&2
  exit 2
fi
old_content=
if $PRIV test -f "$manifest"; then
  old_content=$($PRIV cat -- "$manifest" || true)
fi
new_content=
tmp=
cleanup() {
  if [ -n "$tmp" ]; then $PRIV rm -f -- "$tmp"; fi
}
trap cleanup EXIT
for source in "$dir"/dynamic/*.yaml; do
  if [ ! -e "$source" ] && [ ! -L "$source" ]; then continue; fi
  if $PRIV test -L "$source"; then
    echo 'refusing symlink in staged Traefik dynamic files' >&2
    exit 2
  fi
  name=${source##*/}
  case "$name" in
    ''|.*|*[!A-Za-z0-9._-]*)
      echo "unsafe Traefik dynamic file name: $name" >&2
      exit 2 ;;
  esac
  if $PRIV test -L "$target/$name"; then
    echo "refusing symlink in Traefik dynamic dir: $name" >&2
    exit 2
  fi
  tmp=$($PRIV mktemp -- "$target/.$name.XXXXXX")
  $PRIV cp -- "$source" "$tmp"
  $PRIV chmod 0644 -- "$tmp"
  $PRIV mv -f -- "$tmp" "$target/$name"
  tmp=
  new_content="${new_content}${name}
"
done
if [ -n "$old_content" ]; then
  while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    case "$rel" in
      ''|*/*|.*|*[!A-Za-z0-9._-]*)
        echo "unsafe managed Traefik file: $rel" >&2
        exit 2 ;;
    esac
    case "$rel" in
      *.yaml) ;;
      *) continue ;;
    esac
    if ! printf '%s' "$new_content" | grep -Fqx -- "$rel"; then
      if $PRIV test -L "$target/$rel"; then
        echo "refusing symlink in Traefik dynamic dir: $rel" >&2
        exit 2
      fi
      $PRIV rm -f -- "$target/$rel"
    fi
  done <<EOF
$old_content
EOF
fi
tmp=$($PRIV mktemp -- "$target/.managed-files.XXXXXX")
printf '%s' "$new_content" | $PRIV sh -c 'cat > "$1"' _ "$tmp"
$PRIV chmod 0644 -- "$tmp"
$PRIV mv -f -- "$tmp" "$manifest"
tmp=
