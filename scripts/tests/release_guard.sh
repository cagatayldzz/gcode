#!/bin/bash
# A release run is cancelled as soon as one of its jobs fails, and only then.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/repository RUN_ID=1

# Time passes at once. A guard that is still going after this many reads is stopped, so that one which does nothing also returns.
sleep() {
  turns=$((turns + 1))
  [[ "$turns" -lt 5 ]] || exit 3
}

# Stand in for GitHub: one run with the jobs in `fake_jobs`.
gh() {
  case "$*" in
    *"/runs/1/jobs"*) printf '%s\n' "$fake_jobs" ;;
    "run cancel "*) echo cancel >>"$work/calls" ;;
    *) echo "unexpected gh $*" >&2; return 1 ;;
  esac
}

# guarded <jobs>: guard a run and print whether it was cancelled, or that the guard kept watching.
guarded() {
  fake_jobs="$1" turns=0
  local status=0
  : >"$work/calls"
  # A subshell, because `fail` and the end of the turns exit.
  (guard) >/dev/null 2>&1 || status=$?
  [[ "$status" != 3 ]] || echo watching >>"$work/calls"
  paste -sd' ' "$work/calls"
}

running='in_progress null 3 Stop on failure'
assert_eq "cancel" "$(guarded "$running"$'\ncompleted failure 4 Tests / core\nin_progress null 2 Tests / Linux')" "a failed test stops the release"
assert_eq "cancel" "$(guarded "$running"$'\ncompleted cancelled 4 Build / macOS arm64')" "a job that ran out of time stops the release"
assert_eq "cancel" "$(guarded $'completed failure 4 Prepare\ncompleted skipped 0 Verify and publish')" "a failure that skipped publishing is still reported"
assert_eq "watching" "$(guarded "$running"$'\ncompleted success 4 Prepare\nin_progress null 2 Tests / Linux')" "a healthy release is left alone"
assert_eq "watching" "$(guarded "$running"$'\ncompleted failure 0 Tests / macOS')" "a job that got no runner is left to be run again"
assert_eq "" "$(guarded "$running"$'\ncompleted success 9 Verify and publish')" "the guard ends with the publication"
assert_eq "" "$(guarded "$running"$'\ncompleted failure 9 Verify and publish')" "a failed publication has nothing left to cancel"

finish
