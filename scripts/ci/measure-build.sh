#!/bin/bash
# Usage: scripts/ci/measure-build.sh <label> <executable> <command> [argument...]
# Runs a build command and prints one CSV row of what it cost: `label,wall_seconds,cpu_seconds,peak_rss_mib,binary_bytes`. The
# command's own output goes to standard error, so that standard output holds only the row. Peak memory is the largest resident size
# of one process of the build (in a release build that is a compiler or the linker), not the sum of the processes that run at once.
# Needs `/usr/bin/time`: the BSD one of macOS or the GNU one of Linux.
set -euo pipefail
[[ $# -ge 3 ]] || { echo "Usage: scripts/ci/measure-build.sh <label> <executable> <command> [argument...]" >&2; exit 2; }
label="$1"
binary="$2"
shift 2
export LC_ALL=C

report="$(mktemp)"
trap 'rm -f "$report"' EXIT

# The two `time` programs differ in their flag and in the unit of the peak memory (bytes on macOS, KiB on Linux).
if [[ "$(uname -s)" == Darwin ]]; then
  /usr/bin/time -l -o "$report" "$@" >&2
  wall="$(awk '$2 == "real" { print $1; exit }' "$report")"
  cpu="$(awk '$2 == "real" { printf "%.1f", $3 + $5; exit }' "$report")"
  peak="$(awk '/maximum resident set size/ { printf "%.0f", $1 / 1048576; exit }' "$report")"
else
  /usr/bin/time -f '%e %U %S %M' -o "$report" "$@" >&2
  read -r wall user_seconds system_seconds resident < <(tail -n 1 "$report")
  # `system` is a built-in function of awk, which GNU awk refuses as a variable name.
  cpu="$(awk -v user_time="$user_seconds" -v system_time="$system_seconds" 'BEGIN { printf "%.1f", user_time + system_time }')"
  peak="$(awk -v resident="$resident" 'BEGIN { printf "%.0f", resident / 1024 }')"
fi

[[ -f "$binary" ]] || { echo "The build produced no $binary." >&2; exit 1; }
size="$(wc -c <"$binary" | tr -d ' ')"
printf '%s,%s,%s,%s,%s\n' "$label" "$wall" "$cpu" "$peak" "$size"
