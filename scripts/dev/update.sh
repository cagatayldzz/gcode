#!/bin/bash
# Update the Rust toolchain first, so dependency requirements are resolved for the new compiler, then the Cargo dependencies.
set -euo pipefail
cd "$(dirname "$0")/../.."

bash scripts/dev/update-toolchain.sh
cargo upgrade --incompatible
cargo update
