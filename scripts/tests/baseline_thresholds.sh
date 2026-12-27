#!/bin/bash
# The thresholds of the baseline come from the spread of the runs, and a figure that cannot be taken is not a zero.
cd "$(dirname "$0")/../.." || exit 1
source scripts/tests/lib.sh

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT

# Writes three runs of one workload with these frame times, and figures that are zero and unavailable.
results() {
  echo "build,turns,windows,run,load,metric,value,unit"
  local run=0
  for value in "$@"; do
    run=$((run + 1))
    echo "debug,10,1,$run,1.0,frame_p95,$value,ms"
    echo "debug,10,1,$run,1.0,idle_rows_read,0,rows"
    echo "debug,10,1,$run,1.0,idle_wakeups,unavailable,per second"
  done
}

results 10 12 11 >"$dir/base.csv"
assert_contains "debug,10,1,frame_p95,ms,3,11,10,12" "$(bash scripts/dev/summarize-baseline.sh "$dir/base.csv")" "median and range"
bash scripts/dev/summarize-baseline.sh --thresholds "$dir/base.csv" >"$dir/limits.csv"
limits="$(cat "$dir/limits.csv")"
assert_contains "debug,10,1,frame_p95,ms,18" "$limits" "the highest run plus three times the spread"
assert_contains "debug,10,1,idle_rows_read,rows,0" "$limits" "a steady zero stays zero"
assert_contains "debug,10,1,idle_wakeups,per second,unavailable" "$limits" "unavailable is not zero"

check() { bash scripts/dev/check-baseline.sh "$1" "$dir/limits.csv"; }
check "$dir/base.csv" >/dev/null || { echo "FAIL: the results the thresholds came from pass" >&2; failures=$((failures + 1)); }
results 30 30 30 >"$dir/slow.csv"
assert_fails "a slower run" check "$dir/slow.csv"
sed 's/idle_rows_read,0/idle_rows_read,unavailable/' "$dir/base.csv" >"$dir/lost.csv"
assert_fails "a figure that can no longer be taken" check "$dir/lost.csv"
grep -v frame_p95 "$dir/base.csv" >"$dir/short.csv"
assert_fails "a figure that did not run" check "$dir/short.csv"

[[ $failures -eq 0 ]]
