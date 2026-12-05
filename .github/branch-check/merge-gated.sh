#!/usr/bin/env bash
# merge-gated.sh --repo OWNER/REPO --pr N --sha HEAD_SHA [--base main] [--dry-run]
# Runs the shared branch-check module (pr mode) and merges only if it
# passes. Required checks come from required-checks.txt next to this
# script (one glob per line); without that file the only required check
# is ci-gate. Then it runs:
#   gh pr merge N --repo OWNER/REPO --match-head-commit HEAD_SHA --merge
# Never uses --admin. --dry-run runs every check and prints the merge
# command without merging. The GitHub web Merge button, admin merges and
# direct pushes are NOT covered (no server-side enforcement without Pro).
set -euo pipefail

usage() {
  echo "Usage: $0 --repo OWNER/REPO --pr N --sha HEAD_SHA [--base main] [--dry-run]" >&2
  exit 2
}

repo=""; pr=""; sha=""; base="main"; dry=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --repo) repo="${2:-}"; shift 2 ;;
    --pr) pr="${2:-}"; shift 2 ;;
    --sha) sha="${2:-}"; shift 2 ;;
    --base) base="${2:-}"; shift 2 ;;
    --dry-run) dry=1; shift ;;
    -h|--help) usage ;;
    *) echo "Unknown argument: $1" >&2; usage ;;
  esac
done
[[ "$repo" == */* && "$pr" =~ ^[0-9]+$ && "$sha" =~ ^[0-9a-fA-F]{40}$ ]] || usage
sha="$(printf '%s' "$sha" | tr 'A-F' 'a-f')"

GH="${BRANCH_CHECK_GH:-gh}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
module="${BRANCH_CHECK_SCRIPT:-$here/branch-check.sh}"
[[ -f "$module" ]] || { echo "error: module not found at $module" >&2; exit 2; }

reqfile="${BRANCH_CHECK_REQUIRED:-$here/required-checks.txt}"
if [[ -f "$reqfile" ]]; then req=(--require-file "$reqfile"); else req=(--require ci-gate); fi

set +e
bash "$module" pr --repo "$repo" --pr "$pr" --sha "$sha" --base "$base" \
  "${req[@]}" --bypass warn
rc=$?
set -e
if [[ "$rc" -ne 0 ]]; then
  echo "merge-gated: REFUSED (branch-check exit $rc); nothing merged" >&2
  exit "$rc"
fi

cmd=("$GH" pr merge "$pr" --repo "$repo" --match-head-commit "$sha" --merge)
if [[ "$dry" -eq 1 ]]; then
  printf 'merge-gated: dry-run, checks passed; would run:'
  printf ' %q' "${cmd[@]}"
  printf '\nmerge-gated: dry-run, no merge performed\n'
  exit 0
fi
echo "merge-gated: merging ${repo}#${pr} at ${sha} (no --admin)"
"${cmd[@]}"
