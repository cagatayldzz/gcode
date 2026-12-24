#!/bin/bash
# Usage: scripts/ci/forge/report-fallbacks.sh <build-log>
# Prints, as Markdown, the lines in which Forge says that it used LLVM instead of its own backend.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/forge/report-fallbacks.sh <build-log>" >&2; exit 2; }
if [[ ! -f "$1" ]]; then
  echo "No build log: the build did not start."
  exit 0
fi
warnings="$(grep -E '^forge: (warning|error):' "$1" | sort -u || true)"
if [[ -z "$warnings" ]]; then
  echo "Forge reported no fallback or error."
else
  echo "Forge fallbacks and errors:"
  echo '```'
  echo "$warnings"
  echo '```'
fi
