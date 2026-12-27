#!/bin/bash
# Usage: scripts/dev/record-baseline.sh <executable> [seconds]
# Starts the built app with a scratch data folder and prints one CSV row of what it costs while idle: how long the launch took to
# settle, the average and peak CPU, the peak resident memory of the app, the resident memory of what it started, its idle wakeups
# and, on a Mac, how much the battery gave up. A figure that cannot be read is "unavailable", never 0. It launches the app, so run
# it yourself on the reference machine; nothing else starts it. Keep the rows outside the repository unless they are the published
# baseline (docs: Development → Performance).
#
# Startup is the time from the process start to the launch marker being removed, minus the settle time the app waits before it counts
# a launch as finished (3 seconds, `LAUNCH_SETTLE` in crates/app/src/lib.rs), with a resolution of 50 milliseconds. The machine is not
# named in the row.
set -euo pipefail
[[ $# -ge 1 && $# -le 2 ]] || { echo "Usage: scripts/dev/record-baseline.sh <executable> [seconds]" >&2; exit 2; }
seconds="${2:-60}"
[[ "$seconds" =~ ^[1-9][0-9]*$ ]] || { echo "The duration must be a whole number of seconds." >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
prefix="$("$root/scripts/lib/product.sh" env_prefix)"
source "$root/scripts/ci/stop-process.sh"
export LC_ALL=C

# The settle time the app waits before it counts a launch as finished, in milliseconds.
settle_ms=3000
# The longest the launch may take before the recording gives up, in seconds.
give_up=60

data="$(mktemp -d)"
trap 'rm -rf "$data"' EXIT
export "${prefix}_DATA_DIR=$data"

# The battery percentage on a Mac, or "n/a" where there is no way to read it.
battery() {
  if command -v pmset >/dev/null 2>&1; then
    pmset -g batt | grep -Eo '[0-9]+%' | head -n 1 | tr -d '%' || echo "n/a"
  else
    echo "n/a"
  fi
}

# The idle wakeups a process has had so far, on a Mac, or nothing where there is no way to read them.
wakeups() {
  [[ "$(uname -s)" == Darwin ]] || return 0
  top -l 1 -pid "$1" -stats idlew 2>/dev/null | awk 'END { sub(/[^0-9].*/, ""); print }'
}

# The resident memory in KiB of everything a process started, or "unavailable".
children_rss() {
  local table
  table="$(ps -axo pid=,ppid=,rss= 2>/dev/null)" || { echo unavailable; return; }
  awk -v root="$1" '
    { parent[$1] = $2; size[$1] = $3 }
    END {
      for (process in parent) {
        for (up = parent[process]; up > 1 && up != root; up = parent[up]) {}
        if (up == root) sum += size[process]
      }
      printf "%d", sum
    }
  ' <<<"$table"
}

before_battery="$(battery)"
"$1" >"$data/output.log" 2>&1 &
app=$!

# The marker appears when the launch begins and goes away when the window has stayed up for the settle time. The time is counted in
# polls of 50 milliseconds, so it is a little high (each poll costs a few milliseconds more than its sleep) and has that resolution.
polls=0
while ! compgen -G "$data/launching*" >/dev/null; do
  sleep 0.05
  polls=$((polls + 1))
  [[ $polls -lt $((give_up * 20)) ]] || { echo "The app never started a launch." >&2; stop_process "$app"; exit 1; }
done
while compgen -G "$data/launching*" >/dev/null; do
  sleep 0.05
  polls=$((polls + 1))
  [[ $polls -lt $((give_up * 20)) ]] || { echo "The launch did not finish within $give_up seconds." >&2; stop_process "$app"; exit 1; }
done
startup_ms=$((polls * 50 - settle_ms))
[[ $startup_ms -ge 0 ]] || startup_ms=0

# Idle samples: CPU and resident memory once a second.
woken_before="$(wakeups "$app")"
began=$SECONDS
samples="$(bash "$root/scripts/dev/profile-app.sh" "$app" "$seconds" | tail -n +2)"
woken_after="$(wakeups "$app")"
elapsed=$((SECONDS - began))
children="$(children_rss "$app")"
idle_wakeups=unavailable
if [[ -n "$woken_before" && -n "$woken_after" && $elapsed -gt 0 ]]; then
  idle_wakeups="$(awk -v count="$((woken_after - woken_before))" -v time="$elapsed" 'BEGIN { printf "%.1f", count / time }')"
fi
stop_process "$app"
after_battery="$(battery)"

# The average and the peak of what was sampled.
cpu_average="$(awk -F, '{ sum += $2; count++ } END { printf "%.1f", count ? sum / count : 0 }' <<<"$samples")"
cpu_peak="$(awk -F, '$2 > peak { peak = $2 } END { printf "%.1f", peak + 0 }' <<<"$samples")"
rss_peak="$(awk -F, '$3 > peak { peak = $3 } END { printf "%d", peak + 0 }' <<<"$samples")"

printf 'commit,os,arch,seconds,startup_ms,idle_cpu_avg_percent,idle_cpu_peak_percent,rss_peak_kib,battery_before_percent,battery_after_percent,children_rss_kib,idle_wakeups_per_s\n'
printf '%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s\n' \
  "$(git -C "$root" rev-parse --short HEAD 2>/dev/null || echo unknown)" "$(uname -s)" "$(uname -m)" "$seconds" \
  "$startup_ms" "$cpu_average" "$cpu_peak" "$rss_peak" "$before_battery" "$after_battery" "$children" "$idle_wakeups"
