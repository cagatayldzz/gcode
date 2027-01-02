#!/bin/bash
# Fails when a text of the mobile app has no Turkish translation. Reads what the compiler found in a build made with
# SWIFT_EMIT_LOC_STRINGS=YES, whose derived data folder is the argument.
set -euo pipefail

project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
catalog="$project_dir/apps/gcode-ios/App/Resources/Localizable.xcstrings"
derived="$1"

missing="$(find "$derived" -name '*.stringsdata' -exec cat {} + |
  jq -n --slurpfile catalog "$catalog" \
    '[inputs | .tables[]?[]?.key | select(. != "")] | unique | map(select($catalog[0].strings[.] == null))')"

# A build without the compiler's lists would pass by finding nothing.
if [[ -z "$(find "$derived" -name '*View*.stringsdata' -print -quit)" ]]; then
  echo "No compiler string lists under $derived." >&2
  exit 1
fi

if [[ "$missing" != "[]" ]]; then
  echo "Texts without a translation in $catalog:" >&2
  echo "$missing" >&2
  exit 1
fi
