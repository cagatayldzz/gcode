#!/bin/bash
# Usage: scripts/ci/test-linux-desktop.sh <executable>
# Runs inside `dbus-run-session` on a Linux runner: the Secret Service adapter against a real GNOME Keyring, then the app under X11
# (Xvfb) and under Wayland (a headless Weston).
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/test-linux-desktop.sh <executable>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"

# A keyring of this run only, unlocked with a fixed password: nothing secret is ever in it.
printf 'ci' | gnome-keyring-daemon --unlock --components=secrets >/dev/null
REQUIRE_SYSTEM_VAULT=1 cargo test --locked -p ws-hosting --test system_vault

echo "== X11"
xvfb-run -a env -u WAYLAND_DISPLAY bash "$root/scripts/ci/smoke-launch.sh" "$1"

echo "== Wayland"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$(mktemp -d)}"
chmod 700 "$XDG_RUNTIME_DIR"
weston --backend=headless --socket=smoke --idle-time=0 >/dev/null 2>&1 &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do [[ -S "$XDG_RUNTIME_DIR/smoke" ]] && break; sleep 0.2; done
env -u DISPLAY WAYLAND_DISPLAY=smoke bash "$root/scripts/ci/smoke-launch.sh" "$1"
