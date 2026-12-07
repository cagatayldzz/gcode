#!/bin/bash
# Prints one value of product.toml, the single place the product's name is written.
#   scripts/lib/product.sh name         the name people see (the app bundle, its executable)
#   scripts/lib/product.sh slug         the name in lower case, for file names
#   scripts/lib/product.sh bundle_id    the macOS bundle identifier
# Other scripts call it instead of writing the name themselves.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
key="${1:?Usage: scripts/lib/product.sh name|slug|env_prefix|bundle_id|legacy_name}"

# Read a scalar product value without requiring a separate TOML parser in shell scripts.
value() {
  sed -n "s/^$1 = \"\([^\"]*\)\".*/\1/p" "$root/product.toml" | head -n 1
}

if [[ "$key" == slug ]]; then
  value name | tr '[:upper:]' '[:lower:]'
else
  result="$(value "$key")"
  [[ -n "$result" ]] || { echo "product.toml has no $key" >&2; exit 1; }
  echo "$result"
fi
