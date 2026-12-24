#!/bin/bash
# The standard compiler is the default, and Forge is refused where it is not validated, with the reason. No compiler is run.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/ci/forge/target.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# Stand-ins that only say they were called.
for tool in cargo forge; do
  cp "scripts/tests/fixtures/backend-tool.sh" "$work/$tool"
  chmod +x "$work/$tool"
done
# The script builds in its own checkout, so it runs on a copy of the files it reads.
mkdir -p "$work/root/scripts/build" "$work/root/scripts/ci/forge"
cp scripts/build/executable.sh "$work/root/scripts/build/"
cp scripts/ci/forge/pin.env scripts/ci/forge/target.sh scripts/ci/forge/validated-targets "$work/root/scripts/ci/forge/"
build() { PATH="$work:$PATH" CALLS="$work/calls" bash "$work/root/scripts/build/executable.sh" release 2>&1; }

: >"$work/calls"
build >/dev/null
assert_eq "cargo build --locked -p ws-desktop --release" "$(cat "$work/calls")" "cargo is the default"

: >"$work/calls"
output="$(BUILD_BACKEND=forge build)"
assert_contains "not a validated Forge target" "$output" "the log says why Forge is not used"
assert_eq "cargo build --locked -p ws-desktop --release" "$(cat "$work/calls")" "an unvalidated target is built by cargo"

: >"$work/calls"
PATH="$work:$PATH" CALLS="$work/calls" bash "$work/root/scripts/build/executable.sh" release ws-session-host >/dev/null 2>&1
assert_eq "cargo build --locked -p ws-desktop --release -p ws-session-host" "$(cat "$work/calls")" "extra packages share the call"

assert_fails "an unknown backend is refused" env BUILD_BACKEND=other bash "$work/root/scripts/build/executable.sh" release

# A validated target with a failing Forge build falls back, and validation does not.
host_target >>"$work/root/scripts/ci/forge/validated-targets"
: >"$work/calls"
output="$(BUILD_BACKEND=forge FORGE_FAILS=1 build)"
assert_contains "the Forge build failed" "$output" "a failed build falls back visibly"
assert_contains "cargo build" "$(cat "$work/calls")" "the fallback is cargo's"
assert_fails "validation never falls back" env BUILD_BACKEND=forge FORGE_VALIDATION=1 FORGE_FAILS=1 PATH="$work:$PATH" \
  CALLS="$work/calls" bash "$work/root/scripts/build/executable.sh" release

finish
