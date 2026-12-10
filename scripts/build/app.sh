#!/bin/bash
# Usage:
#   scripts/build/app.sh --dev                     debug build, then launch dist/<name>.app
#   scripts/build/app.sh [debug|release] --build   build dist/<name>.app (default: debug)
#   scripts/build/app.sh --check                   scripts and their tests, formatting, clippy and tests

set -euo pipefail

# Project paths and helpers.
project_dir="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$project_dir"

usage="Usage: scripts/build/app.sh --dev | [debug|release] --build | --check | --icon"
resources="$project_dir/apps/gcode-mac/resources"
# The product's name comes from product.toml and appears nowhere else in the build.
product_name="$("$project_dir/scripts/lib/product.sh" name)"
product_slug="$("$project_dir/scripts/lib/product.sh" slug)"
product_bundle_id="$("$project_dir/scripts/lib/product.sh" bundle_id)"
app_dir="$project_dir/dist/$product_name.app"

# Print an actionable build diagnostic and stop the selected operation.
fail() {
  echo "$1" >&2
  exit 1
}

# Parse arguments and verify the toolchain.
configuration="debug"
action=""

for argument in "$@"; do
  case "$argument" in
    debug | release) configuration="$argument" ;;
    --dev) action="dev"; configuration="debug" ;;
    --build) action="build" ;;
    --check) action="check" ;;
    --icon) action="icon" ;;
    *) fail "$usage" ;;
  esac
done

[[ -n "$action" ]] || fail "$usage"
command -v cargo >/dev/null 2>&1 || fail "Rust was not found. Install the Rust toolchain and try again."

# Formatting, clippy and tests.
run_check() {
  local script
  # Check every shell script, including files inside category directories and the ones that crates build in.
  while IFS= read -r -d '' script; do
    bash -n "$script"
  done < <(find scripts crates -type f -name '*.sh' -print0)
  bash scripts/tests/run.sh
  cargo fmt --all -- --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked --workspace
}


# Render icon.svg at every size macOS expects and pack it into AppIcon.icns.
make_icon() {
  local work iconset
  work="$(mktemp -d)"
  iconset="$work/AppIcon.iconset"
  mkdir "$iconset"
  # Headless Chrome keeps the transparent corners (Quick Look flattens them to white).
  local chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
  [[ -x "$chrome" ]] || fail "Google Chrome is required to render icon.svg."
  "$chrome" --headless=new --disable-gpu --hide-scrollbars --default-background-color=00000000 \
    --window-size=1024,1024 --screenshot="$work/icon.svg.png" "file://$resources/icon.svg" >/dev/null 2>&1
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$work/icon.svg.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$work/icon.svg.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$resources/AppIcon.icns"
  # Draw the development ribbon over the same rendered icon without a Swift toolchain.
  {
    printf '%s' '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><image width="1024" height="1024" href="data:image/png;base64,'
    base64 < "$work/icon.svg.png" | tr -d '\n'
    cat <<'SVG'
"/><defs><clipPath id="icon"><rect x="100" y="100" width="824" height="824" rx="185"/></clipPath></defs>
<g clip-path="url(#icon)"><path d="M100 500V100H500Z" fill="#f26133"/>
<text x="238" y="317" transform="rotate(-45 238 317)" fill="white" font-family="-apple-system, sans-serif" font-size="90" font-weight="bold">DEV</text></g></svg>
SVG
  } > "$work/dev.svg"
  "$chrome" --headless=new --disable-gpu --hide-scrollbars --default-background-color=00000000 \
    --window-size=1024,1024 --screenshot="$work/dev.png" "file://$work/dev.svg" >/dev/null 2>&1
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$work/dev.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$work/dev.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$resources/DevIcon.icns"
  rm -rf "$work"
  echo "Ready: $resources/AppIcon.icns and $resources/DevIcon.icns"
}

# Build the binary and prune the old build output.
compile() {
  local profile_flags=()
  [[ "$configuration" == release ]] && profile_flags=(--release)

  cargo build --locked ${profile_flags[@]+"${profile_flags[@]}"} -p ws-desktop
  # Keep only the newest two builds of each crate in target; the rest is never used again and fills the disk.
  bash "$project_dir/scripts/build/prune-target.sh" || true
}

# Assemble the executable, metadata, and resources at the selected bundle path.
bundle() {
  rm -rf "$app_dir"
  mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
  cp "$project_dir/target/$configuration/ws-desktop" "$app_dir/Contents/MacOS/$product_name"
  # TypeScript loads its standard declarations next to the executable.
  bash "$project_dir/scripts/build/typescript.sh" "$project_dir/target" "$app_dir/Contents/Resources/TypeScript"
  if [[ "$(uname -m)" == arm64 ]]; then
    # Apple Intelligence needs the macOS 26 SDK; a release without it would lose the feature, so it is refused.
    if [[ "$configuration" == release && "$(xcrun --sdk macosx --show-sdk-version | cut -d. -f1)" -lt 26 ]]; then
      echo "A release needs the macOS 26 SDK (Xcode 26) for Apple Intelligence." >&2
      exit 1
    fi
    xcrun --sdk macosx swiftc -parse-as-library -O -target arm64-apple-macosx15.0 \
      "$project_dir/extensions/ai-agent/commitgen/AppleIntelligence.swift" -o "$app_dir/Contents/MacOS/$product_slug-apple-intelligence"
  fi
  sed -e "s#@NAME@#$product_name#g" -e "s#@BUNDLE_ID@#$product_bundle_id#g" "$resources/Info.plist" >"$app_dir/Contents/Info.plist"
  if [[ "$configuration" == debug ]]; then
    cp "$resources/DevIcon.icns" "$app_dir/Contents/Resources/DevIcon.icns"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIconFile DevIcon' "$app_dir/Contents/Info.plist"
    /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $product_bundle_id.dev" "$app_dir/Contents/Info.plist"
  else
    cp "$resources/AppIcon.icns" "$app_dir/Contents/Resources/AppIcon.icns"
  fi
}

# The identity that signs local builds. macOS remembers a folder permission (Desktop, Documents) per code signature, and an ad-hoc
# signature is different on every build, so the prompt would come back each time. An Apple Development certificate keeps the
# signature's identity stable. `SIGN_IDENTITY` overrides it; with no certificate the build falls back to ad-hoc.
signing_identity() {
  [[ -n "${SIGN_IDENTITY:-}" ]] && { echo "$SIGN_IDENTITY"; return; }
  security find-identity -v -p codesigning 2>/dev/null | awk '/"Apple Development:/ { print $2; exit }' || true
}

# Local development signature. Distribution requires Developer ID + notarization.
sign() {
  local output identity helper
  identity="$(signing_identity)"
  identity="${identity:--}"
  # Seal nested executables before sealing the containing application.
  for helper in "$app_dir/Contents/MacOS/$product_slug-apple-intelligence" "$app_dir/Contents/Resources/TypeScript/lib/tsc"; do
    if [[ -x "$helper" ]]; then
      output="$(codesign --force --sign "$identity" "$helper" 2>&1)" || fail "$output"
    fi
  done
  output="$(codesign --force --sign "$identity" "$app_dir" 2>&1)" || fail "$output"
}

# `open` only brings an already running instance forward, so quit the running development app first: politely, then by force.
stop_running_app() {
  local identifier="$product_bundle_id.dev" attempt
  pgrep -f "$app_dir/Contents/MacOS/$product_name" >/dev/null 2>&1 || return 0
  osascript -e "tell application id \"$identifier\" to quit" >/dev/null 2>&1 || true
  for attempt in 1 2 3 4 5 6 7 8 9 10; do
    pgrep -f "$app_dir/Contents/MacOS/$product_name" >/dev/null 2>&1 || return 0
    sleep 0.3
  done
  pkill -f "$app_dir/Contents/MacOS/$product_name" >/dev/null 2>&1 || true
  sleep 0.5
}

# Build and sign the bundle without starting the desktop application.
build_app() {
  compile
  bundle
  sign
  echo "Ready: $app_dir"
}

# Run the requested action.
case "$action" in
  check) run_check ;;
  icon) make_icon ;;
  build) build_app ;;
  dev)
    compile
    stop_running_app
    bundle
    sign
    echo "Ready: $app_dir"
    open "$app_dir"
    ;;
esac
