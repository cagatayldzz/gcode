#!/bin/bash
# Usage:
#   scripts/ci/tidy-test-output.sh cargo test [arguments]
#
# Runs a test command and prints its results one below the other: without blank lines, counts of tests, the summaries of files
# that passed and the headers of files with no tests. From the first failure list to its summary nothing is changed. Exits with
# the command's status. `report-warnings.sh` reads these logs, so warnings, slow tests and `Running` headers are kept.
set -euo pipefail

# Both streams go through one pipe, so that a header stays above its own tests.
"$@" 2>&1 | awk '
  # Lines are matched without colours and carriage returns, and printed as they came.
  { plain = $0; gsub(/\033\[[0-9;]*m/, "", plain); sub(/\r$/, "", plain) }
  # A failure is read in full, blank lines included.
  plain == "failures:" { failing = 1 }
  failing {
    if (header != "") { print header; header = "" }
    print
    if (plain ~ /^test result:/) failing = 0
    fflush()
    next
  }
  plain == "" || plain ~ /^running [0-9]+ tests?$/ || plain ~ /^test result: ok\./ { next }
  # A header waits for the first line of its file, so that a file without tests leaves nothing. The long path of the binary
  # gives way to the name of its crate, where the path says it.
  plain ~ /^ +(Running|Doc-tests) / {
    header = plain
    crate = ""
    if (match(header, /[\/\\]build[\/\\][^\/\\]+[\/\\]/)) crate = substr(header, RSTART + 7, RLENGTH - 8)
    sub(/ \(.*\)$/, "", header)
    if (crate != "") header = header " [" crate "]"
    next
  }
  {
    if (header != "") { print header; header = "" }
    print
    fflush()
  }'
