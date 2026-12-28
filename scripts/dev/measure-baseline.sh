#!/bin/bash
# Usage: scripts/dev/measure-baseline.sh <directory outside the repository> [runs]
# Measures the headless baseline (crates/ui/tests/baseline.rs): every workload `runs` times (3 by default, never fewer for a
# published baseline), in a debug and in a release build, one process each. Writes `machine.txt`, `results.csv`, `summary.csv` and
# `thresholds.csv` to the directory. Nothing is launched on screen.
#
# `BASELINE_HISTORIES` ("10 500") and `BASELINE_WINDOW_COUNTS` ("1 3") choose the workloads, `BASELINE_PROFILES` ("debug release")
# the builds, and `BASELINE_IDLE_SECONDS` (20) the idle part. Each run waits until the 1 minute load average is below
# `BASELINE_MAX_LOAD` (the number of cores), for at most `BASELINE_LOAD_WAIT` seconds (900), and records the load it started with.
set -euo pipefail
[[ $# -ge 1 && $# -le 2 ]] || { echo "Usage: scripts/dev/measure-baseline.sh <directory outside the repository> [runs]" >&2; exit 2; }
runs="${2:-3}"
[[ "$runs" =~ ^[1-9][0-9]*$ ]] || { echo "The number of runs must be a whole number." >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$1"
out="$(cd "$1" && pwd)"
case "$out/" in "$root"/*) echo "Write the results outside the repository." >&2; exit 2 ;; esac
export LC_ALL=C

# A Mac that goes to sleep in the middle of a run spoils its times, so it is kept awake for as long as this runs.
if command -v caffeinate >/dev/null 2>&1; then
  caffeinate -is -w $$ &
fi

cores="$(getconf _NPROCESSORS_ONLN)"
max_load="${BASELINE_MAX_LOAD:-$cores}"
load_wait="${BASELINE_LOAD_WAIT:-900}"

# The 1 minute load average.
load() { uptime | sed -E 's/.*load averages?: *//; s/[, ].*//'; }

# Waits for a quiet enough machine; a run that had to go ahead without one is visible by the load it records.
wait_for_quiet() {
  local waited=0
  while awk -v now="$(load)" -v most="$max_load" 'BEGIN { exit !(now > most) }'; do
    [[ $waited -lt $load_wait ]] || { echo "The load stayed above $max_load; measuring anyway." >&2; return; }
    sleep 10
    waited=$((waited + 10))
  done
}

# What the figures were taken on. The machine is neither named nor described.
{
  echo "date: $(date -u +%Y-%m-%d)"
  echo "commit: $(git -C "$root" rev-parse HEAD 2>/dev/null || echo "${BASELINE_COMMIT:-unknown}")"
  if git -C "$root" rev-parse HEAD >/dev/null 2>&1; then
    echo "uncommitted files: $(git -C "$root" status --porcelain | wc -l | tr -d ' ')"
  fi
  # Only the kind of system: the model, chip, memory and system version would describe one person's computer.
  echo "system: $(uname -s) $(uname -m)"
  if command -v pmset >/dev/null 2>&1; then
    echo "power: $(pmset -g batt | head -n 1 | sed -E "s/.*'(.*)'.*/\1/")"
  fi
  echo "rustc: $(rustc --version)"
  echo "runs per workload: $runs"
  echo "warmup: 8 s after the windows are open; idle: ${BASELINE_IDLE_SECONDS:-20} s; stream: 300 words, one every 10 ms or more"
} >"$out/machine.txt"

echo "build,turns,windows,run,load,metric,value,unit" >"$out/results.csv"
for build in ${BASELINE_PROFILES:-debug release}; do
  flags=()
  [[ "$build" == release ]] && flags=(--release)
  # Built first, so that no compiler runs while something is measured.
  (cd "$root" && cargo test --locked -q -p ws-ui --test baseline --no-run ${flags[@]+"${flags[@]}"})
  for turns in ${BASELINE_HISTORIES:-10 500}; do
    for windows in ${BASELINE_WINDOW_COUNTS:-1 3}; do
      for ((run = 1; run <= runs; run++)); do
        wait_for_quiet
        started="$(load)"
        log="$out/$build-$turns-$windows-$run.log"
        echo "$build, $turns turns, $windows window(s), run $run, load $started"
        (cd "$root" && BASELINE_TURNS="$turns" BASELINE_WINDOWS="$windows" \
          cargo test --locked -q -p ws-ui --test baseline ${flags[@]+"${flags[@]}"} -- --ignored --nocapture) >"$log" 2>&1 ||
          { echo "The run failed; see $log" >&2; exit 1; }
        # The test harness may print on the same line, so the figures are found anywhere in it.
        { grep -o 'BASELINE,.*' "$log" || { echo "The run printed no figures; see $log" >&2; exit 1; }; } |
          awk -F, -v row="$build,$turns,$windows,$run,$started" '{ print row "," $2 "," $3 "," $4 }' >>"$out/results.csv"
      done
    done
  done
done

bash "$root/scripts/dev/summarize-baseline.sh" "$out/results.csv" >"$out/summary.csv"
bash "$root/scripts/dev/summarize-baseline.sh" --thresholds "$out/results.csv" >"$out/thresholds.csv"
echo "Wrote $out"
