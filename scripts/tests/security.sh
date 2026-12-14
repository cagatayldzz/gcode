#!/bin/bash
# The security checks stay in place: actions are pinned to commits, the scan workflow exists, and an exception in deny.toml cannot be forgotten.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

assert_not_contains() { if [[ "$2" == *"$1"* ]]; then echo "FAIL: $3" >&2; failures=$((failures + 1)); fi; }

# Every action is pinned to a full commit SHA. A version tag can be moved by the action's owner; a commit cannot. The only exception
# is an action of this repository, which is reviewed with it.
while IFS= read -r line; do
  [[ "$line" =~ uses:[[:space:]]+(\./[^[:space:]]+) ]] && continue
  if ! [[ "$line" =~ uses:[[:space:]]+[A-Za-z0-9_./-]+@[0-9a-f]{40}([[:space:]]+#[[:space:]]*v[0-9][^[:space:]]*)?$ ]]; then
    echo "FAIL: an action is not pinned to a commit, with its version in a comment: $line" >&2
    failures=$((failures + 1))
  fi
done < <(grep -rh "uses:" .github | sed -E 's/^[[:space:]-]*//')

security="$(cat .github/workflows/security.yml)"
assert_contains "cargo-deny-action" "$security" "CI scans the Rust dependencies for vulnerabilities"
assert_contains "gitleaks-action" "$security" "CI scans the history for secrets"
assert_contains "schedule:" "$security" "the scans also run weekly, for advisories published later"
assert_contains "fetch-depth: 0" "$security" "secrets are searched in the whole history"
assert_contains "permissions:" "$security" "the security workflow declares its permissions"
assert_contains "yanked = \"deny\"" "$(cat deny.toml)" "yanked dependencies fail the check"
for file in SECURITY.md docs/security.md; do
  [[ -s "$file" ]] || { echo "FAIL: $file exists" >&2; failures=$((failures + 1)); }
done
assert_contains "private vulnerability reporting" "$(cat SECURITY.md)" "SECURITY.md says how to report a vulnerability"
assert_contains "## Threat model" "$(cat docs/security.md)" "the threat model is published"

# Every exception names its end date, and none has passed.
today="$(date +%Y-%m-%d)"
while IFS= read -r entry; do
  if [[ "$entry" =~ Expires[[:space:]]+([0-9]{4}-[0-9]{2}-[0-9]{2}) ]]; then
    [[ "${BASH_REMATCH[1]}" > "$today" ]] || { echo "FAIL: an exception in deny.toml expired on ${BASH_REMATCH[1]}: $entry" >&2; failures=$((failures + 1)); }
  else
    echo "FAIL: an exception in deny.toml has no 'Expires YYYY-MM-DD' date: $entry" >&2
    failures=$((failures + 1))
  fi
done < <(grep -E '^[[:space:]]*\{[[:space:]]*id[[:space:]]*=' deny.toml || true)

finish
