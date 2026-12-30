#!/bin/bash
# Makes the Xcode project of the mobile app: the product's name, bundle identifier and URL scheme come from product.toml, so that
# they are not written twice. The icon is icon.png, rendered from icon.svg.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
product="$root/scripts/lib/product.sh"

command -v xcodegen >/dev/null || { echo "XcodeGen is missing: brew install xcodegen" >&2; exit 1; }

PRODUCT_DISPLAY_NAME="$("$product" name)"
MOBILE_BUNDLE_ID="$("$product" bundle_id).ios"
# The scheme of the pairing link the desktop app writes.
URL_SCHEME="$("$product" slug)"
# A release passes the version of the iOS app; a build by hand takes what Cargo.toml says.
APP_VERSION="${APP_VERSION:-$(sed -n '/^\[workspace\.package\]/,/^version = /s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")}"
APP_BUILD="${APP_BUILD:-1}"
# Push needs the capability in the signing team, so it is only asked for on request: PUSH=1 ./generate.sh
PUSH_ENTITLEMENTS=""
if [[ "${PUSH:-}" == 1 ]]; then
  PUSH_ENTITLEMENTS="App/Push.entitlements"
fi
export PRODUCT_DISPLAY_NAME MOBILE_BUNDLE_ID URL_SCHEME APP_VERSION APP_BUILD PUSH_ENTITLEMENTS

icons="$here/Generated/Assets.xcassets/AppIcon.appiconset"
mkdir -p "$icons"
# The phone has an icon of its own: full bleed and opaque, unlike the desktop one with its margin, corners and shadow.
cp "$here/icon.png" "$icons/icon.png"
cp "$here/icon-contents.json" "$icons/Contents.json"

cd "$here"
xcodegen generate --spec project.yml
