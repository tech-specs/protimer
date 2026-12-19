#!/usr/bin/env bash
# install-hooks.sh [--bot] [--force] [REPO_DIR]
# Installs the branch-check pre-push hook into REPO_DIR (default: the
# current repository). --bot also marks the clone as a bot clone with
# "git config --local techspecs.botclone true". --force replaces a
# different existing pre-push hook after saving it as pre-push.bak.
# An existing backup is never overwritten: if pre-push.bak already
# exists, the new copy goes to the first free pre-push.bak.1, .bak.2, ...
# so the oldest saved hook is kept (D-322).
set -euo pipefail

bot=0
force=0
dir="."
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bot) bot=1; shift ;;
    --force) force=1; shift ;;
    -h|--help) sed -n '2,7p' "$0"; exit 0 ;;
    *) dir="$1"; shift ;;
  esac
done

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
src="$here/pre-push"
[[ -f "$src" ]] || { echo "install-hooks: $src not found" >&2; exit 2; }

cd "$dir"
git rev-parse --git-dir >/dev/null 2>&1 || { echo "install-hooks: $dir is not a git repository" >&2; exit 2; }
hooks="$(git rev-parse --git-path hooks)"
mkdir -p "$hooks"
dest="$hooks/pre-push"

if [[ -e "$dest" ]] && ! cmp -s "$src" "$dest"; then
  if [[ "$force" -ne 1 ]]; then
    echo "install-hooks: a different $dest exists; rerun with --force to replace it (a .bak copy is kept)" >&2
    exit 1
  fi
  bak="$dest.bak"
  n=1
  while [[ -e "$bak" || -L "$bak" ]]; do
    bak="$dest.bak.$n"
    n=$((n + 1))
  done
  # noclobber: never overwrite a backup, even if one appears meanwhile.
  if ! (set -o noclobber; cp -p "$dest" "$bak"); then
    echo "install-hooks: could not save a backup of $dest; nothing replaced" >&2
    exit 2
  fi
  echo "install-hooks: saved the previous hook as $bak"
fi
cp "$src" "$dest"
chmod +x "$dest"
echo "install-hooks: installed $dest"

if [[ "$bot" -eq 1 ]]; then
  git config --local techspecs.botclone true
  echo "install-hooks: marked as bot clone (techspecs.botclone=true)"
fi
