#!/bin/bash
# Usage: scripts/dev/summarize-baseline.sh [--thresholds] <results.csv>
# Reads the rows of `measure-baseline.sh`. Prints the median, lowest and highest value of every figure of every workload, or with
# `--thresholds` the largest median a later run on the same machine may have: the highest value seen, plus three times the spread
# between the runs, but at least a tenth of the median. A figure that could not be taken stays `unavailable`, which is not zero.
# Figures that are not costs (how many frames were timed, how long the replayed stream took) get no threshold.
set -euo pipefail
mode=summary
if [[ "${1:-}" == --thresholds ]]; then
  mode=thresholds
  shift
fi
results="${1:?usage: summarize-baseline.sh [--thresholds] <results.csv>}"
export LC_ALL=C

if [[ $mode == summary ]]; then
  echo "build,turns,windows,metric,unit,runs,median,min,max"
else
  echo "build,turns,windows,metric,unit,max_median"
fi

# Sorted by workload, figure and value, so that each group arrives in order and its median is in the middle.
awk -F, '$1 != "build" && NF == 8' "$results" |
  sort -t, -k1,1 -k2,2n -k3,3n -k6,6 -k7,7g |
  awk -F, -v mode="$mode" '
    function number(value) { return value == int(value) ? sprintf("%d", value) : sprintf("%.3f", value) }
    function finish(    median, spread, margin, limit) {
      if (key == "") return
      if (mode == "thresholds") {
        if (metric == "frame_count" || metric == "stream_duration") return
        if (count == 0) { print key "," unit ",unavailable"; return }
      } else if (count == 0) { print key "," unit ",0,unavailable,unavailable,unavailable"; return }
      median = count % 2 ? values[(count + 1) / 2] : (values[count / 2] + values[count / 2 + 1]) / 2
      if (mode == "summary") { print key "," unit "," count "," number(median) "," number(values[1]) "," number(values[count]); return }
      spread = values[count] - values[1]
      margin = 3 * spread > median / 10 ? 3 * spread : median / 10
      limit = values[count] + margin
      print key "," unit "," number(limit)
    }
    {
      next_key = $1 "," $2 "," $3 "," $6
      if (next_key != key) { finish(); key = next_key; metric = $6; unit = $8; count = 0 }
      if ($7 != "unavailable") values[++count] = $7 + 0
    }
    END { finish() }
  '
