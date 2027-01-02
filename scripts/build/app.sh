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
resources="$project_dir/apps/gcode-desktop/resources"
# The product's name comes from product.toml and appears nowhere else in the build.
product_name="$("$project_dir/scripts/lib/product.sh" name)"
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


# Render icon.svg at every size macOS and Windows expect and pack it into AppIcon.icns and app.ico.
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
  # The picture the welcome screens show: the same icon, with its rounded corners and shadow on a clear background.
  cp "$iconset/icon_256x256@2x.png" "$resources/icon.png"
  # Windows draws its icons edge to edge, so its copy leaves out the margin macOS keeps around the tile (100 of 1024).
  sed '1s/viewBox="0 0 1024 1024"/viewBox="100 100 824 824"/' "$resources/icon.svg" >"$work/windows.svg"
  "$chrome" --headless=new --disable-gpu --hide-scrollbars --default-background-color=00000000 \
    --window-size=1024,1024 --screenshot="$work/windows.png" "file://$work/windows.svg" >/dev/null 2>&1
  local sizes=()
  for size in 16 20 24 32 40 48 64 256; do
    sips -z "$size" "$size" "$work/windows.png" --out "$work/windows_$size.png" >/dev/null
    sizes+=("$work/windows_$size.png")
  done
  "$(dirname "${BASH_SOURCE[0]}")/ico.sh" "$resources/app.ico" "${sizes[@]}"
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
  echo "Ready: $resources/AppIcon.icns, $resources/DevIcon.icns and $resources/app.ico"
}

# Build the binary. The running development app removes the old build output, so a build does not wait for it.
compile() {
  local flags=(--locked -p ws-desktop -p ws-runtime)
  if [[ "$configuration" == release ]]; then flags+=(--release); fi
  # The session host that keeps terminals running while the app is closed travels in the bundle, so its package (ws-runtime)
  # is built along.
  (cd "$project_dir" && cargo build "${flags[@]}")
}

# Assemble the executable, metadata, and resources at the selected bundle path.
bundle() {
  rm -rf "$app_dir"
  mkdir -p "$app_dir/Contents/MacOS" "$app_dir/Contents/Resources"
  cp "$project_dir/target/$configuration/ws-desktop" "$app_dir/Contents/MacOS/$product_name"
  cp "$project_dir/target/$configuration/ws-session-host" "$app_dir/Contents/MacOS/ws-session-host"
  # TypeScript loads its standard declarations next to the executable.
  bash "$project_dir/scripts/build/typescript.sh" "$project_dir/target" "$app_dir/Contents/Resources/TypeScript"
  # The licenses of everything the bundle carries travel with it.
  bash "$project_dir/scripts/build/licenses.sh" "$app_dir/Contents/Resources/Licenses"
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
  for helper in "$app_dir/Contents/Resources/TypeScript/lib/tsc" "$app_dir/Contents/MacOS/ws-session-host"; do
    if [[ -x "$helper" ]]; then
      output="$(codesign --force --sign "$identity" "$helper" 2>&1)" || fail "$output"
    fi
  done
  output="$(codesign --force --sign "$identity" "$app_dir" 2>&1)" || fail "$output"
}

# The process of the running development app. Its relays run the same executable with arguments and have to live on, so only the
# command without any counts.
running_app() {
  ps -axo pid=,command= | awk -v app="$app_dir/Contents/MacOS/$product_name" \
    '{ pid = $1; sub(/^ *[0-9]+ +/, "") } $0 == app { print pid }'
}

# `open` only brings an already running instance forward, so quit the running development app first: politely, then by force.
stop_running_app() {
  local identifier="$product_bundle_id.dev" attempt pids
  [[ -n "$(running_app)" ]] || return 0
  # Tells the app to leave its running turns to the build that starts next; replacing the bundle removes the file.
  touch "$app_dir/Contents/MacOS/restarting"
  osascript -e "tell application id \"$identifier\" to quit" >/dev/null 2>&1 || true
  for attempt in 1 2 3 4 5 6 7 8 9 10; do
    [[ -n "$(running_app)" ]] || return 0
    sleep 0.3
  done
  pids="$(running_app)"
  [[ -z "$pids" ]] || kill $pids 2>/dev/null || true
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
