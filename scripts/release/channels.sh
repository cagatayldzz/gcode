#!/bin/bash
# Usage: scripts/release/channels.sh <tag> <SHA256SUMS.txt> <output-directory>
# Writes the package manager manifests of one published release: a Homebrew cask, the winget manifests and an AUR PKGBUILD.
# The checksum list is the one of that release; verify it first (docs/distribution.md). Nothing is submitted anywhere.
set -euo pipefail
[[ $# -eq 3 ]] || { echo "Usage: scripts/release/channels.sh <tag> <SHA256SUMS.txt> <output-directory>" >&2; exit 2; }
tag="$1"
checksums="$2"
output="$3"
[[ "$tag" =~ ^desktop-v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid release tag: $tag" >&2; exit 1; }
[[ -f "$checksums" ]] || { echo "No checksum list at $checksums" >&2; exit 1; }

root="$(cd "$(dirname "$0")/../.." && pwd)"
templates="$root/scripts/release/channels"
name="$("$root/scripts/lib/product.sh" name)"
slug="$("$root/scripts/lib/product.sh" slug)"
version="${tag#desktop-v}"
# The repository and license come from the workspace manifest, which is also what the updater reads.
repository="$(sed -n 's/^repository = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)"
license="$(sed -n 's/^license = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)"
owner="$(basename "$(dirname "$repository")")"
description="Editor, terminal, Git and coding agents in one window"

# The digest of one platform's archive; a release without it gets no manifests at all.
digest() {
  local found
  found="$(awk -v file="$name-$tag-$1" '$2 == file { print $1 }' "$checksums")"
  [[ "$found" =~ ^[0-9a-f]{64}$ ]] || { echo "The checksum list has no SHA-256 of $name-$tag-$1" >&2; return 1; }
  echo "$found"
}
macos="$(digest macos-arm64.zip)"
windows="$(digest windows-x86_64.zip)"
linux_x86="$(digest linux-x86_64.tar.gz)"
linux_arm="$(digest linux-aarch64.tar.gz)"

# render <template> <file>
render() {
  mkdir -p "$(dirname "$2")"
  sed -e "s#@NAME@#$name#g" -e "s#@SLUG@#$slug#g" -e "s#@VERSION@#$version#g" -e "s#@REPOSITORY@#$repository#g" \
    -e "s#@LICENSE@#$license#g" -e "s#@OWNER@#$owner#g" -e "s#@DESCRIPTION@#$description#g" \
    -e "s#@SHA256_MACOS_ARM64@#$macos#g" -e "s#@SHA256_WINDOWS_X86_64@#$windows#g" \
    -e "s#@SHA256_LINUX_X86_64@#$linux_x86#g" -e "s#@SHA256_LINUX_AARCH64@#$linux_arm#g" "$templates/$1" >"$2"
}

render cask.rb.in "$output/homebrew/$slug.rb"
render winget.yaml.in "$output/winget/$owner.$name.yaml"
render winget.installer.yaml.in "$output/winget/$owner.$name.installer.yaml"
render winget.locale.en-US.yaml.in "$output/winget/$owner.$name.locale.en-US.yaml"
render PKGBUILD.in "$output/aur/PKGBUILD"
echo "Wrote the manifests of $tag to $output"
