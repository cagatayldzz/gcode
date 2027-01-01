#!/bin/bash
# Version selection: bump detection and increments.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

assert_eq patch "$(printf 'fix: a\0chore: b\0' | release_bump)" "fix and chore are patch"
assert_eq patch "$(printf 'update things\0' | release_bump)" "unconventional titles are patch"
assert_eq minor "$(printf 'fix: a\0feat(ui): b\0' | release_bump)" "feat is minor"
assert_eq major "$(printf 'feat: a\0fix!: b\0' | release_bump)" "bang is major"
assert_eq major "$(printf 'feat(git)!: a\0' | release_bump)" "scoped bang is major"
assert_eq major "$(printf 'fix: a\n\nBREAKING CHANGE: gone\0' | release_bump)" "footer is major"
assert_eq patch "$(printf 'fix: mentions feat: in body\0' | release_bump)" "feat inside a fix title is patch"

assert_eq 1.0.0 "$(next_version 0.9.4 major)" "major resets minor and patch"
assert_eq 0.2.0 "$(next_version 0.1.7 minor)" "minor resets patch"
assert_eq 0.1.8 "$(next_version 0.1.7 patch)" "patch increments"
assert_fails "rejects prerelease versions" next_version 1.0.0-beta patch
assert_fails "rejects leading zeros" next_version 01.0.0 patch
assert_fails "rejects unknown bumps" next_version 1.0.0 huge

# Each product counts from its own tags and commits, and starts at the same first version. A scratch repository holds the
# history; the functions under test run inside it.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
slug="$product_slug"
commit() {
  mkdir -p "$work/$(dirname "$1")"
  echo "$2" >>"$work/$1"
  git -C "$work" add -A
  git -C "$work" -c user.name=test -c user.email=test@example.com commit -q -m "$2"
}
next() { (cd "$work" && release_product="$1" next_release_tag "$(release_product="$1" stable_tags | head -n 1)"); }
git -C "$work" init -q
commit app.txt "feat: app"
git -C "$work" tag v0.9.0
commit "apps/$slug-chrome/manifest.json" "feat: extension"
assert_eq chrome-v0.1.0 "$(next chrome)" "the first extension release"
assert_fails "nothing changed for the desktop app since the shared release" next desktop
commit app.txt "fix: app"
assert_eq desktop-v0.1.0 "$(next desktop)" "the first desktop release starts again"
git -C "$work" tag desktop-v0.1.0
git -C "$work" tag chrome-v0.1.0
commit "apps/$slug-ios/App.swift" "feat: phone"
assert_fails "an iOS change releases no desktop app" next desktop
assert_fails "an iOS change releases no extension" next chrome
assert_eq ios-v0.1.0 "$(next ios)" "the first iOS release"

# In CI a product without changes is skipped rather than failed: preparation succeeds with an empty tag and stamps nothing.
# The clean-up of unpublished tags asks the hosting service, so it is replaced here.
prepare_chrome() (
  cd "$work"
  drop_unpublished_tags() { :; }
  GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/repository GITHUB_OUTPUT="$work/.git/output" EXPECTED_SHA="" release_product=chrome prepare
)
notice="$(prepare_chrome 2>&1)" || notice="preparation failed: $notice"
assert_contains "::notice::Nothing to release for chrome" "$notice" "a skipped release says why"
assert_eq "tag=" "$(cat "$work/.git/output")" "a skipped release hands out an empty tag"
[[ ! -e "$work/dist" ]] || { echo "FAIL: a skipped release writes no build inputs" >&2; failures=$((failures + 1)); }
commit app.txt "feat: more"
assert_eq desktop-v0.2.0 "$(next desktop)" "a feature of the desktop app is minor"

# The iOS build number follows the iOS releases only, whatever the other products have released.
build() { (cd "$work" && release_product=ios next_ios_build); }
assert_eq 1 "$(build)" "the first iOS build"
git -C "$work" tag ios-v0.1.0
assert_eq 2 "$(build)" "the next iOS build follows the iOS releases"

finish
