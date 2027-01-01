#!/bin/bash
# Packs the captured screens of docs/screens into one self-contained file, docs/design/dist/screens.html, that can be uploaded or
# shared as it is.
#   bash docs/design/build.sh

set -euo pipefail

dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
screens="$dir/../screens"
out="$dir/dist/screens.html"
mkdir -p "$dir/dist"

# The screens' README is written from the capture, so it holds the order, the group and the title of every image.
list() {
  local group title file
  echo '<script>const SCREENS = ['
  sed -nE "s/^!\[([^:]*): (.*)\]\((images\/[^)]*)\)$/\1$(printf '\t')\2$(printf '\t')\3/p" "$screens/README.md" |
    while IFS=$'\t' read -r group title file; do
      # The image travels inside the page; base64 holds no character that would need escaping.
      printf '{"group":%s,"title":%s,"file":"data:image/webp;base64,' "$(jq -Rn --arg v "$group" '$v')" "$(jq -Rn --arg v "$title" '$v')"
      base64 < "$screens/$file" | tr -d '\n'
      printf '"},\n'
    done
  echo '];</script>'
}

# Put the list where the gallery asks for it.
while IFS= read -r line; do
  if [[ "$line" == *'src="manifest.js"'* ]]; then
    list
  else
    printf '%s\n' "$line"
  fi
done < "$dir/gallery.html" > "$out"
echo "$out"
