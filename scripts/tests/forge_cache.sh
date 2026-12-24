#!/bin/bash
# The cache key changes with whatever changes the compiled output, and the release never touches a Forge store.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
printf 'lock 1\n' >"$work/Cargo.lock"
printf '[profile.release]\n' >"$work/Cargo.toml"
key() { FORGE_KEY_ROOT="$work" bash scripts/ci/forge/cache-key.sh; }

first="$(key)"
assert_eq "$first" "$(key)" "the same inputs give the same key"
assert_contains "forge-store-v" "$first" "the key names the Forge release"
[[ "$(RUSTFLAGS=-Ctarget-cpu=native key)" != "$first" ]] || { echo "FAIL: build settings are part of the key" >&2; failures=$((failures + 1)); }
[[ "$(CARGO_PROFILE_RELEASE_LTO=thin key)" != "$first" ]] || { echo "FAIL: profile overrides are part of the key" >&2; failures=$((failures + 1)); }
printf 'lock 2\n' >"$work/Cargo.lock"
[[ "$(key)" != "$first" ]] || { echo "FAIL: the lockfile is part of the key" >&2; failures=$((failures + 1)); }
printf 'lock 1\n' >"$work/Cargo.lock"
printf '[toolchain]\n' >"$work/rust-toolchain.toml"
[[ "$(key)" != "$first" ]] || { echo "FAIL: the toolchain is part of the key" >&2; failures=$((failures + 1)); }

release="$(cat .github/workflows/release.yml .github/actions/build-release/action.yml)"
if [[ "$release" == *forge-store* || "$release" == *forge-setup* ]]; then
  echo "FAIL: the release does not use Forge or its store" >&2
  failures=$((failures + 1))
fi
# Only the default branch saves a store.
save="$(grep -B 3 'actions/cache/save@' .github/workflows/forge-cache.yml)"
assert_contains "github.ref_name == github.event.repository.default_branch" "$save" "the store is saved from the default branch only"

finish
