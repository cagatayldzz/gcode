#!/bin/bash
# Version stamping and asset verification, on a temporary copy of the real build inputs.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/apps/gcode-desktop/resources"
cp Cargo.toml Cargo.lock package.json "$work/"
cp apps/gcode-desktop/resources/Info.plist "$work/apps/gcode-desktop/resources/"
stamp_version "$work" 7.8.9 42

assert_contains 'version = "7.8.9"' "$(awk '/^\[workspace\.package\]/{f=1} f' "$work/Cargo.toml" | head -n 3)" "workspace version"
assert_contains '"version": "7.8.9"' "$(cat "$work/package.json")" "package.json version"
assert_contains '<key>CFBundleShortVersionString</key><string>7.8.9</string>' "$(cat "$work/apps/gcode-desktop/resources/Info.plist")" "plist version"
assert_contains '<key>CFBundleVersion</key><string>42</string>' "$(cat "$work/apps/gcode-desktop/resources/Info.plist")" "plist build number"
names="$(grep -c '^name = "ws-' "$work/Cargo.lock")"
stamped="$(grep -A1 '^name = "ws-' "$work/Cargo.lock" | grep -c '^version = "7.8.9"')"
assert_eq "$names" "$stamped" "every workspace package in the lockfile is restamped"
assert_eq "0" "$(diff Cargo.lock "$work/Cargo.lock" | grep '^[<>]' | grep -vc '^[<>] version = ' || true)" "only version lines changed in the lockfile"

assert_fails "rejects a bad version" stamp_version "$work" 1.0 1
assert_fails "rejects a bad build number" stamp_version "$work" 1.0.0 x

assert_eq "$product_name-desktop-v1.2.3-macos-arm64.zip
$product_name-desktop-v1.2.3-linux-x86_64.tar.gz
$product_name-desktop-v1.2.3-linux-aarch64.tar.gz
$product_name-desktop-v1.2.3-windows-x86_64.zip" "$(artifact_names desktop-v1.2.3)" "asset names"
assert_eq "$product_name-desktop-v1.2.3-linux-aarch64.tar.gz" "$(asset_name desktop-v1.2.3 linux-aarch64)" "one platform's asset name"
assert_fails "rejects an unknown platform" asset_name desktop-v1.2.3 freebsd-x86_64
assert_fails "rejects tags without the product" artifact_names v1.2.3
assert_fails "rejects the tag of another product" artifact_names chrome-v1.2.3
assert_fails "rejects an empty tag" artifact_names ""

dist="$work/dist"
mkdir "$dist"
assert_fails "missing assets" finalize_assets "$dist" desktop-v1.2.3
# An archive and the checksum its build recorded.
built() { echo payload >"$dist/$1"; sha256_of "$dist/$1" >"$dist/$1.sha256"; }
for name in $(artifact_names desktop-v1.2.3); do built "$name"; done
rm "$dist/$product_name-desktop-v1.2.3-windows-x86_64.zip"
assert_fails "a missing platform" finalize_assets "$dist" desktop-v1.2.3
built "$product_name-desktop-v1.2.3-windows-x86_64.zip"
finalize_assets "$dist" desktop-v1.2.3
assert_eq "4" "$(wc -l <"$dist/SHA256SUMS.txt" | tr -d ' ')" "one checksum per platform"
assert_contains "$(sha256_of "$dist/$product_name-desktop-v1.2.3-linux-x86_64.tar.gz")  $product_name-desktop-v1.2.3-linux-x86_64.tar.gz" "$(cat "$dist/SHA256SUMS.txt")" "checksum file"
echo tampered >"$dist/$product_name-desktop-v1.2.3-macos-arm64.zip"
assert_fails "an archive that differs from what was built" finalize_assets "$dist" desktop-v1.2.3
rm "$dist/$product_name-desktop-v1.2.3-macos-arm64.zip.sha256"
assert_fails "an archive without a build checksum" finalize_assets "$dist" desktop-v1.2.3
built "$product_name-desktop-v1.2.3-macos-arm64.zip"
echo extra >"$dist/$product_name-desktop-v1.2.3-freebsd.tar.gz"
assert_fails "unexpected assets" finalize_assets "$dist" desktop-v1.2.3
rm "$dist/$product_name-desktop-v1.2.3-freebsd.tar.gz"
: >"$dist/$product_name-desktop-v1.2.3-macos-arm64.zip"
assert_fails "empty assets" finalize_assets "$dist" desktop-v1.2.3

# The extension's version is stamped into its manifest, and nothing else in it changes.
extension="apps/$product_slug-chrome"
mkdir -p "$work/$extension"
cp "$extension/manifest.json" "$work/$extension/"
stamp_extension "$work" 7.8.9
assert_contains '"version": "7.8.9"' "$(cat "$work/$extension/manifest.json")" "extension version"
assert_eq "1" "$(diff "$extension/manifest.json" "$work/$extension/manifest.json" | grep -c '^>')" "only the version line changed"
# Chrome shows the manifest as it is, so the name is written there and has to follow product.toml.
assert_contains "\"name\": \"$product_name " "$(cat "$extension/manifest.json")" "the extension carries the product's name"

# The SBOM names the release and lists the crates the lockfile resolves, with their versions and licenses.
sbom="$work/sbom.cdx.json"
write_sbom desktop-v1.2.3 "$sbom"
assert_eq "CycloneDX" "$(jq -r .bomFormat "$sbom")" "the SBOM is a CycloneDX document"
assert_eq "1.2.3" "$(jq -r .metadata.component.version "$sbom")" "the SBOM names the release"
assert_eq "true" "$(jq 'any(.components[]; .name == "git2" and (.purl | startswith("pkg:cargo/git2@")) and (.licenses | length) > 0)' "$sbom")" "the SBOM lists a dependency with its license"
assert_eq "0" "$(jq '[.components[] | select(.name | startswith("ws-"))] | length' "$sbom")" "the project's own packages are not listed as dependencies"

finish
