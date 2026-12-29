#!/bin/bash
# The output of a test run lists its results without gaps, keeps failures whole and keeps the command's status.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A file that passes, one without tests and one that fails.
cat >"$work/log" <<'LOG'
     Running tests/mouse.rs (target/debug/build/ws-terminal/0a/out/mouse-0a)

running 1 test
test a_press ... ok

test result: ok. 1 passed; 0 failed

     Running unittests src/lib.rs (target/debug/build/ws-version/0b/out/ws_version-0b)

running 0 tests

test result: ok. 0 passed; 0 failed

     Running tests/keys.rs (target/debug/deps/keys-0c)

running 1 test
test a_key ... FAILED

failures:

---- a_key stdout ----
assertion failed

failures:
    a_key

test result: FAILED. 0 passed; 1 failed
LOG

status=0
output="$(bash scripts/ci/tidy-test-output.sh bash -c 'cat "$1"; exit 3' run "$work/log")" || status=$?

assert_eq "3" "$status" "the status of the tests is kept"
assert_eq $'     Running tests/mouse.rs [ws-terminal]\ntest a_press ... ok\n     Running tests/keys.rs\ntest a_key ... FAILED\nfailures:\n\n---- a_key stdout ----\nassertion failed\n\nfailures:\n    a_key\n\ntest result: FAILED. 0 passed; 1 failed' "$output" "passing files close up and a failure stays whole"
