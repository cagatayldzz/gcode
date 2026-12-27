#!/bin/bash
# Usage: scripts/ci/test-linux-desktop.sh <executable>
# Runs inside `dbus-run-session` on a Linux runner: the Secret Service adapter against a real GNOME Keyring, then the app under X11
# (Xvfb) and under Wayland (Weston inside another Xvfb).
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/test-linux-desktop.sh <executable>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"

# A keyring of this run only, unlocked with a fixed password: nothing secret is ever in it.
printf 'ci' | gnome-keyring-daemon --unlock --components=secrets >/dev/null
REQUIRE_SYSTEM_VAULT=1 cargo test --locked -p ws-hosting --test system_vault

echo "== No credential store"
# A session bus that is not there is how a desktop without a Secret Service looks to the app.
DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent EXPECT_NO_VAULT=1 cargo test --locked -p ws-hosting --test system_vault

echo "== Clipboard (X11)"
# Only under X11: a Wayland client may set the clipboard after real input, which a runner does not have.
REQUIRE_SYSTEM_CLIPBOARD=1 xvfb-run -a env -u WAYLAND_DISPLAY cargo test --locked -p ws-desktop --test clipboard --test shortcuts

echo "== X11"
xvfb-run -a env -u WAYLAND_DISPLAY bash "$root/scripts/ci/smoke-launch.sh" "$1"

echo "== Wayland"
xvfb-run -a env -u WAYLAND_DISPLAY bash "$root/scripts/ci/smoke-wayland.sh" "$1"
