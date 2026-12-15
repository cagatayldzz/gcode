#!/bin/bash
# check-benchmark-budgets.sh <results.csv> [budgets.csv]: fail when a benchmark case's p95 is above its budget, or has no budget, or
# did not run. `results.csv` is the output of `bun run benchmark` (case,samples,median_us,p95_us).
set -euo pipefail

results="${1:?usage: check-benchmark-budgets.sh <results.csv> [budgets.csv]}"
budgets="${2:-$(dirname "$0")/benchmark-budgets.csv}"

awk -F, '
  # The first file holds the budgets, the second the measured results.
  FNR == NR { if ($0 !~ /^#/ && NF == 2) budget[$1] = $2; next }
  $1 == "case" || NF != 4 { next }
  {
    seen[$1] = 1
    if (!($1 in budget)) { printf "NO BUDGET  %s (p95 %.0f us): add it to the budgets file\n", $1, $4; failed = 1; next }
    if ($4 + 0 > budget[$1] + 0) { printf "OVER       %s: p95 %.0f us > budget %.0f us\n", $1, $4, budget[$1]; failed = 1; next }
    printf "ok         %s: p95 %.0f us <= %.0f us\n", $1, $4, budget[$1]
  }
  END {
    for (name in budget) if (!(name in seen)) { printf "MISSING    %s has a budget but did not run\n", name; failed = 1 }
    exit failed
  }
' "$budgets" "$results"
