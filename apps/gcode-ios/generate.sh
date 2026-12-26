#!/bin/bash
# Makes the Xcode project of the mobile app: the product's name, bundle identifier and URL scheme come from product.toml, and the
# icon from the desktop app, so that neither is written or kept twice.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
product="$root/scripts/lib/product.sh"

command -v xcodegen >/dev/null || { echo "XcodeGen is missing: brew install xcodegen" >&2; exit 1; }

PRODUCT_DISPLAY_NAME="$("$product" name)"
MOBILE_BUNDLE_ID="$("$product" bundle_id).ios"
# The scheme of the pairing link the desktop app writes.
URL_SCHEME="$("$product" slug)"
export PRODUCT_DISPLAY_NAME MOBILE_BUNDLE_ID URL_SCHEME

icons="$here/Generated/Assets.xcassets/AppIcon.appiconset"
mkdir -p "$icons"
# iOS wants an opaque 1024 pixel square: going through JPEG drops the transparency.
flat="$(mktemp -t icon).jpg"
trap 'rm -f "$flat"' EXIT
sips -s format jpeg "$root/apps/gcode-desktop/resources/icon.png" --out "$flat" >/dev/null
sips -s format png -z 1024 1024 "$flat" --out "$icons/icon.png" >/dev/null
cp "$here/icon-contents.json" "$icons/Contents.json"

cd "$here"
xcodegen generate --spec project.yml
