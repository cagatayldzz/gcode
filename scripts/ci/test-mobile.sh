#!/bin/bash
# The mobile app's checks, on macOS with Xcode and XcodeGen: the tests of its package, then the paired workflow in a simulator made
# for the run, against a scripted host on this machine (crates/remote/tests/fixtures/paired_host.rs). Needs no account, signing
# team or credential: the simulator build is signed to run locally.
#   MOBILE_RESULTS   where the result bundle of the simulator tests is left; removed with the rest when not set
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/mobile.XXXXXX")"
host=""
simulator=""
# Only the host and the simulator made here are removed.
cleanup() {
  if [[ -n "$host" ]]; then kill "$host" 2>/dev/null || true; fi
  if [[ -n "$simulator" ]]; then xcrun simctl delete "$simulator" || true; fi
  rm -rf -- "$work"
}
trap cleanup EXIT

# The link is printed once the host listens.
wait_for_link() {
  for _ in $(seq 100); do
    [[ -s "$work/link" ]] && break
    kill -0 "$host" 2>/dev/null || { echo "The paired host did not start." >&2; exit 1; }
    sleep 0.1
  done
  [[ -s "$work/link" ]] || { echo "The paired host printed no pairing link." >&2; exit 1; }
}

swift test --package-path apps/gcode-ios/Core

# Built apart from running it, so that the process that is stopped above is the host itself.
cargo build --locked -p ws-remote --example paired-host
"${CARGO_TARGET_DIR:-target}/debug/examples/paired-host" >"$work/link" &
host=$!
wait_for_link

# The preview workflow runs here on the Mac, against a host of its own, since it starts a conversation: a fixture page over a
# tunnel in a web view, and its screenshot back to the host.
PAIRING_LINK="$(head -n 1 "$work/link")" swift test --package-path apps/gcode-ios/Core --filter previewsASharedPageAndSendsItsScreenshot
kill "$host"
wait "$host" 2>/dev/null || true
: >"$work/link"
"${CARGO_TARGET_DIR:-target}/debug/examples/paired-host" >"$work/link" &
host=$!
wait_for_link

apps/gcode-ios/generate.sh

# A new device, so that nothing is paired or kept from an earlier run: the newest plain iPhone on the newest installed iOS that has
# one. A runtime can list other shapes only, whose screens lay the app out differently.
read -r runtime device < <(xcrun simctl list runtimes --json | jq -r '
  [.runtimes[] | select(.platform == "iOS" and .isAvailable) | .identifier as $runtime | (.version | split(".") | map(tonumber)) as $version
    | .supportedDeviceTypes[] | select(.name | test("^iPhone [0-9]+$"))
    | {runtime: $runtime, device: .identifier, rank: [$version, (.name | ltrimstr("iPhone ") | tonumber)]}]
  | max_by(.rank) | "\(.runtime) \(.device)"')
simulator="$(xcrun simctl create mobile-workflow "$device" "$runtime")"
xcrun simctl bootstatus "$simulator" -b

# The test reads the link from its environment, which the prefix hands to the test runner.
TEST_RUNNER_PAIRING_LINK="$(head -n 1 "$work/link")" xcodebuild test \
  -project apps/gcode-ios/Mobile.xcodeproj -scheme Mobile -destination "platform=iOS Simulator,id=$simulator" \
  -derivedDataPath "$work/derived" -resultBundlePath "${MOBILE_RESULTS:-$work/results}.xcresult"
