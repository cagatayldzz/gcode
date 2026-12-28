#!/bin/bash
# Run the shell tests, then the Cargo tests of the workspace. Arguments go to cargo test.
set -euo pipefail
cd "$(dirname "$0")/../.."

bash scripts/tests/run.sh
cargo test --locked --workspace "$@"
