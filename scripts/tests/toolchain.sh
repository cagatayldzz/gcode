#!/bin/bash
# The toolchain is chosen in one file, and nothing else repeats it.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

assert_not_contains() { if [[ "$2" == *"$1"* ]]; then echo "FAIL: $3" >&2; failures=$((failures + 1)); fi; }

toolchain="$(cat rust-toolchain.toml)"
channel="$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' rust-toolchain.toml)"
[[ "$channel" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FAIL: rust-toolchain.toml pins an exact version" >&2; failures=$((failures + 1)); }
assert_contains 'components = ["clippy", "rustfmt"]' "$toolchain" "the pinned toolchain carries the components CI needs"

# Workflows and actions ask rustup for the pinned toolchain; none of them names a version.
for file in .github/workflows/*.yml .github/actions/*/action.yml; do
  text="$(cat "$file")"
  assert_not_contains "$channel" "$text" "$file does not repeat the toolchain version"
  assert_not_contains "rustup default" "$text" "$file does not choose another toolchain than rust-toolchain.toml"
  assert_not_contains "cargo +" "$text" "$file does not override the pinned toolchain"
done

# The promised minimum version cannot be newer than the toolchain that builds the code.
minimum="$(sed -n 's/^rust-version = "\([0-9.]*\)"$/\1/p' Cargo.toml)"
newest="$(printf '%s\n%s\n' "$minimum" "$channel" | sort -V | tail -n 1)"
[[ "$newest" == "$channel" ]] || { echo "FAIL: rust-version $minimum is newer than the pinned toolchain $channel" >&2; failures=$((failures + 1)); }

assert_contains "full check" "$(cat .github/workflows/ci.yml)" "CI builds with the declared minimum version, so update pull requests are tried against it"

# Dependency updates are configured for every place that holds dependencies, grouped.
dependabot="$(cat .github/dependabot.yml)"
for ecosystem in cargo github-actions; do
  assert_contains "package-ecosystem: $ecosystem" "$dependabot" "Dependabot updates $ecosystem"
done
assert_contains "groups:" "$dependabot" "Dependabot groups its updates"
assert_contains "/.github/actions/build-release" "$dependabot" "Dependabot also updates the actions used by the composite action"

finish
