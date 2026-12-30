#!/bin/bash
# Registers (or with --remove unregisters) the app's executable as the native messaging host of the Chrome extension.
#   scripts/dev/chrome-host.sh [path to the executable]
#   scripts/dev/chrome-host.sh --remove

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
name="$(bash "$root/scripts/lib/product.sh" name)"
# Both must match the extension: the host name in background.js and the id its manifest key gives.
host="dev.browser_bridge"
extension="pikinenefgjflblbcomdkhlekknjaaoc"
folder="$HOME/Library/Application Support/Google/Chrome/NativeMessagingHosts"
sockets="$HOME/Library/Application Support/$name/chrome"

if [[ "${1:-}" == --remove ]]; then
  rm -f "$folder/$host.json"
  rm -rf "$sockets"
  echo "Removed the Chrome host."
  exit 0
fi

executable="${1:-/Applications/$name.app/Contents/MacOS/$name}"
[[ -x "$executable" ]] || { echo "No executable at $executable" >&2; exit 1; }
executable="$(cd "$(dirname "$executable")" && pwd)/$(basename "$executable")"
# A build without the host ignores the extension's argument and opens a whole second app every time Chrome starts it. A build
# with the host carries the extension's id, so its absence means the build is too old.
LC_ALL=C grep -a -q -e "$extension" "$executable" || {
  echo "$executable has no Chrome host; update or rebuild the app first." >&2
  exit 1
}

mkdir -p "$folder" "$sockets"
# Only this user may reach the sockets; the folder's presence is also what makes the app offer the tools.
chmod 700 "$sockets"
cat > "$folder/$host.json" <<JSON
{
  "name": "$host",
  "description": "$name assistant browser control",
  "path": "$executable",
  "type": "stdio",
  "allowed_origins": ["chrome-extension://$extension/"]
}
JSON
echo "Registered $executable"
echo "Load apps/$(bash "$root/scripts/lib/product.sh" slug)-chrome as an unpacked extension in each Chrome profile."
