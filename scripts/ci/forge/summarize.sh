#!/bin/bash
# Usage: scripts/ci/forge/summarize.sh <builds.csv>
# Prints, as Markdown, the median of every measure per tool and cache and whether Forge meets the adoption thresholds of
# docs/forge.md. The thresholds are ratios of Forge's median to Cargo's: the largest each may be.
set -euo pipefail
[[ $# -eq 1 && -f "$1" ]] || { echo "Usage: scripts/ci/forge/summarize.sh <builds.csv>" >&2; exit 2; }
export LC_ALL=C

# median <tool> <cache> <column>
median() {
  awk -F, -v tool="$2" -v cache="$3" -v column="$4" '$1 == tool && $2 == cache { print $column }' "$1" | sort -n |
    awk '{ value[NR] = $1 } END { if (NR) print (value[int((NR + 1) / 2)] + value[int(NR / 2) + 1]) / 2 }'
}

echo "| Tool | Cache | Runs | Wall (s) | CPU (s) | Peak memory, one process (MiB) | Executable (bytes) |"
echo "| --- | --- | ---: | ---: | ---: | ---: | ---: |"
for cache in cold warm; do
  for tool in cargo forge; do
    runs="$(awk -F, -v tool="$tool" -v cache="$cache" '$1 == tool && $2 == cache' "$1" | wc -l | tr -d ' ')"
    [[ "$runs" -gt 0 ]] || continue
    printf '| %s | %s | %s | %s | %s | %s | %s |\n' "$tool" "$cache" "$runs" "$(median "$1" "$tool" "$cache" 4)" \
      "$(median "$1" "$tool" "$cache" 5)" "$(median "$1" "$tool" "$cache" 6)" \
      "$(median "$1" "$tool" "$cache" 7 | awk '{ printf "%.0f", $1 }')"
  done
done

echo
echo "| Threshold | Forge / Cargo | Limit | Met |"
echo "| --- | ---: | ---: | --- |"
# threshold <label> <cache> <column> <limit>
threshold() {
  local base candidate
  base="$(median "$1" cargo "$3" "$4")"
  candidate="$(median "$1" forge "$3" "$4")"
  if [[ -z "$base" || -z "$candidate" ]]; then
    echo "| $2 | not measured | $5 | no |"
    return
  fi
  awk -v label="$2" -v base="$base" -v candidate="$candidate" -v limit="$5" \
    'BEGIN { ratio = candidate / base; printf "| %s | %.2f | %s | %s |\n", label, ratio, limit, (ratio <= limit ? "yes" : "no") }'
}
threshold "$1" "Warm build time" warm 4 0.75
threshold "$1" "Cold build time" cold 4 1.10
threshold "$1" "Peak memory" cold 6 1.25
threshold "$1" "Executable size" cold 7 1.10
