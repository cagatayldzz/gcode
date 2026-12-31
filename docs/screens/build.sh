#!/bin/bash
# Turns the pictures of the screen capture into the gallery of this folder: one WebP image per screen and `README.md`, which shows
# them by group. WebP keeps the few hundred pictures small enough to live in the repository.
#   SCREENS_OUT=<folder> cargo test -p ws-app --test screen_capture -- --ignored
#   bash docs/screens/build.sh <folder>

set -euo pipefail

source_dir="${1:?usage: build.sh <folder the capture wrote>}"
dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# The capture writes the list as a script; only the JSON array in it is read here.
list="$(sed -e 's/^window\.SCREENS = //' -e 's/;$//' "$source_dir/manifest.js")"
count="$(jq 'length' <<<"$list")"

rm -rf "$dir/images"
mkdir -p "$dir/images"
while IFS= read -r file; do
  cwebp -quiet -q 85 -resize 1600 0 "$source_dir/$file" -o "$dir/images/${file%.png}.webp"
done < <(jq -r '.[].file' <<<"$list")

{
  echo '# Screens'
  echo
  echo "$count screens, windows, dialogs and menus, drawn headlessly by the application itself on invented sample data."
  echo 'This page is written by `build.sh`; change the screens in `crates/app/tests/scenarios/mod.rs` and capture again.'
  echo
  echo '## Groups'
  echo
  # Groups stand in the order in which the capture first meets them.
  jq -r 'reduce .[] as $s ([]; if index($s.group) then . else . + [$s.group] end) | .[]' <<<"$list" |
    while IFS= read -r group; do
      anchor="$(tr '[:upper:] ' '[:lower:]-' <<<"$group")"
      echo "- [$group](#$anchor) ($(jq --arg g "$group" '[.[] | select(.group == $g)] | length' <<<"$list"))"
    done
  jq -r '
    (reduce .[] as $s ([]; if index($s.group) then . else . + [$s.group] end)) as $groups
    | . as $all
    | $groups[] as $group
    | "\n## \($group)",
      ($all[] | select(.group == $group) | "\n### \(.title)\n\n![\($group): \(.title)](images/\(.file | sub("\\.png$"; ".webp")))")
  ' <<<"$list"
} >"$dir/README.md"

echo "$dir/README.md: $count screens"
