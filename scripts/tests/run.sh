#!/bin/bash
# Run every shell test in scripts/tests (release_*.sh, forge_*.sh, prune_target.sh, workflows.sh, toolchain.sh, security.sh, smoke_launch.sh, benchmark_budgets.sh). Exit non-zero if any fails.
set -uo pipefail
cd "$(dirname "$0")/../.."

status=0
for test_file in scripts/tests/release_*.sh scripts/tests/forge_*.sh scripts/tests/prune_target.sh scripts/tests/workflows.sh scripts/tests/toolchain.sh scripts/tests/security.sh scripts/tests/smoke_launch.sh scripts/tests/benchmark_budgets.sh; do
  if bash "$test_file"; then
    echo "ok   $test_file"
  else
    echo "FAIL $test_file" >&2
    status=1
  fi
done
exit "$status"
