#!/bin/bash
# Builds the iOS app for a simulator and pairs it.
#   scripts/dev/ios.sh install [launch arguments]   build, install, start it and pair it if the code is on screen
#   scripts/dev/ios.sh pair                         read the pairing code off the Mac's screen and open it in the simulator
# The simulator is an iPhone 15; IOS_SIMULATOR names another one (its name or identifier).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
app="$root/apps/gcode-ios"
usage="Usage: scripts/dev/ios.sh install [launch arguments] | pair"

# The identifier of the first available simulator on the lines that contain the text. Nothing when there is none.
find_simulator() {
  xcrun simctl list devices available | grep -F -- "$1" |
    grep -oE '[0-9A-F]{8}-([0-9A-F]{4}-){3}[0-9A-F]{12}' | head -n 1 || true
}

install() {
  local wanted="${IOS_SIMULATOR:-}" udid bundle_id developer window
  # The parenthesis after a name keeps "iPhone 15" from matching "iPhone 15 Pro"; an identifier is found without it.
  udid="$(find_simulator "${wanted:-iPhone 15} (")"
  [[ -n "$udid" || -z "$wanted" ]] || udid="$(find_simulator "($wanted)")"
  [[ -n "$udid" ]] || { echo "Simulator not found: ${wanted:-iPhone 15}. Create one in Xcode or set IOS_SIMULATOR." >&2; exit 1; }

  "$app/generate.sh"
  # The simulator signs to run locally, which needs no team and keeps the Keychain usable.
  xcodebuild build \
    -project "$app/Mobile.xcodeproj" -scheme Mobile \
    -destination "id=$udid" -derivedDataPath "$app/DerivedData" \
    -quiet

  bundle_id="$("$root/scripts/lib/product.sh" bundle_id).ios"
  # Booting fails when the simulator already runs; bootstatus then waits until it is ready either way.
  xcrun simctl boot "$udid" 2>/dev/null || true
  xcrun simctl bootstatus "$udid" -b >/dev/null
  xcrun simctl install "$udid" "$app/DerivedData/Build/Products/Debug-iphonesimulator/Mobile.app"
  # A running app would keep the old build on screen.
  xcrun simctl terminate "$udid" "$bundle_id" 2>/dev/null || true
  xcrun simctl launch "$udid" "$bundle_id" "$@"

  # The simulator's window is Simulator in older Xcode versions and DeviceHub in newer ones.
  developer="$(xcode-select -p)"
  for window in "$developer/Applications/Simulator.app" "$developer/../Applications/DeviceHub.app"; do
    if [[ -d "$window" ]]; then
      open "$window" --args -CurrentDeviceUDID "$udid"
      break
    fi
  done

  pair "$udid"
}

# A simulator has no camera, so the code is read from pictures of the Mac's screens instead. The app asks before it pairs.
pair() {
  local target="$1" prefix link=""
  prefix="$("$root/scripts/lib/product.sh" slug)://pair?"
  # Global, so that the trap still finds it: the pictures show whatever is on screen and must not stay behind.
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  xcrun swiftc -O "$root/scripts/dev/qr.swift" -o "$work/qr"

  # A minute by the clock, since reading whole screens takes seconds, so that the settings can still be opened; a simulator that is already paired needs nothing here.
  echo "Looking for the pairing code: open Settings → Mobile on the computer and keep the code visible."
  local deadline=$((SECONDS + 60))
  while ((SECONDS < deadline)); do
    # One file for each display; those without a display are not written and are skipped by the reader.
    # A refused recording permission fails here; the message after the loop says what to allow.
    screencapture -x "$work/1.png" "$work/2.png" "$work/3.png" "$work/4.png" 2>/dev/null || true
    if link="$("$work/qr" "$prefix" "$work"/*.png)"; then
      break
    fi
    sleep 1
  done
  # Not a failure: after an install the app usually keeps its pairing and no code is on screen.
  [[ -n "$link" ]] || {
    echo "No pairing code found, so nothing was paired. To pair, keep the code visible and allow this terminal to record" \
      "the screen (System Settings → Privacy & Security → Screen & System Audio Recording)."
    return 0
  }
  # The link holds the pairing secret, so it is not printed.
  xcrun simctl openurl "$target" "$link"
  echo "Found it. Confirm with Pair in the simulator."
}

case "${1:-}" in
  pair) pair "${IOS_SIMULATOR:-booted}" ;;
  install) shift; install "$@" ;;
  *) echo "$usage" >&2; exit 2 ;;
esac
