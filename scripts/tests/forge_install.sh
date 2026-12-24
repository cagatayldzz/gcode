#!/bin/bash
# The Forge installer refuses what is not the pinned release, without running any of it. No network and no Forge.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/ci/forge/pin.env
source scripts/ci/forge/target.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Every target that the installer knows has a pinned digest of the right shape.
for target in aarch64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  name="FORGE_SHA256_${target//-/_}"
  [[ "${!name:-}" =~ ^[0-9a-f]{64}$ ]] || { echo "FAIL: pin.env has a SHA-256 for $target" >&2; failures=$((failures + 1)); }
done

# The repository's toolchain has a prebuilt backend; otherwise every Forge build would silently be LLVM's.
channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)"
assert_contains " $channel " " $FORGE_TOOLCHAINS " "the pinned Forge release has a backend for the repository's toolchain"

# A file that is not the pinned archive is rejected before anything is unpacked or run.
target="$(host_target)"
if [[ "$target" == *-apple-darwin || "$target" == *-linux-gnu ]]; then
  printf 'not the release' >"$work/forge-$FORGE_VERSION-$target.tar.gz"
  printf 'no signature' >"$work/forge-$FORGE_VERSION-$target.tar.gz.sig"
  status=0
  output="$(FORGE_ARCHIVE_DIR="$work" bash scripts/ci/forge/install.sh "$work/home" 2>&1)" || status=$?
  assert_eq 1 "$status" "another file than the pinned archive is refused"
  assert_contains "SHA-256 mismatch" "$output" "the refusal says why"
  [[ ! -e "$work/home" ]] || { echo "FAIL: nothing is installed after a refusal" >&2; failures=$((failures + 1)); }
fi

finish
