#!/bin/bash
# Usage: scripts/ci/forge/compare-artifacts.sh <standard-executable> <forge-executable>
# Fails when the Forge-built executable does not link the same dynamic libraries as the standard one or, on macOS, asks for
# another minimum system version. Sizes are only reported.
set -euo pipefail
[[ $# -eq 2 && -f "$1" && -f "$2" ]] || { echo "Usage: scripts/ci/forge/compare-artifacts.sh <standard-executable> <forge-executable>" >&2; exit 2; }
export LC_ALL=C

# The dynamic libraries an executable asks the loader for.
libraries() {
  if [[ "$(uname -s)" == Darwin ]]; then
    otool -L "$1" | tail -n +2 | awk '{ print $1 }' | sort
  else
    readelf -d "$1" | awk -F'[][]' '/\(NEEDED\)/ { print $2 }' | sort
  fi
}

# The oldest system version a Mach-O executable runs on.
minimum_system() {
  otool -l "$1" | awk '$1 == "cmd" { build = ($2 == "LC_BUILD_VERSION") } build && $1 == "minos" { print $2; exit }'
}

status=0
echo "Executable size: standard $(wc -c <"$1" | tr -d ' ') bytes, Forge $(wc -c <"$2" | tr -d ' ') bytes."
if differences="$(diff <(libraries "$1") <(libraries "$2"))"; then
  echo "Dynamic libraries: identical."
else
  echo "Dynamic libraries differ (< standard, > Forge):"
  echo "$differences"
  status=1
fi
if [[ "$(uname -s)" == Darwin ]]; then
  standard="$(minimum_system "$1")"
  forge="$(minimum_system "$2")"
  if [[ -n "$standard" && "$standard" == "$forge" ]]; then
    echo "Minimum system version: $standard for both."
  else
    echo "Minimum system version differs: standard ${standard:-unknown}, Forge ${forge:-unknown}."
    status=1
  fi
fi
exit "$status"
