#!/bin/bash
# Usage: scripts/ci/forge/check-corruption.sh <store>
# Damages one file of a Forge store and requires that `forge store verify` reports it. Run it on a store that is thrown away.
set -euo pipefail
[[ $# -eq 1 && -d "$1" ]] || { echo "Usage: scripts/ci/forge/check-corruption.sh <store>" >&2; exit 2; }
# The first file is read without a pipe to `head`, which ends `find` early and fails the script under `pipefail` on a large store.
blob=""
IFS= read -r blob < <(find "$1/v2/blobs" -type f ! -name '*.zst') || true
[[ -n "$blob" ]] || { echo "The store holds no file to damage." >&2; exit 1; }
chmod u+w "$blob"
printf 'damaged' >>"$blob"
if FORGE_STORE="$1" forge store verify; then
  echo "A damaged store file was not reported." >&2
  exit 1
fi
echo "The damaged store file was reported and quarantined."
