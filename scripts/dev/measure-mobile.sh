#!/bin/bash
# Measures the part of the mobile app without an interface against the load computer, on this machine over loopback
# (docs/mobile-performance.md). Takes about four minutes.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$project_dir"
scratch="$(mktemp -d /tmp/workspace-mobile.XXXXXXXX)"
server=""
trap 'stop; rm -rf -- "$scratch"' EXIT

cargo build --locked --release -q -p ws-remote --bin remote-load

# Stops the load computer started here, and only that one.
stop() {
  [[ -n "$server" ]] || return 0
  kill "$server" 2>/dev/null || true
  wait "$server" 2>/dev/null || true
  server=""
}

# Starts the load computer with the given options and runs one test of the phone's side against it.
measure() {
  local test="$1"
  shift
  rm -f "$scratch/link" "$scratch/stats"
  "${CARGO_TARGET_DIR:-target}/release/remote-load" --loopback --port 0 --stats "$scratch/stats" "$@" >"$scratch/link" &
  server=$!
  # The link is printed once the load computer listens.
  for _ in $(seq 100); do
    [[ -s "$scratch/link" && -s "$scratch/stats" ]] && break
    kill -0 "$server" 2>/dev/null || { echo "The load computer did not start." >&2; exit 1; }
    sleep 0.1
  done
  # The other tests reach into the package, which a release build allows only when asked.
  LOAD_LINK="$(head -n 1 "$scratch/link")" LOAD_STATS="$scratch/stats" \
    swift test -c release -Xswiftc -enable-testing --package-path apps/gcode-ios/Core --filter "$test"
  stop
}

echo "$(sw_vers -productName) $(sw_vers -productVersion), $(sysctl -n machdep.cpu.brand_string), loopback"
measure loadBaseline
LOAD_CUT=1 measure reconnectBaseline --cut-every 10
