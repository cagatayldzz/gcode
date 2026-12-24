#!/bin/bash
# Install the pinned native TypeScript language server into the app's resources.

set -euo pipefail

cache_dir="$1"
destination="$2"
version=7.1.2

# Pin each published archive to the registry's SHA-512 integrity value.
case "$(uname -m)" in
  arm64)
    arch=arm64
    checksum=44e56087c76d8a9a1910f17ff624f42978e649862a12f264134959d38842397b8933b69a664fdcaa8ae48d34f14e0e5f94d3668139229c830a2eca3bc6ca9000
    ;;
  x86_64)
    arch=x64
    checksum=33a958a8ffd1464fd1eea842d7fd70e76f536bd8fec4f98f0b4ed556a25f7cf443712795ea06a916edf3ea4a63bfca6de43dee9238e89c6ece67eea569ae00f5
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
