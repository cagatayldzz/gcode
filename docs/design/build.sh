#!/bin/bash
# Packs the catalog into one self-contained file, docs/design/dist/screens.html, that can be uploaded or shared as it is.
#   bash docs/design/build.sh

set -euo pipefail

dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
name="$("$dir/../../scripts/lib/product.sh" name)"
out="$dir/dist/screens.html"
mkdir -p "$dir/dist"

# Replace every stylesheet and script reference of the index with the file's content, and give the screens the product's name.
while IFS= read -r line; do
  if [[ "$line" =~ href=\"([^\"]+\.css)\" ]]; then
    echo '<style>'; cat "$dir/${BASH_REMATCH[1]}"; echo '</style>'
  elif [[ "$line" =~ src=\"([^\"]+\.js)\" ]]; then
    [[ "${BASH_REMATCH[1]}" != ui.js ]] || printf '<script>window.PRODUCT_NAME = "%s";</script>\n' "$name"
    echo '<script>'; cat "$dir/${BASH_REMATCH[1]}"; echo '</script>'
  else
    printf '%s\n' "$line"
  fi
done < "$dir/index.html" > "$out"
echo "$out"
