#!/bin/bash
# The mobile app's workflows on screen, on macOS with Xcode and XcodeGen: the scripted computer runs here, the app in a new
# simulator that is removed afterwards. Needs no account, signing team or credential.
#   MOBILE_SIMULATOR_TYPE   the simulator's device type (default: iPhone 17)
#   MOBILE_RESULTS          a folder to keep the result bundle of a failed run in
set -euo pipefail

project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$project_dir"
device_type="${MOBILE_SIMULATOR_TYPE:-com.apple.CoreSimulator.SimDeviceType.iPhone-17}"
scratch="$(mktemp -d /tmp/workspace-mobile-ui.XXXXXXXX)"
fixture=""
simulator=""

# Ends what this script started, and only that, and keeps the results of a failed run.
finish() {
  local status=$?
  if [[ -n "$fixture" ]]; then
    kill "$fixture" 2>/dev/null || true
  fi
  if [[ -n "$simulator" ]]; then
    xcrun simctl shutdown "$simulator" 2>/dev/null || true
    xcrun simctl delete "$simulator" 2>/dev/null || true
  fi
  if [[ "$status" -ne 0 && -n "${MOBILE_RESULTS:-}" && -d "$scratch/results.xcresult" ]]; then
    mkdir -p "$MOBILE_RESULTS"
    cp -R "$scratch/results.xcresult" "$MOBILE_RESULTS/"
  fi
  rm -rf -- "$scratch"
}
trap finish EXIT

cargo build --locked -q -p ws-remote --bin remote-fixture
apps/gcode-ios/generate.sh >/dev/null

mkdir "$scratch/project"
git -C "$scratch/project" init -q -b main
# A committed file with an uncommitted line, for the Code and Git screens. The author is made up, so no one's is read.
printf 'First line\n' >"$scratch/project/notes.txt"
git -C "$scratch/project" add notes.txt
git -C "$scratch/project" -c user.name=Fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false commit -q -m 'Add notes'
printf 'Second line\n' >>"$scratch/project/notes.txt"

# The fixture ends when its input does, so a pipe nobody writes to keeps it running.
mkfifo "$scratch/commands"
"${CARGO_TARGET_DIR:-target}/debug/remote-fixture" --project "$(cd "$scratch/project" && pwd -P)" \
  <"$scratch/commands" >"$scratch/output" &
fixture=$!
exec 3>"$scratch/commands"
for _ in $(seq 100); do
  [[ -s "$scratch/output" ]] && break
  kill -0 "$fixture" 2>/dev/null || { echo "The scripted computer did not start." >&2; exit 1; }
  sleep 0.1
done

simulator="$(xcrun simctl create workspace-mobile-ui "$device_type")"
xcrun simctl bootstatus "$simulator" -b >/dev/null

# The runner of the tests reads variables that start with TEST_RUNNER_, without that prefix.
TEST_RUNNER_FIXTURE_LINK="$(head -n 1 "$scratch/output")" xcodebuild test \
  -project apps/gcode-ios/Mobile.xcodeproj -scheme Mobile \
  -destination "platform=iOS Simulator,id=$simulator" \
  -derivedDataPath "${MOBILE_DERIVED_DATA:-target/mobile-ui}" \
  -resultBundlePath "$scratch/results.xcresult" \
  CODE_SIGNING_ALLOWED=YES SWIFT_EMIT_LOC_STRINGS=YES -quiet

scripts/ci/check-mobile-strings.sh "${MOBILE_DERIVED_DATA:-target/mobile-ui}"

# A scheme that ran nothing succeeds too, so the count is read and said.
passed="$(xcrun xcresulttool get test-results summary --path "$scratch/results.xcresult" | sed -n 's/.*"passedTests" : \([0-9]*\).*/\1/p' | head -n 1)"
echo "Tests passed in the simulator: ${passed:-0}"
[[ "${passed:-0}" -gt 0 ]]
