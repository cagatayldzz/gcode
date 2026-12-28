#!/bin/bash
# Move the pinned Rust toolchain, the promised minimum version and the documented version to the latest stable release.
set -euo pipefail
cd "$(dirname "$0")/../.."

# The official channel manifest names the current stable compiler. Read it completely before touching any file.
manifest="$(curl --proto '=https' --tlsv1.2 -fsSL --max-time 60 https://static.rust-lang.org/dist/channel-rust-stable.toml)"
latest="$(awk '/^\[/ { rust = ($0 == "[pkg.rust]") } rust && /^version = / { split($0, part, "\""); split(part[2], word, " "); print word[1] }' <<<"$manifest")"
[[ "$latest" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "error: no stable Rust version in the channel manifest" >&2; exit 1; }

current="$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' rust-toolchain.toml)"
[[ -n "$current" ]] || { echo "error: rust-toolchain.toml pins no exact version" >&2; exit 1; }
if [[ "$current" == "$latest" ]]; then
  echo "Rust $current is the latest stable release."
  exit 0
fi

# Rewrite through a temporary file, because in-place editing differs between the BSD and GNU versions of sed.
rewrite() {
  local expression="$1" file="$2" text
  text="$(sed "$expression" "$file")"
  printf '%s\n' "$text" >"$file"
}

rewrite "s/^channel = \".*\"$/channel = \"$latest\"/" rust-toolchain.toml
# The minimum version is the release line of the channel (scripts/tests/toolchain.sh requires it).
rewrite "s/^rust-version = \".*\"$/rust-version = \"${latest%.*}\"/" Cargo.toml
for document in README.md apps/gcode-web/development/index.md; do
  rewrite "s/Rust ${current//./\\.}/Rust $latest/g" "$document"
done

echo "Rust $current -> $latest. rustup installs it on the next cargo command; run the checks before committing."
