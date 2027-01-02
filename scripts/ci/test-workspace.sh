#!/bin/bash
# Run the same Rust coverage in CI and release. New workspace members are included by default.
set -euo pipefail

# The core runners lack the native GUI dependencies, so these packages have their own selection.
interface=(ws-app ws-desktop ws-simulations ws-spotify ws-ui)
# The release splits the full coverage on macOS into three jobs that run side by side. `macos-windows` is the interface's test
# binaries that drive whole windows, which take the longest to run; `macos-interface` the rest of the interface's;
# `macos-packages` every other package's.
window_tests=(window window_render remote)
excluded=()
case "$1" in
  core) excluded=("${interface[@]}") ;;
  full | interface | macos-windows | macos-interface | macos-packages) ;;
  *) echo "Expected core, interface, full or a macOS part of the workspace coverage." >&2; exit 2 ;;
esac
selection=(--workspace)
if [[ "$1" == interface ]]; then
  selection=()
  for name in "${interface[@]}"; do selection+=(-p "$name"); done
fi
# An empty array is unbound in the Bash 3.2 that macOS ships, so expand it only when it has elements.
for name in ${excluded[@]+"${excluded[@]}"}; do selection+=(--exclude "$name"); done

# The macOS parts all select the whole workspace and then name test targets: Cargo picks features by the selected packages, so
# with the same selection the three jobs build their dependencies alike and share one cache. Selecting with `-p` or `--exclude`
# would rebuild part of the window toolkit.
if [[ "$1" == macos-* ]]; then
  # One line per test target: the package, then the target. Read in full first, so that a failed discovery fails the job.
  if ! targets="$(cargo metadata --no-deps --format-version 1 --locked |
    jq -r '.packages[] | .name as $package | .targets[] | select(.kind == ["test"]) | "\($package) \(.name)"' |
    LC_ALL=C sort -k2)" || [[ -z "$targets" ]]; then
    echo "Could not list the test targets of the workspace." >&2; exit 1
  fi
  names=()
  previous=""
  while read -r package name; do
    case "$1" in
      macos-windows) [[ "$package" == ws-ui && " ${window_tests[*]} " == *" $name "* ]] || continue ;;
      macos-interface) [[ "$package" == ws-ui && " ${window_tests[*]} " != *" $name "* ]] || continue ;;
      macos-packages) [[ "$package" != ws-ui ]] || continue ;;
    esac
    # A name that two packages share is given once; Cargo runs it in both.
    if [[ "$name" != "$previous" ]]; then names+=(--test "$name"); fi
    previous="$name"
  done <<<"$targets"
  if (( ${#names[@]} == 0 )); then echo "No test target is eligible for $1 coverage." >&2; exit 1; fi
  # The unit tests of libraries and programs belong to one part only. There are no documentation tests in the interface, and
  # those of the core packages run in the core tests.
  if [[ "$1" == macos-packages ]]; then names=(--lib --bins "${names[@]}"); fi
  selection=(--workspace "${names[@]}")
fi

# An optional shard such as 1/2 keeps every n-th package of the selection, so parallel jobs together cover each package once. The
# list comes from the workspace itself, so new members are assigned to a shard without editing this file.
shard="${3:-}"
if [[ -n "$shard" ]]; then
  if [[ ! "$shard" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || (( BASH_REMATCH[1] > BASH_REMATCH[2] )); then
    echo "Expected a shard such as 1/2." >&2; exit 2
  fi
  index="${BASH_REMATCH[1]}"
  total="${BASH_REMATCH[2]}"
  selection=()
  position=0
  # The list is read in full before any package is assigned: a shard must not pass because discovery failed. With pipefail the
  # status covers cargo and jq, and jq rejects output that is not a non-empty list of named packages.
  if ! packages="$(cargo metadata --no-deps --format-version 1 --locked |
    jq -r '.packages
      | if type == "array" and length > 0 and all(.[]; .name | type == "string" and length > 0) then .[].name
        else error("expected a non-empty list of named packages") end' |
    LC_ALL=C sort)"; then
    echo "Could not list the workspace packages." >&2; exit 1
  fi
  # jq accepts empty input without printing anything, so silence from cargo is checked here.
  if [[ -z "$packages" ]]; then echo "Could not list the workspace packages: the list is empty." >&2; exit 1; fi
  # Sorted names keep the assignment stable between runs, which keeps each shard's cache useful.
  while IFS= read -r name; do
    if [[ " ${excluded[*]-} " == *" $name "* ]]; then continue; fi
    if (( position % total == index - 1 )); then selection+=(-p "$name"); fi
    position=$((position + 1))
  done <<<"$packages"
  # Exclusions that leave nothing mean the list is not the expected workspace.
  if (( position == 0 )); then echo "No package of the workspace is eligible for $1 coverage." >&2; exit 1; fi
  # With more shards than eligible packages some receive none, and have nothing to run.
  if (( ${#selection[@]} == 0 )); then echo "Shard $shard has no packages."; exit 0; fi
fi

# Split CI's profile overrides into flags without evaluating them as shell code.
read -r -a flags <<<"${CI_CARGO_FLAGS:---locked}"
case "${2:-test}" in
  check) cargo check "${flags[@]}" "${selection[@]}" --all-targets ;;
  lint) cargo clippy "${flags[@]}" "${selection[@]}" --all-targets -- -D warnings ;;
  test) bash "$(dirname "$0")/tidy-test-output.sh" cargo test "${flags[@]}" "${selection[@]}" ;;
  # The tests compiled and not run, so that a caller can tell a failed build from a failed test.
  build) cargo test "${flags[@]}" "${selection[@]}" --no-run ;;
  # Only that it compiles: what the oldest supported compiler is asked.
  check) cargo check "${flags[@]}" "${selection[@]}" --all-targets ;;
  # The tests with generated input; PROPTEST_CASES says how many cases each tries.
  fuzz) cargo test "${flags[@]}" "${selection[@]}" --test '*_fuzz' ;;
  # A line coverage report of the tests, in lcov form and as a table.
  coverage)
    cargo llvm-cov "${flags[@]}" "${selection[@]}" --lcov --output-path coverage.lcov
    cargo llvm-cov report --summary-only
    ;;
  *) echo "Expected lint, test, build, check, fuzz or coverage." >&2; exit 2 ;;
esac
