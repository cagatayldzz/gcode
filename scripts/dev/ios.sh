#!/bin/bash
# Builds the iOS app for a simulator.
#   scripts/dev/ios.sh install [launch arguments]   build, install and start it
# The simulator is an iPhone 15; IOS_SIMULATOR names another one (its name or identifier).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
app="$root/apps/gcode-ios"
usage="Usage: scripts/dev/ios.sh install [launch arguments]"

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
}

case "${1:-}" in
  install) shift; install "$@" ;;
  *) echo "$usage" >&2; exit 2 ;;
esac
