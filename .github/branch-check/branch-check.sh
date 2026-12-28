#!/usr/bin/env bash
# branch-check.sh: shared, deterministic, fail-closed branch check for
# tech-specs repositories (D-305, D-306). No GitHub Pro features are used.
#
# Subcommands
#   pr     --repo OWNER/REPO --pr N [--sha HEAD] [--base BRANCH]
#          --require GLOB [--require GLOB ...] [--require-file FILE]
#          [--exclude NAME ...]
#          [--ancestor-method api|git] [--bypass warn|fail]
#            (a) the current tip of BRANCH is an ancestor of the PR head
#            (b) for every GLOB, the latest check run of each matching name
#                within each check suite on the exact head SHA is
#                completed/success, for every suite; a GLOB that matches
#                nothing fails closed (see require_checks)
#            (c) the tip of BRANCH came from a merged PR into BRANCH;
#                otherwise a direct-push bypass is flagged
#   push   --repo OWNER/REPO --sha SHA [--base BRANCH] [--gate GLOB ...]
#          [--require-file FILE]
#            main-guard: SHA must be the merge commit of a merged PR into
#            BRANCH whose head SHA passes require_checks for every gate
#            (default gate: ci-gate)
#   FILE lists one check-name glob per line; blank lines and # are ignored.
#   Globs are bash patterns (*, ?, [..]).
#   needs  --json '<toJSON(needs)>'
#            every needed job result must be "success"
#   verify-manifest DIR
#            every file listed in DIR/MANIFEST.sha256 matches its sha256
#
# Exit codes: 0 pass, 1 a check failed, 2 usage or API error (fail closed).
# Reads only. Every GitHub call is "gh api -X GET". Set BRANCH_CHECK_GH to
# use another gh binary (tests use a stub).

set -euo pipefail

GH="${BRANCH_CHECK_GH:-gh}"
FAILED=0

say() { printf '%s\n' "$*"; }
pass() { say "PASS $*"; }
fail() { say "FAIL $*"; FAILED=1; }
warn() {
  say "WARN $*"
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then say "::warning::$*"; fi
}
die_closed() {
  say "FAIL-CLOSED $*"
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then say "::error::FAIL-CLOSED $*"; fi
  say "RESULT FAIL"
  exit 2
}
usage() {
  sed -n '2,29p' "$0" >&2
  exit 2
}
finish() {
  if [[ "$FAILED" -ne 0 ]]; then
    say "RESULT FAIL"
    exit 1
  fi
  say "RESULT PASS"
  exit 0
}

# urlencode STRING: percent-encode STRING for one URL path segment, so a
# branch name with slashes (release/1.0, cursor/foo) stays one segment in
# the branches API lookup. Unreserved characters (A-Z a-z 0-9 - . _ ~)
# pass through; every other byte becomes %XX.
urlencode() {
  local s="${1}" out="" i c
  local LC_ALL=C
  for ((i = 0; i < ${#s}; i++)); do
    c="${s:i:1}"
    case "${c}" in
      [A-Za-z0-9.~_-]) out+="${c}" ;;
      *) printf -v c '%%%02X' "'${c}"; out+="${c}" ;;
    esac
  done
  printf '%s' "${out}"
}

# api PATH [JQ]: GET PATH, print the (optionally jq-filtered) body.
# Any non-zero gh exit is reported by the caller as fail-closed.
api() {
  local path="$1" jq="${2:-}"
  if [[ -n "$jq" ]]; then
    "$GH" api -X GET "$path" --jq "$jq"
  else
    "$GH" api -X GET "$path"
  fi
}

api_paginated() {
  local path="$1" jq="$2"
  "$GH" api -X GET --paginate "$path" --jq "$jq"
}

is_sha() { [[ "$1" =~ ^[0-9a-f]{40}$ ]]; }

# read_require_file FILE: appends its globs to REQUIRE (fail closed).
read_require_file() {
  local f="$1" line n=0
  [[ -f "$f" ]] || die_closed "require file '${f}' not found"
  while IFS= read -r line || [[ -n "$line" ]]; do
    line="${line%$'\r'}"
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    [[ -z "$line" || "$line" == \#* ]] && continue
    REQUIRE+=("$line")
    n=$((n + 1))
  done <"$f"
  [[ "$n" -gt 0 ]] || die_closed "require file '${f}' lists no checks"
}

need_value() {
  if [[ -z "${2:-}" || "${2:0:2}" == "--" ]]; then
    say "error: $1 needs a value" >&2
    exit 2
  fi
}

# check_runs_tsv SHA: every check run on SHA (filter=all, so superseded
# runs are listed too), one per line:
#   id<TAB>check_suite_id<TAB>name<TAB>status<TAB>conclusion<TAB>head_sha
# The default filter=latest keeps only the newest run of each name, which
# would already drop an older failed run before this script sees it.
check_runs_tsv() {
  api_paginated "repos/${REPO}/commits/${1}/check-runs?per_page=100&filter=all" \
    '.check_runs[] | [(.id|tostring), ((.check_suite.id // 0)|tostring), .name, .status, (.conclusion // "none"), .head_sha] | @tsv'
}

# require_checks SHA: evaluates REQUIRE[] against the check runs on SHA.
#
# Security rule (D-322): a check run counts only against the runs of the
# same name in the same check suite, and every suite that ran that name
# must pass.
#   * Within one check suite and name, the highest check run id wins. A
#     re-run of a workflow ("re-run jobs") stays in the same check suite,
#     so a legitimate re-run replaces the earlier attempt of that suite.
#   * Across check suites, nothing is replaced. Each suite's latest run of
#     the name is evaluated, and the name passes only if every one of them
#     is completed/success. A later passing run from another event (push,
#     workflow_dispatch), from another workflow, or from another app that
#     reuses the name is a different check suite, so it cannot shadow a
#     failed, cancelled or pending PR run.
#   * Commit statuses are not read; only check runs are.
#   * Cost: a new workflow run (not a re-run) of the same workflow on the
#     same SHA gets a new check suite. If an older suite's run of a
#     required name failed, the gate stays red until a new commit; a
#     success in the newer suite does not clear it (fail closed).
# Uses no associative arrays or mapfile, so it runs on bash 3.2 (macOS).
require_checks() {
  local sha="${1}" runs pat name line id st con hs suite matched rows verdict
  runs="$(check_runs_tsv "${sha}")" || die_closed "check-runs query failed for ${sha}"
  if [[ "${#REQUIRE[@]}" -eq 0 ]]; then
    die_closed "no --require pattern given"
  fi
  for pat in "${REQUIRE[@]}"; do
    matched=0
    # Candidates matching this glob, on this exact SHA, not excluded:
    # suite<TAB>name<TAB>id<TAB>status<TAB>conclusion
    rows=""
    while IFS=$'\t' read -r id suite name st con hs; do
      [[ -z "${id:-}" ]] && continue
      [[ "${hs}" != "${sha}" ]] && continue
      local skip=0 ex
      for ex in "${EXCLUDE[@]+"${EXCLUDE[@]}"}"; do
        [[ "${name}" == "${ex}" ]] && skip=1
      done
      [[ "${skip}" -eq 1 ]] && continue
      # shellcheck disable=SC2053
      if [[ "${name}" == ${pat} ]]; then
        matched=1
        rows+="${suite}"$'\t'"${name}"$'\t'"${id}"$'\t'"${st}"$'\t'"${con}"$'\n'
      fi
    done <<<"${runs}"
    if [[ "${matched}" -eq 0 ]]; then
      fail "required-check '${pat}': no check run on ${sha} (missing check fails closed)"
      continue
    fi
    # Keep only the highest id per (suite, name). Sorted by suite, name and
    # id, the highest id is the last line of each (suite, name) group; a
    # group boundary (suite or name changes) or the last line ends a group.
    # The id is zero-padded to 20 digits so the plain sort orders ids
    # numerically.
    verdict="$(printf '%s' "${rows}" | awk -F '\t' 'BEGIN { OFS = "\t" }
      { printf "%s\t%s\t%020d\t%s\t%s\n", $1, $2, $3, $4, $5 }' \
      | LC_ALL=C sort -t $'\t' -k1,1n -k2,2 -k3,3 \
      | awk -F '\t' 'BEGIN { OFS = "\t" }
      NR > 1 && (suite != $1 || name != $2) { print suite, name, id + 0, st, con }
      { suite = $1; name = $2; id = $3; st = $4; con = $5 }
      END { if (NR > 0) print suite, name, id + 0, st, con }')" \
      || die_closed "could not evaluate check runs for '${pat}' on ${sha}"
    while IFS=$'\t' read -r suite name id st con; do
      [[ -z "${name:-}" ]] && continue
      if [[ "${st}" == "completed" && "${con}" == "success" ]]; then
        pass "required-check '${name}' completed/success on ${sha} (suite ${suite}, run ${id})"
      else
        fail "required-check '${name}' is ${st}/${con} on ${sha} (suite ${suite}, run ${id})"
      fi
    done <<<"${verdict}"
  done
}

# merged_pr_for SHA BASE: prints "number<TAB>head_sha" of the merged PR into
# BASE whose merge commit is SHA, or nothing.
merged_pr_for() {
  api "repos/${REPO}/commits/$1/pulls?per_page=100" \
    "[.[] | select(.merged_at != null and .base.ref == \"$2\" and .merge_commit_sha == \"$1\")] | sort_by(.number) | last | select(. != null) | [(.number|tostring), .head.sha] | @tsv"
}

cmd_pr() {
  local pr="" sha="" method="api" bypass="warn"
  BASE="main"
  REPO=""
  REQUIRE=()
  EXCLUDE=()
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --repo) need_value "$1" "${2:-}"; REPO="$2"; shift 2 ;;
      --pr) need_value "$1" "${2:-}"; pr="$2"; shift 2 ;;
      --sha) need_value "$1" "${2:-}"; sha="$2"; shift 2 ;;
      --base) need_value "$1" "${2:-}"; BASE="$2"; shift 2 ;;
      --require) need_value "$1" "${2:-}"; REQUIRE+=("$2"); shift 2 ;;
      --require-file) need_value "$1" "${2:-}"; read_require_file "$2"; shift 2 ;;
      --exclude) need_value "$1" "${2:-}"; EXCLUDE+=("$2"); shift 2 ;;
      --ancestor-method) need_value "$1" "${2:-}"; method="$2"; shift 2 ;;
      --bypass) need_value "$1" "${2:-}"; bypass="$2"; shift 2 ;;
      *) say "error: unknown argument $1" >&2; exit 2 ;;
    esac
  done
  [[ "$REPO" == */* ]] || { say "error: --repo OWNER/REPO required" >&2; exit 2; }
  [[ "$pr" =~ ^[0-9]+$ ]] || { say "error: --pr N required" >&2; exit 2; }
  [[ "$method" == api || "$method" == git ]] || { say "error: --ancestor-method api|git" >&2; exit 2; }
  [[ "$bypass" == warn || "$bypass" == fail ]] || { say "error: --bypass warn|fail" >&2; exit 2; }
  if [[ -n "$sha" ]]; then
    sha="$(printf '%s' "$sha" | tr 'A-F' 'a-f')"
    is_sha "$sha" || { say "error: --sha must be a full 40-hex SHA" >&2; exit 2; }
  fi

  local meta state base_ref head
  meta="$(api "repos/${REPO}/pulls/${pr}" '[.state, .base.ref, .head.sha, (.merged|tostring)] | @tsv')" \
    || die_closed "cannot read ${REPO}#${pr}"
  IFS=$'\t' read -r state base_ref head _ <<<"$meta"
  is_sha "${head:-}" || die_closed "${REPO}#${pr} has no readable head SHA"
  say "INFO repo=${REPO} pr=${pr} state=${state} base=${base_ref} head=${head}"
  [[ "$state" == "open" ]] || fail "pr-state is '${state}', not open"
  [[ "$base_ref" == "$BASE" ]] || fail "pr-base is '${base_ref}', not ${BASE}"
  if [[ -n "$sha" && "$sha" != "$head" ]]; then
    fail "head-sha ${head} does not equal expected ${sha}"
  fi

  # (a) up to date: current base tip must be an ancestor of the head.
  local tip status
  if [[ "$method" == api ]]; then
    tip="$(api "repos/${REPO}/branches/$(urlencode "${BASE}")" '.commit.sha')" || die_closed "cannot read branch ${BASE}"
    is_sha "${tip:-}" || die_closed "branch ${BASE} has no readable tip"
    status="$(api "repos/${REPO}/compare/${tip}...${head}" '.status')" || die_closed "compare ${tip}...${head} failed"
    case "$status" in
      ahead|identical) pass "ancestor ${BASE}@${tip} is an ancestor of ${head} (compare: ${status})" ;;
      behind|diverged) fail "ancestor ${BASE}@${tip} is NOT an ancestor of ${head} (compare: ${status}); update the branch" ;;
      *) die_closed "compare returned unknown status '${status}'" ;;
    esac
  else
    tip="$(git rev-parse --verify --quiet "refs/remotes/origin/${BASE}^{commit}")" \
      || die_closed "origin/${BASE} not found locally (git fetch first)"
    git cat-file -e "${head}^{commit}" 2>/dev/null || die_closed "head ${head} not present locally"
    if git merge-base --is-ancestor "$tip" "$head"; then
      pass "ancestor origin/${BASE}@${tip} is an ancestor of ${head} (git)"
    else
      local rc=$?
      [[ "$rc" -eq 1 ]] || die_closed "git merge-base failed (${rc})"
      fail "ancestor origin/${BASE}@${tip} is NOT an ancestor of ${head} (git); update the branch"
    fi
  fi

  # (b) required checks on the exact head SHA.
  require_checks "$head"

  # (c) direct-push bypass on the base branch tip.
  local tip_api merged
  if [[ "$method" == api ]]; then tip_api="$tip"; else
    tip_api="$(api "repos/${REPO}/branches/$(urlencode "${BASE}")" '.commit.sha')" || die_closed "cannot read branch ${BASE}"
  fi
  merged="$(merged_pr_for "$tip_api" "$BASE")" || die_closed "commit-to-PR lookup failed for ${tip_api}"
  if [[ -n "$merged" ]]; then
    pass "bypass ${BASE}@${tip_api} is the merge commit of PR #${merged%%$'\t'*}"
  elif [[ "$bypass" == fail ]]; then
    fail "bypass ${BASE}@${tip_api} did not come from a merged PR (direct push suspected)"
  else
    warn "bypass ${BASE}@${tip_api} did not come from a merged PR (direct push suspected); flagged, not blocking"
  fi
  finish
}

cmd_push() {
  local sha=""
  BASE="main"
  REPO=""
  REQUIRE=()
  EXCLUDE=()
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --repo) need_value "$1" "${2:-}"; REPO="$2"; shift 2 ;;
      --sha) need_value "$1" "${2:-}"; sha="$2"; shift 2 ;;
      --base) need_value "$1" "${2:-}"; BASE="$2"; shift 2 ;;
      --gate) need_value "$1" "${2:-}"; REQUIRE+=("$2"); shift 2 ;;
      --require-file) need_value "$1" "${2:-}"; read_require_file "$2"; shift 2 ;;
      *) say "error: unknown argument $1" >&2; exit 2 ;;
    esac
  done
  [[ "$REPO" == */* ]] || { say "error: --repo OWNER/REPO required" >&2; exit 2; }
  sha="$(printf '%s' "$sha" | tr 'A-F' 'a-f')"
  is_sha "$sha" || { say "error: --sha must be a full 40-hex SHA" >&2; exit 2; }
  local merged num head
  merged="$(merged_pr_for "$sha" "$BASE")" || die_closed "commit-to-PR lookup failed for ${sha}"
  if [[ -z "$merged" ]]; then
    fail "main-guard ${BASE}@${sha} is not the merge commit of a merged PR into ${BASE} (direct push or bypass)"
    finish
  fi
  IFS=$'\t' read -r num head <<<"$merged"
  pass "main-guard ${BASE}@${sha} is the merge commit of PR #${num} (head ${head})"
  if [[ "${#REQUIRE[@]}" -eq 0 ]]; then REQUIRE=("ci-gate"); fi
  require_checks "$head"
  finish
}

cmd_needs() {
  local json=""
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --json) json="${2:-}"; shift 2 ;;
      *) say "error: unknown argument $1" >&2; exit 2 ;;
    esac
  done
  [[ -n "$json" ]] || die_closed "needs JSON is empty"
  local rows
  rows="$(printf '%s' "$json" | jq -r 'if type == "object" and length > 0 then to_entries[] | [.key, (.value.result // "none")] | @tsv else error("empty") end' 2>/dev/null)" \
    || die_closed "needs JSON is not a non-empty object"
  local job res
  while IFS=$'\t' read -r job res; do
    if [[ "$res" == "success" ]]; then pass "job ${job}=success"; else fail "job ${job}=${res}"; fi
  done <<<"$rows"
  finish
}

cmd_verify_manifest() {
  local dir="${1:-}"
  [[ -n "$dir" && -f "$dir/MANIFEST.sha256" ]] || die_closed "no MANIFEST.sha256 in '${dir}'"
  if (cd "$dir" && sha256sum --strict -c MANIFEST.sha256); then
    pass "manifest ${dir}/MANIFEST.sha256 matches"
  else
    fail "manifest ${dir}/MANIFEST.sha256 does not match the vendored files"
  fi
  finish
}

main() {
  [[ $# -ge 1 ]] || usage
  local sub="$1"
  shift
  case "$sub" in
    pr) cmd_pr "$@" ;;
    push) cmd_push "$@" ;;
    needs) cmd_needs "$@" ;;
    verify-manifest) cmd_verify_manifest "$@" ;;
    -h|--help|help) usage ;;
    *) say "error: unknown subcommand ${sub}" >&2; exit 2 ;;
  esac
}

main "$@"
