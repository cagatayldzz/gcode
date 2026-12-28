#!/bin/bash
# The update script moves every written toolchain version together, and changes nothing without a usable answer.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

# Run a copy of the script in a scratch tree, so the repository's own files stay as they are.
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/scripts/dev" "$scratch/apps/gcode-web/development"
cp scripts/dev/update-toolchain.sh "$scratch/scripts/dev/"
printf '[toolchain]\nchannel = "1.2.3"\n' >"$scratch/rust-toolchain.toml"
printf 'rust-version = "1.2"\n' >"$scratch/Cargo.toml"
printf 'Install Rust 1.2.3 and Bun.\n' >"$scratch/README.md"
printf '| Rust 1.2.3 | toolchain |\n' >"$scratch/apps/gcode-web/development/index.md"
fake_path="$PWD/scripts/tests/fixtures/toolchain:$PATH"

# An answer without a version is refused before any file changes.
assert_fails "an unreadable manifest is refused" env PATH="$fake_path" FAKE_RUST_VERSION=unknown bash "$scratch/scripts/dev/update-toolchain.sh"
assert_eq 'channel = "1.2.3"' "$(grep '^channel' "$scratch/rust-toolchain.toml")" "a refused update keeps the channel"

PATH="$fake_path" FAKE_RUST_VERSION=1.3.0 bash "$scratch/scripts/dev/update-toolchain.sh" >/dev/null
assert_eq 'channel = "1.3.0"' "$(grep '^channel' "$scratch/rust-toolchain.toml")" "the channel moves to the latest release"
assert_eq 'rust-version = "1.3"' "$(cat "$scratch/Cargo.toml")" "the minimum version follows the channel"
assert_eq 'Install Rust 1.3.0 and Bun.' "$(cat "$scratch/README.md")" "the README follows the channel"
assert_eq '| Rust 1.3.0 | toolchain |' "$(cat "$scratch/apps/gcode-web/development/index.md")" "the setup page follows the channel"

finish
