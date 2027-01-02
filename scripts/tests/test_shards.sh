#!/bin/bash
# The test shards of CI: a failed package discovery fails the shard, and the shards together cover each package once.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fixtures="$PWD/scripts/tests/fixtures/shards"
log="$work/cargo.log"

# Run one shard against the fake cargo, leaving its output in $output, its status in $status and its cargo calls in $log.
# CI's profile flags are cleared so that the recorded calls are the same everywhere.
run_shard() {
  local metadata="$1" coverage="$2" shard="$3" metadata_status="${4:-0}"
  : >"$log"
  status=0
  output="$(PATH="$fixtures:$PATH" CI_CARGO_FLAGS=--locked FAKE_CARGO_LOG="$log" FAKE_METADATA="$fixtures/$metadata" \
    FAKE_METADATA_STATUS="$metadata_status" bash scripts/ci/test-workspace.sh "$coverage" test "$shard" 2>&1)" || status=$?
}

# Discovery must fail both CI shards and never reach the test runner, whatever the reason.
assert_discovery_fails() {
  local metadata="$1" metadata_status="$2" label="$3" shard
  for shard in 1/2 2/2; do
    run_shard "$metadata" core "$shard" "$metadata_status"
    assert_eq "yes" "$([[ $status -ne 0 ]] && echo yes || echo no)" "$label fails shard $shard"
    assert_eq "" "$(cat "$log")" "$label runs no tests in shard $shard"
  done
}

assert_discovery_fails no_output.json 101 "a failing cargo metadata"
# A complete list from a command that then fails is not to be trusted either.
assert_discovery_fails packages.json 101 "cargo metadata failing after its output"
assert_discovery_fails no_output.json 0 "silent cargo metadata"
assert_discovery_fails truncated.json 0 "truncated JSON"
assert_discovery_fails not_json.json 0 "output that is not JSON"
assert_discovery_fails no_package_list.json 0 "JSON without a package list"
assert_discovery_fails empty_list.json 0 "an empty package list"
assert_discovery_fails nameless_package.json 0 "a package without a name"
assert_discovery_fails interface_only.json 0 "a list with nothing eligible"

# The assignment follows the sorted names, so it does not change with the order cargo reports them in.
run_shard packages.json core 1/2
assert_eq "0" "$status" "the first shard passes"
assert_eq "test --locked -p ws-cli -p ws-index -p ws-storage" "$(cat "$log")" "the first shard takes every other package"
run_shard packages.json core 2/2
assert_eq "0" "$status" "the second shard passes"
assert_eq "test --locked -p ws-git -p ws-product -p ws-terminal" "$(cat "$log")" "the second shard takes the rest"

core="ws-cli ws-git ws-index ws-product ws-storage ws-terminal"
full="ws-app ws-cli ws-desktop ws-git ws-index ws-product ws-simulations ws-spotify ws-storage ws-terminal ws-ui"
# Every eligible package is selected exactly once across the shards, also when there are more shards than packages.
for coverage in core full; do
  for total in 1 2 4 8 16; do
    : >"$work/selected"
    for ((index = 1; index <= total; index++)); do
      run_shard packages.json "$coverage" "$index/$total"
      assert_eq "0" "$status" "$coverage shard $index/$total passes"
      tr ' ' '\n' <"$log" | grep '^ws-' >>"$work/selected" || true
    done
    # Sorted but not deduplicated: a package selected twice shows up twice.
    assert_eq "${!coverage}" "$(LC_ALL=C sort "$work/selected" | tr '\n' ' ' | sed 's/ $//')" \
      "$total $coverage shards cover each package once"
  done
done

# The three macOS parts of the release select the whole workspace and together name every test target.
assert_part() {
  local part="$1" expected="$2"
  run_shard targets.json "$part" ""
  assert_eq "0" "$status" "$part passes"
  assert_eq "$expected" "$(cat "$log")" "$part runs its test targets"
}
assert_part macos-windows "test --locked --workspace --test remote --test window --test window_render"
assert_part macos-interface "test --locked --workspace --test explorer --test inbox"
assert_part macos-packages "test --locked --workspace --lib --bins --test inbox --test keymap"
run_shard no_output.json macos-windows "" 101
assert_eq "yes" "$([[ $status -ne 0 ]] && echo yes || echo no)" "a failing cargo metadata fails a macOS part"
assert_eq "" "$(cat "$log")" "a macOS part runs no tests without the list of targets"

run_shard packages.json core 8/8
assert_contains "Shard 8/8 has no packages." "$output" "a shard beyond the package count says that it is empty"
assert_eq "" "$(cat "$log")" "an empty shard runs no tests"

finish
