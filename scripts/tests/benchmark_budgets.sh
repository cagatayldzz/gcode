#!/bin/bash
# The benchmark budget check fails on a slow case, an unbudgeted case and a case that did not run, and passes otherwise.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
printf '# comment\na,100\nb,200\n' >"$dir/budgets.csv"
check() { bash scripts/ci/check-benchmark-budgets.sh "$1" "$dir/budgets.csv"; }

printf 'case,samples,median_us,p95_us\na,20,10,90\nb,20,10,199\n' >"$dir/fine.csv"
printf 'case,samples,median_us,p95_us\na,20,10,101\nb,20,10,50\n' >"$dir/slow.csv"
printf 'case,samples,median_us,p95_us\na,20,10,90\nb,20,10,50\nc,20,10,5\n' >"$dir/extra.csv"
printf 'case,samples,median_us,p95_us\na,20,10,90\n' >"$dir/short.csv"

check "$dir/fine.csv" >/dev/null || { echo "FAIL: results within budget pass" >&2; failures=$((failures + 1)); }
assert_fails "a case over budget fails" check "$dir/slow.csv"
assert_fails "a case without a budget fails" check "$dir/extra.csv"
assert_fails "a budgeted case that did not run fails" check "$dir/short.csv"
assert_contains "OVER       a" "$(check "$dir/slow.csv" || true)" "the slow case is named"

# Every case the benchmark program measures has a budget, so adding a case without one is caught here, not in CI a week later.
measured="$(tr '\n' ' ' <crates/ui/benches/performance.rs | grep -oE 'run\.measure\( *"[^"]*"' | grep -o '"[^"]*"' | tr -d '"' | sort)"
budgeted="$(grep -v '^#' scripts/ci/benchmark-budgets.csv | cut -d, -f1 | sort)"
assert_eq "$measured" "$budgeted" "the budgets file lists exactly the measured cases"
finish
