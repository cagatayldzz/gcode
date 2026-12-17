#!/bin/bash
# Usage: scripts/ci/calibrate-budgets.sh <results.csv> [factor]
# Prints a budgets file for the cases in `results.csv` (the output of `bun run benchmark`): the p95 of each case times `factor`
# (default 4, because shared CI runners are slower and noisier than a laptop), rounded up to the next 50 microseconds. Run it on the
# reference machine after a change that moved a case on purpose, review the diff and replace scripts/ci/benchmark-budgets.csv.
set -euo pipefail
results="${1:?usage: calibrate-budgets.sh <results.csv> [factor]}"
factor="${2:-4}"
[[ "$factor" =~ ^[1-9][0-9]*$ ]] || { echo "The factor must be a whole number." >&2; exit 2; }
printf '# case,max_p95_us  (%s times the p95 measured on a developer laptop, rounded up: shared CI runners are slower and noisier)\n' "$factor"
awk -F, -v factor="$factor" '
  $1 == "case" || NF != 4 { next }
  {
    limit = $4 * factor
    rounded = int((limit + 49) / 50) * 50
    if (rounded < 50) rounded = 50
    printf "%s,%d\n", $1, rounded
  }
' "$results"
