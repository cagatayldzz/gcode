#!/bin/bash
# Run the same Rust coverage in CI and release. New workspace members are included by default.
set -euo pipefail

# The Linux core runner lacks the native GUI dependencies. The macOS workspace job covers these packages.
selection=(--workspace)
case "$1" in
  core) selection+=(--exclude ws-app --exclude ws-desktop --exclude ws-simulations --exclude ws-ui) ;;
  full) ;;
  *) echo "Expected core or full workspace coverage." >&2; exit 2 ;;
esac

# Split CI's profile overrides into flags without evaluating them as shell code.
read -r -a flags <<<"${CI_CARGO_FLAGS:---locked}"
case "${2:-test}" in
  lint) cargo clippy "${flags[@]}" "${selection[@]}" --all-targets -- -D warnings ;;
  test) cargo test "${flags[@]}" "${selection[@]}" ;;
  *) echo "Expected lint or test." >&2; exit 2 ;;
esac
