#!/bin/bash
# Install the pinned native TypeScript language server into the app's resources.

set -euo pipefail

cache_dir="$1"
destination="$2"
version=7.0.2

# Pin each published archive to the registry's SHA-512 integrity value.
case "$(uname -m)" in
  arm64)
    arch=arm64
    checksum=828c336abf4cc12fda456a7a7f76b8294ab34630198ceb2618d08ce8b713817ba6f9d05f82c05530df8082f38209b82e5f289c93a2c986906ccf131e6c9f2cc8
    ;;
  x86_64)
    arch=x64
    checksum=499f716489ea02936534673db345b5552b24b5848e7bd705a8d388aa63751acf129a48ca65816dd35ec6e15c0fc404889ce0ee01d6d35bbb1788551ff3ddd180
    ;;
  *)
    echo "No bundled TypeScript language server is available for this architecture." >&2
    exit 1
    ;;
esac

package="typescript-darwin-$arch"
filename="$package-$version.tgz"
mkdir -p "$cache_dir"

# Check cached downloads as well as new ones before using any archive contents.
verified() {
  [[ -f "$1" ]] && printf '%s  %s\n' "$checksum" "$1" | shasum -a 512 -c --status
}

archive="$cache_dir/$filename"
if ! verified "$archive"; then
  temporary="$(mktemp "$cache_dir/.typescript.XXXXXXXX")"
  trap 'rm -f "$temporary"' EXIT
  curl --proto '=https' --fail --silent --show-error --retry 2 --connect-timeout 15 --max-time 120 \
    "https://registry.npmjs.org/@typescript/$package/-/$filename" -o "$temporary"
  if ! verified "$temporary"; then
    echo "The TypeScript archive did not match its pinned checksum." >&2
    exit 1
  fi
  mv -f "$temporary" "$archive"
fi

# Preserve the standard library next to the executable and include the original license notices.
mkdir -p "$destination"
tar -xzf "$archive" -C "$destination" --strip-components 1 package/lib package/LICENSE package/NOTICE.txt
[[ -x "$destination/lib/tsc" ]]
