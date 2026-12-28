#!/bin/bash
# Run the performance suite. Arguments go to cargo bench.
set -euo pipefail
cd "$(dirname "$0")/../.."

cargo bench --locked -p ws-ui --bench performance "$@"
