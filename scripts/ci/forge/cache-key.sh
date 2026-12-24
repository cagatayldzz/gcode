#!/bin/bash
# Usage: scripts/ci/forge/cache-key.sh
# Prints the prefix of the GitHub Actions cache key of a Forge store: the Forge release, the Rust target and one digest of
# everything else that changes what is compiled (lockfile, toolchain, manifest profiles, Cargo configuration, the Forge pin and
# the build settings in the environment). A store is restored only under exactly this prefix (docs/forge.md).
set -euo pipefail
export LC_ALL=C
here="$(cd "$(dirname "$0")" && pwd)"
# FORGE_KEY_ROOT=<directory> reads the files of another checkout (the tests do).
root="${FORGE_KEY_ROOT:-$(cd "$here/../../.." && pwd)}"
source "$here/pin.env"
source "$here/target.sh"

digest() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1
}

settings="$(
  {
    for file in Cargo.lock Cargo.toml rust-toolchain.toml .cargo/config.toml; do
      echo "== $file"
      if [[ -f "$root/$file" ]]; then cat "$root/$file"; fi
    done
    echo "== pin"
    cat "$here/pin.env"
    echo "== environment"
    env | grep -E '^(RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_PROFILE_[A-Z0-9_]+|CARGO_BUILD_[A-Z0-9_]+|FORGE_LTO[A-Z_]*|MACOSX_DEPLOYMENT_TARGET)=' | sort || true
  } | digest
)"
echo "forge-store-$FORGE_VERSION-$(host_target)-$settings-"
