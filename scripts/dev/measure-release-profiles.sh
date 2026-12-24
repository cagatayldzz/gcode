#!/bin/bash
# Usage: scripts/dev/measure-release-profiles.sh <output-directory>
# Builds the release executable from nothing once for every combination of link-time optimization and code generation units that
# docs/release-profile.md compares, and writes `builds.csv` (variant,wall_seconds,cpu_seconds,peak_rss_mib,executable_bytes) and
# `load.txt` (the load average around each build) into the directory. Every variant keeps its own target directory there, a few GB
# each. Run it on a machine that does nothing else, or the times mean little. Nothing is launched.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/dev/measure-release-profiles.sh <output-directory>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
mkdir -p "$1"
output="$(cd "$1" && pwd)"
export LC_ALL=C

cargo fetch --locked
: >"$output/builds.csv"
: >"$output/load.txt"
# variant, lto, codegen-units. `false` and 16 are Cargo's defaults of a release build.
for spec in "default false 16" "thin thin 16" "units-1 false 1" "thin-units-1 thin 1" "fat fat 16" "fat-units-1 fat 1"; do
  read -r variant lto units <<<"$spec"
  echo "before $variant: $(uptime)" >>"$output/load.txt"
  rm -rf "$output/target-$variant"
  CARGO_PROFILE_RELEASE_LTO="$lto" CARGO_PROFILE_RELEASE_CODEGEN_UNITS="$units" bash scripts/ci/measure-build.sh \
    "$variant" "$output/target-$variant/release/ws-desktop" \
    cargo build --locked --offline --release -p ws-desktop --target-dir "$output/target-$variant" >>"$output/builds.csv"
  echo "after $variant: $(uptime)" >>"$output/load.txt"
done
echo "Wrote $output/builds.csv"
