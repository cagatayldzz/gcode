#!/bin/bash
# Usage: scripts/dev/measure-inactive.sh EXECUTABLE DIRECTORY [--seconds N] [--repeats N] [--windows "1 3"]
# Measures what an idle app costs while its windows are visible, unfocused, occluded and minimized, and how long a window takes to
# be current again. macOS only. It opens windows on your screen and moves them, so leave the computer alone while it runs, and it
# needs the Accessibility permission for the terminal. Everything it starts uses scratch data, and only that is stopped at the end.
# The rows and stack samples are written to DIRECTORY; keep them out of the repository (docs: docs/inactive-energy.md).
set -euo pipefail

usage() {
  printf 'Usage: scripts/dev/measure-inactive.sh EXECUTABLE DIRECTORY [--seconds N] [--repeats N] [--windows "1 3"]\n' >&2
  exit 2
}

(($# >= 2)) || usage
app_binary=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
shift 2
seconds=45
repeats=3
window_counts="1 3"
while (($#)); do
  (($# >= 2)) || usage
  case "$1" in
    --seconds) seconds=$2 ;;
    --repeats) repeats=$2 ;;
    --windows) window_counts=$2 ;;
    *) usage ;;
  esac
  shift 2
done
[[ $(uname) == Darwin ]] || { echo "This measures macOS windows only." >&2; exit 1; }
[[ -x "$app_binary" ]] || { echo "Not an executable: $app_binary" >&2; exit 1; }

root="$(cd "$(dirname "$0")/../.." && pwd)"
prefix="$("$root/scripts/lib/product.sh" env_prefix)"
export LC_ALL=C
# Read once: the checkout can move while this runs. Name the built commit here when the executable is from another one.
commit=${MEASURED_COMMIT:-$(git -C "$root" rev-parse --short HEAD)}
# The time a window state is left alone before it is measured.
settle=15
# Saved conversations in the data folder, so that the looks at them cost what they do in real use.
conversations=200

work=$(mktemp -d /tmp/measure-inactive.XXXXXX)
data=""
app=""
helper=""

# Stops what this script started: the helper window, the app, and whatever it left running that names this run's data folder.
stop_all() {
  [[ -z "$helper" ]] || kill "$helper" 2>/dev/null || true
  if [[ -n "$app" ]]; then
    kill "$app" 2>/dev/null || true
    # Collected here, so that the shell does not report the end of a program this script stopped.
    wait "$app" 2>/dev/null || true
  fi
  [[ -z "$data" ]] || pkill -f "$data" 2>/dev/null || true
  helper=""
  app=""
}
trap 'stop_all; rm -rf "$work"' EXIT

swiftc -O -o "$work/probe" "$root/scripts/dev/inactive-probe.swift"
windows() { osascript "$root/scripts/dev/inactive-windows.applescript" "$@"; }

# A repository of ordinary size with one change, the same in every run.
make_project() {
  mkdir -p "$1"
  local folder file
  for folder in $(seq 1 40); do
    mkdir "$1/module_$folder"
    for file in $(seq 1 50); do
      printf 'pub fn value_%s_%s() -> u64 {\n  %s\n}\n' "$folder" "$file" "$file" >"$1/module_$folder/file_$file.rs"
    done
  done
  git -C "$1" init -q
  git -C "$1" add -A
  git -C "$1" -c user.name=measure -c user.email=measure@example.invalid -c commit.gpgsign=false commit -qm start
  printf '// changed\n' >>"$1/module_1/file_1.rs"
}

# Writes the data of `count` profiles, each with its own project, and saved conversations in the first.
prepare() {
  local count=$1 number folder project entries=""
  data=$(cd "$(mktemp -d "$work/data.XXXXXX")" && pwd -P)
  for number in $(seq 1 "$count"); do
    if ((number == 1)); then
      folder=$data
      entries='{"id":"default","name":"Default"}'
    else
      folder=$data/profiles/window-$number
      entries="$entries,{\"id\":\"window-$number\",\"name\":\"Window $number\"}"
    fi
    project=$data/project-$number
    make_project "$project"
    mkdir -p "$folder"
    printf '{"projects":[{"path":"%s"}],"active":"%s"}\n' "$project" "$project" >"$folder/projects.json"
    printf '{"trusted":["%s"]}\n' "$project" >"$folder/trust.json"
    # No update checks and no assistants: nothing reaches the network or the accounts of this computer.
    printf '{"welcome_shown":true,"check_updates":false,"agents":{"providers":{"claude":{"disabled":true},"codex":{"disabled":true}}}}\n' \
      >"$folder/preferences.json"
  done
  printf '{"profiles":[%s],"last":"default"}\n' "$entries" >"$data/profiles.json"
  mkdir -p "$data/conversations"
  for number in $(seq 1 "$conversations"); do
    printf '{"id":"%s","project":"%s","folder":"%s","title":"Saved %s","assistant":"claude","status":"done","items":[{"kind":"user","text":"Question","at":1},{"kind":"reply","text":"Answer","at":2}]}\n' \
      "$number" "$data/project-1" "$data/project-1" "$number" >"$data/conversations/$number.json"
  done
}

# Starts the app on this run's data.
start_app() {
  env "${prefix}_DATA_DIR=$data" "${prefix}_RETURN_TRACE=$data/return.txt" "$app_binary" >"$work/app.log" 2>&1 &
  app=$!
  sleep 8
  kill -0 "$app" || { echo "The app did not stay up:" >&2; cat "$work/app.log" >&2; exit 1; }
}

# The app, then every process it started or that works on this run's data (the session host detaches itself).
processes() {
  {
    echo "$app"
    ps -axo pid=,ppid= | awk -v root="$app" '{ parent[$1] = $2 } END { for (p in parent) { q = p; while (q in parent && q > 1) { if (parent[q] == root) { print p; break } q = parent[q] } } }'
    ps -axo pid=,command= | awk -v data="$data" 'index($0, data) && !/awk/ { print $1 }'
  } | sort -un
}

# One measurement of the state the windows are in now; appends one row.
measure() {
  local count=$1 repeat=$2 state=$3 ids top_power front disturbed=no
  sleep "$settle"
  ids=$(processes)
  # The list is meant to be split into arguments.
  # shellcheck disable=SC2086
  "$work/probe" usage $ids >"$work/before.csv"
  # The second sample of `top` covers the interval; its POWER column is the energy impact of Activity Monitor.
  top -l 2 -s "$seconds" -stats pid,power >"$work/top.txt"
  # A process that ended has no counters, which would read as no work at all.
  if ! kill -0 "$app" 2>/dev/null; then
    cp "$work/app.log" "$out/app.log"
    echo "The app ended while $state was measured; see $out/app.log." >&2
    exit 1
  fi
  # shellcheck disable=SC2086
  "$work/probe" usage $ids >"$work/after.csv"
  # A row counts only when nobody touched the computer and the window that should be in front still was.
  (($("$work/probe" idle) >= seconds)) || disturbed=input
  front=$(osascript -e 'tell application "System Events" to get unix id of first process whose frontmost is true')
  case "$state" in
    visible) [[ "$front" == "$app" ]] || disturbed=front ;;
    unfocused | occluded) [[ "$front" == "$helper" ]] || disturbed=front ;;
  esac
  top_power=$(awk -v app="$app" '$1 == "PID" { sample++ } sample == 2 && $1 + 0 == app { print $2 }' "$work/top.txt")
  awk -F, -v app="$app" -v prefix="$commit,$count,$repeat,$state,$seconds,$disturbed" -v power="${top_power:-unavailable}" '
    NR == FNR { for (i = 2; i <= 7; i++) before[$1, i] = $i; seen[$1] = 1; next }
    seen[$1] {
      side = $1 == app ? "app" : "child"
      for (i = 2; i <= 6; i++) sum[side, i] += $i - before[$1, i]
      sum[side, 7] += $7
    }
    END {
      printf "%s,%.1f,%.1f,%d,%d,%.1f,%d,%s,%.1f,%d,%d,%.1f,%d\n", prefix,
        sum["app", 2], sum["app", 3], sum["app", 4], sum["app", 5], sum["app", 6], sum["app", 7], power,
        sum["child", 2] + sum["child", 3], sum["child", 4], sum["child", 5], sum["child", 6], sum["child", 7]
    }' "$work/before.csv" "$work/after.csv" | tee -a "$out/rows.csv"
}

# Brings the windows to the front again and records how long the first new read of the repository took to show.
time_return() {
  local count=$1 repeat=$2 state=$3 before after=""
  before=$(wc -l <"$data/return.txt" 2>/dev/null || echo 0)
  windows restore "$app"
  for _ in $(seq 1 100); do
    after=$(wc -l <"$data/return.txt" 2>/dev/null || echo 0)
    ((after > before)) && break
    sleep 0.1
  done
  if ((after > before)); then
    printf '%s,%s,%s,%.1f\n' "$count" "$repeat" "$state" "$(tail -n 1 "$data/return.txt")" >>"$out/returns.csv"
  else
    printf '%s,%s,%s,unavailable\n' "$count" "$repeat" "$state" >>"$out/returns.csv"
  fi
}

[[ -f "$out/rows.csv" ]] || echo 'commit,windows,repeat,state,seconds,disturbed,app_cpu_ms,app_collected_children_cpu_ms,app_idle_wakeups,app_interrupt_wakeups,app_energy_mj,app_footprint_kib,app_energy_impact,children_cpu_ms,children_idle_wakeups,children_interrupt_wakeups,children_energy_mj,children_footprint_kib' >"$out/rows.csv"
[[ -f "$out/returns.csv" ]] || echo 'windows,repeat,state,return_ms' >"$out/returns.csv"
{
  printf 'chip: %s\n' "$(sysctl -n machdep.cpu.brand_string)"
  printf 'macOS: %s\n' "$(sw_vers -productVersion)"
  printf 'power: %s\n' "$(pmset -g batt | head -1 | sed -e "s/^Now drawing from //" -e "s/'//g")"
  printf 'low power mode: %s\n' "$(pmset -g | awk '/lowpowermode/ { print $2 }')"
  printf 'load average at start: %s\n' "$(sysctl -n vm.loadavg)"
  printf 'saved conversations: %s, seconds: %s, settle: %s\n' "$conversations" "$seconds" "$settle"
} >"$out/machine.txt"

# The display stays on while this runs, so that sleep does not look like a saving.
caffeinate -d -w $$ &

for repeat in $(seq 1 "$repeats"); do
  for count in $window_counts; do
    prepare "$count"
    # A first launch takes the conversation files into the database. They are removed afterwards, as an installed app keeps
    # none, and every look at them would otherwise be counted.
    start_app
    stop_all
    sleep 2
    rm "$data"/conversations/*.json
    start_app
    # `seq` counts downwards on macOS when the end is below the start, so the bounds are written out.
    for ((number = 2; number <= count; number++)); do
      windows open "$app" "Window $number"
      sleep 3
    done
    [[ $(windows count "$app") == "$count" ]] || { echo "Expected $count windows." >&2; exit 1; }
    windows arrange "$app"
    windows terminal "$app"
    # Start-up work (the index, the first reads) ends before anything is measured.
    sleep 30

    measure "$count" "$repeat" visible
    ((repeat > 1)) || sample "$app" 10 -file "$out/sample-$count-visible.txt" >/dev/null 2>&1 || echo "No stack sample was taken." >&2

    for state in unfocused occluded; do
      mode=focus
      [[ $state == unfocused ]] || mode=cover
      "$work/probe" "$mode" &
      helper=$!
      measure "$count" "$repeat" "$state"
      ((repeat > 1)) || sample "$app" 10 -file "$out/sample-$count-$state.txt" >/dev/null 2>&1 || echo "No stack sample was taken." >&2
      kill "$helper" 2>/dev/null || echo "The $mode window ended early." >&2
      wait "$helper" 2>/dev/null || true
      helper=""
      time_return "$count" "$repeat" "$state"
      sleep 3
    done

    windows minimize "$app"
    measure "$count" "$repeat" minimized
    ((repeat > 1)) || sample "$app" 10 -file "$out/sample-$count-minimized.txt" >/dev/null 2>&1 || echo "No stack sample was taken." >&2
    # Another program takes the keyboard first, so that restoring is a return to the app.
    "$work/probe" focus &
    helper=$!
    sleep 2
    kill "$helper"
    wait "$helper" 2>/dev/null || true
    helper=""
    time_return "$count" "$repeat" minimized

    stop_all
    sleep 2
  done
done
echo "Results are in $out"
