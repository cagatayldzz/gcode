#!/bin/bash
# Usage: scripts/ci/forge/benchmark.sh <repeats> <results-directory>
# Builds the release executable of the checked-out commit with `cargo` and with `forge`, each with a cold and a warm cache, and
# writes `builds.csv` (tool,cache,run,wall_seconds,cpu_seconds,peak_rss_mib,binary_bytes) and `fallbacks.log` into the directory.
#   cold: an empty target directory, and for Forge an empty store.
#   warm: what each tool's CI cache holds after that build (cargo: the target directory; Forge: the store, with a new target
#         directory), after a comment was added to every workspace library, so that both compile the workspace again.
# It edits the library roots and restores them; run it on a throwaway checkout. FORGE_OFFLINE keeps Forge off the network.
set -euo pipefail
[[ $# -eq 2 && "$1" =~ ^[1-9][0-9]*$ ]] || { echo "Usage: scripts/ci/forge/benchmark.sh <repeats> <results-directory>" >&2; exit 2; }
repeats="$1"
root="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$root"
mkdir -p "$2"
results="$(cd "$2" && pwd)"
work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/forge-benchmark.XXXXXX")"
export FORGE_OFFLINE=1 FORGE_NATIVE_CACHE=0

roots=()
while IFS= read -r file; do roots+=("$file"); done < <(find crates extensions -path '*/src/lib.rs' -type f | LC_ALL=C sort)
for index in "${!roots[@]}"; do cp "${roots[$index]}" "$work/root-$index"; done
restore_roots() {
  for index in "${!roots[@]}"; do cp "$work/root-$index" "${roots[$index]}"; done
}
trap 'restore_roots; rm -rf "$work"' EXIT

cargo fetch --locked >&2

# build <tool> <cache> <run> <target-directory>: one measured release build.
build() {
  local log="$work/$1-$2-$3.log"
  FORGE_STORE="$work/store-$3" bash scripts/ci/measure-build.sh "$1,$2,$3" "$4/release/ws-desktop" \
    "$1" build --locked --release -p ws-desktop --target-dir "$4" 2>"$log" >>"$results/builds.csv" || { cat "$log" >&2; return 1; }
  if [[ "$1" == forge ]]; then
    grep -E '^forge: (warning|error):' "$log" >>"$results/fallbacks.log" || true
  fi
}

echo "tool,cache,run,wall_seconds,cpu_seconds,peak_rss_mib,binary_bytes" >"$results/builds.csv"
: >"$results/fallbacks.log"
for ((run = 1; run <= repeats; run++)); do
  # The order alternates, so that a runner that gets slower or faster does not favor one tool.
  if ((run % 2)); then tools=(cargo forge); else tools=(forge cargo); fi
  for tool in "${tools[@]}"; do
    restore_roots
    build "$tool" cold "$run" "$work/target-$tool"
    for file in "${roots[@]}"; do printf '\n// Warm cache measurement.\n' >>"$file"; done
    # Forge's CI cache is the store alone.
    if [[ "$tool" == forge ]]; then rm -rf "$work/target-forge"; fi
    build "$tool" warm "$run" "$work/target-$tool"
    rm -rf "$work/target-$tool"
  done
  rm -rf "$work/store-$run"
done
