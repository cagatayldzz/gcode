#!/bin/bash
# The release gate and publication, against fake `gh` and `git` programs (scripts/tests/fixtures) that keep their state in a folder.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export FAKE_STATE="$work/state" GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/project RELEASE_TAG=desktop-v1.2.3 RELEASE_SHA=abc123 EXPECTED_SHA=abc123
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

# No time passes between the gate's reads here.
gate_poll_seconds=0
gate_max_polls=2

reset
assert_fails "the gate gives up on a commit without a run" gate
echo "completed success" >"$FAKE_STATE/runs-ci.yml"
assert_fails "the gate needs every required workflow" gate
echo "completed success" >"$FAKE_STATE/runs-security.yml"
gate || { echo "FAIL: the gate accepts a commit whose workflows succeeded" >&2; failures=$((failures + 1)); }
echo "in_progress null" >"$FAKE_STATE/runs-ci.yml"
echo "completed success" >"$FAKE_STATE/runs-ci.yml.next"
gate >/dev/null || { echo "FAIL: the gate waits for a running workflow" >&2; failures=$((failures + 1)); }
echo "completed failure" >"$FAKE_STATE/runs-ci.yml"
echo "completed success" >"$FAKE_STATE/runs-ci.yml.next"
assert_fails "the gate refuses a failed workflow without waiting" gate
echo "completed success" >"$FAKE_STATE/runs-ci.yml"
rm -f "$FAKE_STATE/runs-ci.yml.next"

# An iOS release also needs the newest Mobile run that the released commit contains.
printf 'abc123\nolder\n' >"$FAKE_STATE/ancestors"
release_product=ios
assert_fails "the iOS gate needs a Mobile run" gate
echo "older success" >"$FAKE_STATE/runs-mobile.yml"
gate || { echo "FAIL: the iOS gate accepts an earlier commit's run when nothing later touched the app" >&2; failures=$((failures + 1)); }
printf 'abc123 failure\nolder success\n' >"$FAKE_STATE/runs-mobile.yml"
assert_fails "the iOS gate refuses a failed Mobile run" gate
printf 'abc123 null\nolder success\n' >"$FAKE_STATE/runs-mobile.yml"
assert_fails "the iOS gate gives up on an unfinished Mobile run" gate
echo "abc123 success" >"$FAKE_STATE/runs-mobile.yml.next"
gate >/dev/null || { echo "FAIL: the iOS gate waits for a running Mobile run" >&2; failures=$((failures + 1)); }
printf 'newer failure\nabc123 success\n' >"$FAKE_STATE/runs-mobile.yml"
gate || { echo "FAIL: the iOS gate ignores runs of commits after the released one" >&2; failures=$((failures + 1)); }
release_product=desktop
printf 'abc123 failure\n' >"$FAKE_STATE/runs-mobile.yml"
gate || { echo "FAIL: only the iOS gate asks for Mobile" >&2; failures=$((failures + 1)); }

# Priority: the waiting runs of other commits are cancelled, those of the released commit stay.
reset
printf '11 other\n12 abc123\n' >"$FAKE_STATE/waiting-ci.yml-queued"
echo "13 other" >"$FAKE_STATE/waiting-quality.yml-in_progress"
echo "14 other" >"$FAKE_STATE/waiting-security.yml-queued"
priority >/dev/null
assert_eq $'11\n13' "$(state cancelled)" "only other commits' runs of the yielding workflows are cancelled"

# Signing: a release is never published without both halves of the key.
reset
(unset APPLE_UPDATE_SIGNING_KEY UPDATE_PUBLIC_KEY; assert_fails "a release without a key" in_work sign; finish) || failures=$((failures + 1))
(export UPDATE_PUBLIC_KEY=abc; unset APPLE_UPDATE_SIGNING_KEY; assert_fails "a public key without the signing key" in_work sign; finish) || failures=$((failures + 1))

# A published release needs the tag that was pushed before the build.
reset
assert_fails "publishing needs the reserved tag" in_work publish
in_work reserve
assert_eq abc123 "$(state tag)" "the tag is reserved on the built commit"
in_work publish >/dev/null
assert_eq published "$(state release)" "a release is published"
assert_eq true "$(state latest)" "a desktop release is the latest one"

# The other products have releases of their own and never take the place of the desktop one.
for product in ios chrome; do
  reset
  touch "$work/dist/$product_name-$product-v1.2.3.zip"
  echo abc123 >"$FAKE_STATE/tag"
  (release_product="$product" RELEASE_TAG="$product-v1.2.3" in_work publish >/dev/null)
  assert_eq published "$(state release)" "a $product release is published"
  assert_eq false "$(state latest)" "a $product release is not the latest one"
done
reset
assert_fails "a tag of another product is refused" env RELEASE_PRODUCT=chrome bash -c "cd '$work' && source '$PWD/scripts/release/release.sh' && publish"

reset
echo abc123 >"$FAKE_STATE/tag"
touch "$FAKE_STATE/fail-create"
assert_fails "a failed upload stops" in_work publish

reset
echo abc123 >"$FAKE_STATE/tag"
touch "$FAKE_STATE/fail-edit"
assert_fails "a failed publication stops" in_work publish
assert_eq abc123 "$(state tag)" "the tag stays, so the job can run again"
assert_eq draft "$(state release)" "only a draft remains"
rm "$FAKE_STATE/fail-edit"
in_work publish >/dev/null
assert_eq published "$(state release)" "running again replaces the draft and publishes"

assert_fails "a published release is never replaced" in_work publish
reset
echo other >"$FAKE_STATE/tag"
assert_fails "a tag on another commit is refused" in_work publish

# Tags that failed releases left are not counted, and the next release removes them.
reset
printf 'desktop-v1.4.0\ndesktop-v1.3.0\ndesktop-v1.2.0\n' >"$FAKE_STATE/tags"
echo desktop-v1.2.0 >"$FAKE_STATE/published"
echo abc123 >"$FAKE_STATE/tag"
assert_eq desktop-v1.2.0 "$(published_tag owner/project)" "versions are counted from the published release"
# The fake remote holds one tag, so one leftover is pushed away here.
printf 'desktop-v1.3.0\ndesktop-v1.2.0\n' >"$FAKE_STATE/tags"
drop_unpublished_tags owner/project
assert_eq desktop-v1.3.0 "$(state deleted)" "only the unpublished tag is removed"
assert_eq "" "$(state tag)" "on the remote too"

finish
