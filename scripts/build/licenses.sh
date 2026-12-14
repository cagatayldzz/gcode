#!/bin/bash
# Usage: scripts/build/licenses.sh <destination>
# Collects what a distributed build has to carry: the project's license and notices, the licenses of the built-in assets, and one
# file with every Rust dependency and the license files its authors ship, including those of the C libraries they build in.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/build/licenses.sh <destination>" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$1"
destination="$(cd "$1" && pwd)"
command -v jq >/dev/null 2>&1 || { echo "jq is required to collect the dependency licenses." >&2; exit 1; }

cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$destination/"
cp "$root/crates/ui/assets/fonts/GEIST-OFL.txt" "$root/crates/ui/assets/fonts/INTER-OFL.txt" "$destination/"
cp "$root/crates/ui/assets/seti/LICENSE.txt" "$destination/SETI-LICENSE.txt"

# Packages with a source come from the registry; the ones without are the project's own.
(cd "$root" && cargo metadata --locked --format-version 1) |
  jq -r '.packages[] | select(.source != null) | [.name, .version, (.license // "see the files below"), .manifest_path] | @tsv' |
  tr -d '\r' | sort |
  while IFS=$'\t' read -r name version license manifest; do
    printf '\n=== %s %s (%s) ===\n' "$name" "$version" "$license"
    directory="$(dirname "${manifest//\\//}")"
    # A `-sys` crate and `ring` compile C sources whose own license sits further down, such as libgit2's COPYING.
    nested=()
    if [[ "$name" == *-sys || "$name" == ring ]]; then
      while IFS= read -r file; do nested+=("$file"); done < <(find "$directory" -mindepth 2 -maxdepth 3 -type f \( -iname 'LICENSE*' -o -iname 'COPYING*' \) | sort)
    fi
    for file in "$directory"/LICENSE* "$directory"/LICENCE* "$directory"/COPYING* "$directory"/NOTICE* ${nested[@]+"${nested[@]}"}; do
      [[ -f "$file" ]] || continue
      printf -- '--- %s ---\n' "${file#"$directory"/}"
      cat "$file"
    done
  done >"$destination/DEPENDENCIES.txt"
