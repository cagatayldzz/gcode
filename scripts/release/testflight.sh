#!/bin/bash
# Archive the iOS app and upload it to TestFlight, with its own version.
#   APPLE_TEAM_ID   the signing team (required)
#   RELEASE_TAG     the iOS release whose version the app carries; the latest `ios-v*` tag when not set
#   APP_BUILD       the build number, unique within a version; 1 when not set
#   APP_STORE_CONNECT_KEY_BASE64, APP_STORE_CONNECT_KEY_ID, APP_STORE_CONNECT_ISSUER_ID
#                   an App Store Connect API key; without it the account signed in to Xcode is used (required in CI)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

team="${APPLE_TEAM_ID:?APPLE_TEAM_ID is required}"
tag="${RELEASE_TAG:-$(git tag --list 'ios-v*' --sort=-version:refname | head -n 1)}"
[[ "$tag" =~ ^ios-v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid release tag: $tag" >&2; exit 1; }

work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/testflight.XXXXXX")"
# The key is on disk only while the script runs.
trap 'rm -rf "$work"' EXIT

authentication=()
if [[ -n "${APP_STORE_CONNECT_KEY_BASE64:-}" ]]; then
  : "${APP_STORE_CONNECT_KEY_ID:?APP_STORE_CONNECT_KEY_ID is required}"
  : "${APP_STORE_CONNECT_ISSUER_ID:?APP_STORE_CONNECT_ISSUER_ID is required}"
  (umask 077 && printf '%s' "$APP_STORE_CONNECT_KEY_BASE64" | base64 --decode >"$work/key.p8")
  authentication=(-authenticationKeyPath "$work/key.p8"
    -authenticationKeyID "$APP_STORE_CONNECT_KEY_ID"
    -authenticationKeyIssuerID "$APP_STORE_CONNECT_ISSUER_ID")
elif [[ "${GITHUB_ACTIONS:-}" == true ]]; then
  echo "Add APP_STORE_CONNECT_KEY_BASE64, APP_STORE_CONNECT_KEY_ID and APP_STORE_CONNECT_ISSUER_ID to the Actions secrets." >&2
  exit 1
fi

APP_VERSION="${tag#ios-v}" APP_BUILD="${APP_BUILD:-1}" apps/gcode-ios/generate.sh

# The archive is not signed: signing it would make a new development certificate on every clean runner, until the account's limit.
xcodebuild archive \
  -project apps/gcode-ios/Mobile.xcodeproj -scheme Mobile -destination 'generic/platform=iOS' \
  -archivePath "$work/Mobile.xcarchive" -derivedDataPath "$work/derived" \
  CODE_SIGNING_ALLOWED=NO

# The export signs with the distribution certificate that Apple keeps, creates the profile it needs, and uploads.
cp scripts/release/testflight-export.plist "$work/export.plist"
plutil -insert teamID -string "$team" "$work/export.plist"
xcodebuild -exportArchive \
  -archivePath "$work/Mobile.xcarchive" -exportOptionsPlist "$work/export.plist" -exportPath "$work/export" \
  -allowProvisioningUpdates ${authentication[@]+"${authentication[@]}"}
echo "Uploaded $tag to TestFlight."
