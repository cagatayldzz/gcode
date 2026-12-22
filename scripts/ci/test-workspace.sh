#!/bin/bash
# Run the same Rust coverage in CI and release. New workspace members are included by default.
set -euo pipefail

# The Linux core runner lacks the native GUI dependencies. The macOS workspace job covers these packages.
excluded=()
case "$1" in
  core) excluded=(ws-app ws-desktop ws-simulations ws-ui) ;;
  full) ;;
  # The two halves of `full`, for parallel runners: the interface package, and every other one.
  interface) ;;
  others) excluded=(ws-ui) ;;
  *) echo "Expected core, full, interface or others." >&2; exit 2 ;;
esac
selection=(--workspace)
if [[ "$1" == interface ]]; then selection=(-p ws-ui); fi
# An empty array is unbound in the Bash 3.2 that macOS ships, so expand it only when it has elements.
for name in ${excluded[@]+"${excluded[@]}"}; do selection+=(--exclude "$name"); done

# An optional shard such as 1/2 keeps every n-th package of the selection, so parallel jobs together cover each package once. The
# list comes from the workspace itself, so new members are assigned to a shard without editing this file.
shard="${3:-}"
targets=()
if [[ -n "$shard" ]]; then
  if [[ ! "$shard" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || (( BASH_REMATCH[1] > BASH_REMATCH[2] )); then
    echo "Expected a shard such as 1/2." >&2; exit 2
  fi
  index="${BASH_REMATCH[1]}"
  total="${BASH_REMATCH[2]}"
  selection=()
  position=0
  # The interface is one package, so its test programs are what is split; the first shard also runs the library's own tests.
  if [[ "$1" == interface ]]; then
    selection=(-p ws-ui)
    if (( index == 1 )); then targets+=(--lib); fi
    while IFS= read -r name; do
      if (( position % total == index - 1 )); then targets+=(--test "$name"); fi
      position=$((position + 1))
    done < <(cargo metadata --no-deps --format-version 1 --locked |
      jq -r '.packages[] | select(.name == "ws-ui") | .targets[] | select(.kind[] == "test") | .name' | LC_ALL=C sort)
    if (( ${#targets[@]} == 0 )); then echo "Shard $shard has no tests."; exit 0; fi
  else
  # Sorted names keep the assignment stable between runs, which keeps each shard's cache useful.
  while IFS= read -r name; do
    if [[ " ${excluded[*]-} " == *" $name "* ]]; then continue; fi
    if (( position % total == index - 1 )); then selection+=(-p "$name"); fi
    position=$((position + 1))
  done < <(cargo metadata --no-deps --format-version 1 --locked | jq -r '.packages[].name' | LC_ALL=C sort)
  # A shard that received no package has nothing to run.
  if (( ${#selection[@]} == 0 )); then echo "Shard $shard has no packages."; exit 0; fi
  fi
fi

# Split CI's profile overrides into flags without evaluating them as shell code.
read -r -a flags <<<"${CI_CARGO_FLAGS:---locked}"
case "${2:-test}" in
  lint) cargo clippy "${flags[@]}" "${selection[@]}" --all-targets -- -D warnings ;;
  test) cargo test "${flags[@]}" "${selection[@]}" ${targets[@]+"${targets[@]}"} ;;
  # Only that it compiles: what the oldest supported compiler is asked.
  check) cargo check "${flags[@]}" "${selection[@]}" --all-targets ;;
  # The tests with generated input; PROPTEST_CASES says how many cases each tries.
  fuzz) cargo test "${flags[@]}" "${selection[@]}" --test '*_fuzz' ;;
  # A line coverage report of the tests, in lcov form and as a table.
  coverage)
    cargo llvm-cov "${flags[@]}" "${selection[@]}" --lcov --output-path coverage.lcov
    cargo llvm-cov report --summary-only
    ;;
  *) echo "Expected lint, test, check, fuzz or coverage." >&2; exit 2 ;;
esac
