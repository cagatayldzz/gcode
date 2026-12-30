#!/bin/bash
# Usage: scripts/build/prune-target.sh [target-dir] [keep] [max-age-days] [build-budget-kib]
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
target="${1:-$root/target}"
exec python3 "$root/scripts/build/prune-target.py" "$target" "${@:2}"
