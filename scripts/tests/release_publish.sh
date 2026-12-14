#!/bin/bash
# The release gate and publication, against fake `gh` and `git` programs (scripts/tests/fixtures) that keep their state in a folder.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export FAKE_STATE="$work/state" GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/project RELEASE_TAG=v1.2.3 RELEASE_SHA=abc123 EXPECTED_SHA=abc123
fixtures="$PWD/scripts/tests/fixtures"
export PATH="$fixtures:$PATH"

# A clean state with the files publication expects.
reset() {
  rm -rf "$FAKE_STATE" "$work/dist"
  mkdir -p "$FAKE_STATE" "$work/dist"
  touch "$work/dist/a.zip" "$work/dist/b.tar.gz" "$work/dist/c.cdx.json" "$work/dist/SHA256SUMS.txt" "$work/dist/RELEASE_NOTES.md"
}
# Run a release command inside the scratch folder.
in_work() { (cd "$work" && "$@"); }
# What the fake programs remember about one thing; empty when nothing.
state() { cat "$FAKE_STATE/$1" 2>/dev/null || true; }

reset
assert_fails "the gate refuses a commit without a successful run" gate
echo 1 >"$FAKE_STATE/runs-ci.yml"
assert_fails "the gate needs every required workflow" gate
echo 1 >"$FAKE_STATE/runs-security.yml"
gate || { echo "FAIL: the gate accepts a commit whose workflows succeeded" >&2; failures=$((failures + 1)); }

# Priority: the waiting runs of other commits are cancelled, those of the released commit stay.
reset
printf '11 other\n12 abc123\n' >"$FAKE_STATE/waiting-ci.yml-queued"
echo "13 other" >"$FAKE_STATE/waiting-platforms.yml-in_progress"
echo "14 other" >"$FAKE_STATE/waiting-security.yml-queued"
priority >/dev/null
assert_eq $'11\n13' "$(state cancelled)" "only other commits' runs of the yielding workflows are cancelled"

# Signing: nothing to do without a key, but never a build that expects a signature the release does not carry.
reset
(unset APPLE_UPDATE_SIGNING_KEY UPDATE_PUBLIC_KEY; in_work sign >/dev/null) || { echo "FAIL: a release without a key is allowed" >&2; failures=$((failures + 1)); }
(export UPDATE_PUBLIC_KEY=abc; unset APPLE_UPDATE_SIGNING_KEY; assert_fails "a public key without the signing key" in_work sign; finish) || failures=$((failures + 1))

reset
in_work publish >/dev/null
assert_eq published "$(state release)" "a release is published"
assert_eq abc123 "$(state tag)" "on the built commit"

reset
touch "$FAKE_STATE/fail-create"
assert_fails "a failed upload stops" in_work publish
assert_eq "" "$(state tag)" "a failed upload leaves no tag"

reset
touch "$FAKE_STATE/fail-edit"
assert_fails "a failed publication stops" in_work publish
assert_eq "" "$(state tag)" "the tag that was pushed is taken back"
assert_eq draft "$(state release)" "only a draft remains"
rm "$FAKE_STATE/fail-edit"
in_work publish >/dev/null
assert_eq published "$(state release)" "running again replaces the draft and publishes"

assert_fails "a published release is never replaced" in_work publish
reset
echo other >"$FAKE_STATE/tag"
assert_fails "a tag on another commit is refused" in_work publish

finish
