#!/bin/bash
# The benchmark summary takes medians and judges each threshold.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# Invented numbers that only exercise the arithmetic.
cat >"$work/builds.csv" <<'CSV'
tool,cache,run,wall_seconds,cpu_seconds,peak_rss_mib,binary_bytes
cargo,cold,1,100,400,1000,1000
cargo,cold,2,300,400,1000,1000
cargo,cold,3,200,400,1000,1000
forge,cold,1,210,300,1500,900
forge,cold,2,190,300,1500,900
forge,cold,3,900,300,1500,900
cargo,warm,1,80,200,900,1000
forge,warm,1,40,100,900,900
CSV
output="$(bash scripts/ci/forge/summarize.sh "$work/builds.csv")"
assert_contains "| cargo | cold | 3 | 200 |" "$output" "the median of three runs"
assert_contains "| Warm build time | 0.50 | 0.75 | yes |" "$output" "a met threshold"
assert_contains "| Cold build time | 1.05 | 1.10 | yes |" "$output" "the cold build compares medians"
assert_contains "| Peak memory | 1.50 | 1.25 | no |" "$output" "an exceeded threshold"

head -n 4 "$work/builds.csv" >"$work/cargo-only.csv"
assert_contains "| Warm build time | not measured |" "$(bash scripts/ci/forge/summarize.sh "$work/cargo-only.csv")" \
  "a missing measurement never passes"

finish
