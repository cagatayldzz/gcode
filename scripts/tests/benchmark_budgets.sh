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

# Calibrating turns measured p95 values into budgets: four times the value by default, rounded up to the next 50 microseconds.
printf 'case,samples,median_us,p95_us\na,20,10,90\nb,20,10,12\nc,20,10,50\n' >"$dir/measured.csv"
assert_eq "$(printf 'a,400\nb,50\nc,200')" "$(bash scripts/ci/calibrate-budgets.sh "$dir/measured.csv" | tail -n +2)" "budgets are four times the p95, rounded up"
assert_eq "$(printf 'a,100\nb,50\nc,50')" "$(bash scripts/ci/calibrate-budgets.sh "$dir/measured.csv" 1 | tail -n +2)" "the factor can be changed"
assert_fails "a factor that is not a number fails" bash scripts/ci/calibrate-budgets.sh "$dir/measured.csv" four
# Budgets written by the calibration are accepted by the check for the same results.
{ bash scripts/ci/calibrate-budgets.sh "$dir/measured.csv"; } >"$dir/calibrated.csv"
bash scripts/ci/check-benchmark-budgets.sh "$dir/measured.csv" "$dir/calibrated.csv" >/dev/null || { echo "FAIL: calibrated budgets accept the results they came from" >&2; failures=$((failures + 1)); }

# The baseline recorder needs the program to run, is valid shell, and never names the machine or its owner in what it prints.
bash -n scripts/dev/record-baseline.sh || { echo "FAIL: the baseline recorder is not valid shell" >&2; failures=$((failures + 1)); }
assert_fails "the baseline recorder needs an executable" bash scripts/dev/record-baseline.sh
assert_fails "the baseline recorder needs a whole number of seconds" bash scripts/dev/record-baseline.sh /bin/true zero
recorder="$(cat scripts/dev/record-baseline.sh)"
for forbidden in hostname whoami '$USER' '$HOME' scutil; do
  [[ "$recorder" != *"$forbidden"* ]] || { echo "FAIL: the baseline recorder uses $forbidden, which would name the machine or its owner" >&2; failures=$((failures + 1)); }
done

# Every case the benchmark program measures has a budget, so adding a case without one is caught here, not in CI a week later.
measured="$(tr '\n' ' ' <crates/ui/benches/performance.rs | grep -oE 'run\.measure\( *"[^"]*"' | grep -o '"[^"]*"' | tr -d '"' | sort)"
budgeted="$(grep -v '^#' scripts/ci/benchmark-budgets.csv | cut -d, -f1 | sort)"
assert_eq "$measured" "$budgeted" "the budgets file lists exactly the measured cases"
finish
