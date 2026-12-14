#!/bin/bash
# Usage: scripts/ci/smoke-launch.sh <executable>
# Starts the built app with a scratch data folder and requires that it is still running after a while and wrote no crash report.
# The caller provides the display (X11, Wayland or the Windows desktop).
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/smoke-launch.sh <executable>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
prefix="$("$root/scripts/lib/product.sh" env_prefix)"
data="$(mktemp -d)"
export "${prefix}_DATA_DIR=$data"

"$1" >"$data/output.log" 2>&1 &
app=$!
sleep "${SMOKE_SECONDS:-20}"
status=0
if ! kill -0 "$app" 2>/dev/null; then
  echo "The app stopped within ${SMOKE_SECONDS:-20} seconds:" >&2
  status=1
fi
if compgen -G "$data/logs/crash-*" >/dev/null; then
  echo "The app wrote a crash report:" >&2
  cat "$data"/logs/crash-* >&2
  status=1
fi
cat "$data/output.log"
kill "$app" 2>/dev/null || true
wait "$app" 2>/dev/null || true
rm -rf "$data"
exit "$status"
