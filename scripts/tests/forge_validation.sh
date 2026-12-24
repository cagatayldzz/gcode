#!/bin/bash
# The gates of the artifact validation fail on a regression, and on a missing measurement.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# Invented numbers that only exercise the comparison.
printf 'Compiling something\nfast,20,100,110\nslow,20,100,110\n' >"$work/standard.csv"
printf 'fast,20,105,110\nslow,20,105,110\n' >"$work/within.csv"
printf 'fast,20,105,110\nslow,20,130,140\n' >"$work/slower.csv"
printf 'fast,20,105,110\n' >"$work/missing.csv"
bash scripts/ci/forge/compare-benchmarks.sh "$work/standard.csv" "$work/within.csv" >/dev/null ||
  { echo "FAIL: medians within the ratio pass" >&2; failures=$((failures + 1)); }
assert_fails "a slower case blocks" bash scripts/ci/forge/compare-benchmarks.sh "$work/standard.csv" "$work/slower.csv"
assert_fails "an unmeasured case blocks" bash scripts/ci/forge/compare-benchmarks.sh "$work/standard.csv" "$work/missing.csv"
: >"$work/empty.csv"
assert_fails "no results block" bash scripts/ci/forge/compare-benchmarks.sh "$work/empty.csv" "$work/within.csv"

# Nothing that is experimental receives a secret or can publish.
for file in .github/workflows/forge-*.yml .github/actions/forge-setup/action.yml; do
  text="$(cat "$file")"
  if [[ "$text" == *"secrets."* || "$text" == *": write"* || "$text" == *"release.sh publish"* ]]; then
    echo "FAIL: $file has a secret, a write permission or publishes" >&2
    failures=$((failures + 1))
  fi
done
for file in .github/workflows/forge-*.yml; do
  triggers="$(sed -n '/^on:$/,/^permissions:$/p' "$file")"
  assert_contains "workflow_dispatch:" "$triggers" "$file is started by hand"
  if grep -Eq '^  (push|pull_request|pull_request_target|schedule|release):' <<<"$triggers"; then
    echo "FAIL: $file starts by itself" >&2
    failures=$((failures + 1))
  fi
done

finish
