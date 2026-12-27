#!/bin/bash
# The package manager manifests carry the version and the digests of the release, and no placeholder is left.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
name="$(bash scripts/lib/product.sh name)"
slug="$(bash scripts/lib/product.sh slug)"
# Invented digests: one repeated digit per platform.
index=1
for suffix in macos-arm64.zip windows-x86_64.zip linux-x86_64.tar.gz linux-aarch64.tar.gz; do
  printf '%064d  %s\n' 0 "$name-desktop-v1.2.3-$suffix" | sed "s/^0/$index/" >>"$work/SHA256SUMS.txt"
  index=$((index + 1))
done

bash scripts/release/channels.sh desktop-v1.2.3 "$work/SHA256SUMS.txt" "$work/out" >/dev/null
cask="$(cat "$work/out/homebrew/$slug.rb")"
assert_contains 'version "1.2.3"' "$cask" "the cask names the version"
assert_contains "sha256 \"1$(printf '%063d' 0)\"" "$cask" "the cask pins the macOS archive"
assert_contains "3$(printf '%063d' 0)" "$(cat "$work/out/aur/PKGBUILD")" "the PKGBUILD pins the Linux archive"
assert_contains "2$(printf '%063d' 0)" "$(cat "$work/out/winget/"*installer.yaml)" "winget pins the Windows archive"
if grep -rq '@[A-Z0-9_]*@' "$work/out"; then
  echo "FAIL: a placeholder is left in a manifest" >&2
  failures=$((failures + 1))
fi

sed -i.bak '/windows/d' "$work/SHA256SUMS.txt"
assert_fails "a missing digest writes nothing" bash scripts/release/channels.sh desktop-v1.2.3 "$work/SHA256SUMS.txt" "$work/incomplete"
[[ ! -e "$work/incomplete" ]] || { echo "FAIL: no manifest is written without every digest" >&2; failures=$((failures + 1)); }
assert_fails "a bad tag is refused" bash scripts/release/channels.sh 1.2.3 "$work/SHA256SUMS.txt" "$work/other"

finish
