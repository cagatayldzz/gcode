#!/bin/bash
# Only jobs that GitHub never gave a runner are run again.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

export GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/repository RUN_ID=1 RUN_ATTEMPT=1

# Stand in for GitHub: `fake_jobs` holds "<id> <steps>" lines and `note` the annotation of every job.
gh() {
  case "$*" in
    *"/attempts/"*) printf '%s' "$fake_jobs" ;;
    *"/annotations"*) echo "$note" ;;
    "run rerun "*) echo "rerun requested" ;;
    *) return 1 ;;
  esac
}

lost="The job was not acquired by Runner of type hosted even after multiple attempts"

fake_jobs="10 0" note="$lost"
assert_contains "rerun requested" "$(retry)" "a job without a runner is run again"
fake_jobs=$'10 0\n11 7' note="$lost"
assert_contains "left as it is" "$(retry)" "a job that ran and failed stops the retry"
fake_jobs="10 0" note="The operation was canceled."
assert_contains "left as it is" "$(retry)" "a job cancelled by hand is not run again"
fake_jobs="" note=""
assert_contains "No job to run again" "$(retry)" "nothing failed, nothing is run"

finish
