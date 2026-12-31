#!/usr/bin/env bash
# Fail if anything inside an AppImage needs a newer glibc than allowed.
# Usage: check-glibc-floor.sh <AppImage> <max-version>
set -euo pipefail

appimage=$(realpath "$1")
max=$2
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

chmod +x "$appimage"
(cd "$tmp" && "$appimage" --appimage-extract >/dev/null)

worst=0
worst_file=
checked=0
while IFS= read -r -d '' file; do
  symbols=$(objdump -T "$file" 2>/dev/null) || continue # not an ELF object
  checked=$((checked + 1))
  # Weak references (" w ") are optional: the loader tolerates them missing.
  need=$(grep -v ' w ' <<<"$symbols" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' |
    cut -d_ -f2 | sort -V | tail -1) || true
  if [ -n "$need" ] && [ "$(printf '%s\n' "$worst" "$need" | sort -V | tail -1)" != "$worst" ]; then
    worst=$need
    worst_file=${file#"$tmp"/squashfs-root/}
  fi
done < <(find "$tmp/squashfs-root" -type f -print0)

if [ "$worst" = 0 ]; then
  echo "::error::found no glibc references in $checked objects, so the check itself is broken"
  exit 1
fi
if [ "$(printf '%s\n' "$max" "$worst" | sort -V | tail -1)" != "$max" ]; then
  echo "::error::AppImage needs glibc $worst ($worst_file), above the $max floor"
  exit 1
fi
echo "::notice::AppImage needs glibc $worst or newer (floor $max, $checked objects checked)"
