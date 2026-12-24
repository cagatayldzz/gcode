#!/bin/bash
# Usage: scripts/ci/forge/compare-benchmarks.sh <standard.csv> <forge.csv> [largest-ratio]
# Compares the medians of two runs of the benchmark suite (`case,samples,median_us,p95_us`) from one machine. Fails when a case of
# the Forge build is slower than the ratio allows (1.10 by default) or was not measured.
set -euo pipefail
[[ ($# -eq 2 || $# -eq 3) && -f "$1" && -f "$2" ]] || {
  echo "Usage: scripts/ci/forge/compare-benchmarks.sh <standard.csv> <forge.csv> [largest-ratio]" >&2
  exit 2
}
export LC_ALL=C

awk -F, -v limit="${3:-1.10}" '
  # Only the result rows: cargo prints other lines into the same stream.
  NF != 4 || $2 !~ /^[0-9]+$/ { next }
  FNR == NR { standard[$1] = $3; order[++cases] = $1; next }
  { forge[$1] = $3 }
  END {
    print "| Case | Standard median (µs) | Forge median (µs) | Ratio | Within " limit " |"
    print "| --- | ---: | ---: | ---: | --- |"
    failed = 0
    for (i = 1; i <= cases; i++) {
      name = order[i]
      if (!(name in forge)) { print "| " name " | " standard[name] " | not measured | | no |"; failed = 1; continue }
      ratio = standard[name] > 0 ? forge[name] / standard[name] : 1
      if (ratio > limit) failed = 1
      printf "| %s | %s | %s | %.2f | %s |\n", name, standard[name], forge[name], ratio, (ratio > limit ? "no" : "yes")
    }
    if (!cases) { print "No benchmark results."; failed = 1 }
    exit failed
  }' "$1" "$2"
