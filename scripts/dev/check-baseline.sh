#!/bin/bash
# Usage: scripts/dev/check-baseline.sh <results.csv> <thresholds.csv>
# Fails when the median of a figure in a new run of `measure-baseline.sh` is above its threshold, when a figure that had a threshold
# can no longer be taken or was not run, or when a figure has no threshold row. A figure whose threshold is `unavailable` is
# reported as such and passes. Both files must come from the same machine.
set -euo pipefail
results="${1:?usage: check-baseline.sh <results.csv> <thresholds.csv>}"
thresholds="${2:?usage: check-baseline.sh <results.csv> <thresholds.csv>}"
export LC_ALL=C

bash "$(dirname "$0")/summarize-baseline.sh" "$results" |
  awk -F, '
    FNR == 1 { next }
    # The first file holds the thresholds, the second the summary of the new results.
    FNR == NR { limit[$1 "," $2 "," $3 "," $4] = $6; next }
    {
      key = $1 "," $2 "," $3 "," $4
      if ($4 == "frame_count" || $4 == "stream_duration") next
      seen[key] = 1
      if (!(key in limit)) { print "NO LIMIT     " key; failed = 1 }
      else if (limit[key] == "unavailable") print "unavailable  " key
      else if ($7 == "unavailable") { print "MISSING      " key ": could not be taken"; failed = 1 }
      else if ($7 + 0 > limit[key] + 0) { print "OVER         " key ": " $7 " > " limit[key] " " $5; failed = 1 }
      else print "ok           " key ": " $7 " <= " limit[key] " " $5
    }
    END {
      for (key in limit) if (!(key in seen)) { print "MISSING      " key " did not run"; failed = 1 }
      exit failed
    }
  ' "$thresholds" -
