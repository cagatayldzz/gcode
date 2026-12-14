#!/bin/bash
# The smoke start ends even when the app ignores the request to quit.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

began=$SECONDS
SMOKE_SECONDS=1 STOP_SECONDS=1 bash scripts/ci/smoke-launch.sh scripts/tests/fixtures/stubborn-app >/dev/null 2>&1 ||
  { echo "FAIL: an app that is still running passes the smoke start" >&2; failures=$((failures + 1)); }
((SECONDS - began < 30)) || { echo "FAIL: the smoke start forces a hung app to stop" >&2; failures=$((failures + 1)); }

finish
