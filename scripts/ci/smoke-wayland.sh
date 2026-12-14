#!/bin/bash
# Usage: xvfb-run -a scripts/ci/smoke-wayland.sh <executable>
# Starts Weston as a window of the surrounding X server, then the app as its Wayland client. The X11 backend is used because it
# provides an input seat (wl_seat), which the app requires and the headless backend does not have.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/smoke-wayland.sh <executable>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"

export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$(mktemp -d)}"
chmod 700 "$XDG_RUNTIME_DIR"
log="$(mktemp)"
# Software rendering: a runner has no graphics card.
weston --backend=x11 --renderer=pixman --socket=smoke --idle-time=0 >"$log" 2>&1 &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true; rm -f "$log"' EXIT
for _ in $(seq 1 50); do [[ -S "$XDG_RUNTIME_DIR/smoke" ]] && break; sleep 0.2; done
if [[ ! -S "$XDG_RUNTIME_DIR/smoke" ]]; then
  echo "Weston did not start:" >&2
  cat "$log" >&2
  exit 1
fi
env -u DISPLAY WAYLAND_DISPLAY=smoke bash "$root/scripts/ci/smoke-launch.sh" "$1"
