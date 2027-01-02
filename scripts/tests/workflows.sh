#!/bin/bash
# The workflows keep the guarantees the release process relies on.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

ci="$(cat .github/workflows/ci.yml)"
desktop="$(cat .github/workflows/release-desktop.yml)"
ios="$(cat .github/workflows/release-ios.yml)"
chrome="$(cat .github/workflows/release-chrome.yml)"
# The three products' workflows and the preparation they share, for the checks that hold for a release as a whole.
release="$desktop
$ios
$chrome
$(cat .github/actions/prepare-release/action.yml)"
action="$(cat .github/actions/build-release/action.yml)"
tests="$(cat .github/actions/test/action.yml)"

assert_contains "pull_request:" "$ci" "CI runs on pull requests"
for job in Lint "Test \${{ matrix.shard }}" Interface; do
  assert_contains "name: $job" "$ci" "CI exposes the $job check"
done
assert_contains "bash scripts/ci/test-workspace.sh interface check" "$ci" "CI compiles the interface and its tests"
# Catch configuration fragments that would violate the release workflow contract.
assert_not_contains() { if [[ "$2" == *"$1"* ]]; then echo "FAIL: $3" >&2; failures=$((failures + 1)); fi; }
assert_not_contains "runs-on: macos" "$ci" "no commit waits for a macOS runner"
assert_contains "runs-on: ubuntu-24.04" "$ci" "CI runs on Linux, where runners start at once"
assert_not_contains "macos-26" "$ci$release" "no workflow waits for the scarce macos-26 runners"
assert_contains "bash scripts/tests/run.sh" "$ci" "CI runs the shell tests"
assert_not_contains "rust-cache" "$(cat .github/workflows/quality.yml)" \
  "workflows nothing waits for leave the 10 GB of cache to the release and CI builds"
assert_contains "cancel-in-progress: \${{ github.event_name == 'pull_request' }}" "$ci" "CI cancels superseded runs of pull requests only, never a push to main"
assert_contains "bash scripts/ci/test-workspace.sh core test \${{ matrix.shard }}" "$ci" "CI tests the core crates in shards"
assert_contains "core lint" "$ci" "CI invokes the shared lint rules"
# The core runners have no GUI libraries: a package that reaches the window toolkit and is missing from the interface selection
# fails their build. Linux is asked for on every system, because that is where those runners are.
selected="$(sed -nE 's/^interface=\((.*)\)$/\1/p' scripts/ci/test-workspace.sh | tr ' ' '\n' | LC_ALL=C sort)"
graphical="$(cargo tree --locked --workspace --target x86_64-unknown-linux-gnu --invert gpui-kit --edges normal,build,dev \
  --prefix none | awk '/^ws-/ { print $1 }' | LC_ALL=C sort -u)"
assert_eq "$graphical" "$selected" "every package built on the window toolkit is in the interface selection"

assert_not_contains "inputs.release-tag" "$release" "the release asks for no version; it continues from the latest tag"
assert_contains "github.ref_name == github.event.repository.default_branch" "$release" "release runs from the default branch only"
assert_contains "cancel-in-progress: false" "$release" "a running release is never cancelled"
test_job="$(sed -n '/^  test:$/,/^  prepare:$/p' <<<"$desktop")"
assert_not_contains "needs:" "$test_job" "tests do not wait for another job"
assert_contains "github.ref_name == github.event.repository.default_branch" "$test_job" "tests skip release dispatches from other branches"
prepare_job="$(sed -n '/^  prepare:$/,/^  release:$/p' <<<"$desktop")"
assert_not_contains "needs:" "$prepare_job" "preparation runs beside the tests"
assert_contains "bash scripts/release/release.sh reserve" "$release" "the tag is pushed before anything is built"
assert_contains "contents: write" "$prepare_job" "preparation may push the tag"
assert_contains "needs: prepare" "$release" "platform builds wait for preparation only; publishing waits for the tests"
assert_contains "needs: [prepare, test, release]" "$release" "publishing waits for the version, every test and every platform build"
for part in macos-windows macos-interface macos-packages; do
  assert_contains "target: $part, runner: macos-15" "$test_job" "the release runs $part on macOS 15, the oldest system the app supports (LSMinimumSystemVersion)"
done
assert_contains 'bash scripts/ci/test-workspace.sh "$COVERAGE"' "$tests" "the release runs the part of the workspace its job names"
for target in linux windows core; do
  assert_contains "target: $target," "$test_job" "the release tests $target"
done
assert_contains "uses: ./.github/actions/test" "$test_job" "the release runs the shared test steps"
assert_contains "scripts/ci/test-workspace.sh core" "$tests" "release and CI share Rust test selection"
assert_contains "bash scripts/tests/run.sh" "$tests" "the release tests run the release automation tests"
# A cache name that CI never saves is not an error for the runner: every release would silently build from nothing.
assert_contains "shared-key: core-linux-\${{ strategy.job-index }}" "$ci" "CI saves one cache per test shard"
assert_contains "shared-key: core-linux-0" "$tests" "the release restores a cache that CI saves"
for platform in macos-arm64 linux-x86_64 linux-aarch64 windows-x86_64; do
  assert_contains "platform: $platform" "$release" "the release matrix builds $platform"
done
# Every new release target must have a matching archive entry in the public guide.
support_matrix="$(cat apps/gcode-web/guide/platforms.md)"
while IFS= read -r platform; do
  assert_contains "$platform." "$support_matrix" "the support matrix documents the archive suffix for $platform"
done < <(sed -nE 's/.*platform: ([a-z0-9_-]+),.*/\1/p' <<<"$release")
publisher="$(cat scripts/release/release.sh)"
assert_contains 'files=(./*.zip ./*.tar.gz ./*.cdx.json SHA256SUMS.txt)' "$publisher" "publishing uploads the archives, the SBOM and the checksum manifest"
assert_not_contains "install.sh" "$release" "publishing omits the standalone installer"
assert_contains "--draft" "$publisher" "the release is created as a draft first"
assert_contains "bash scripts/release/release.sh publish" "$release" "publishing goes through the retryable script"
assert_not_contains "release.sh gate" "$release" "a release does not wait for the runs of other workflows"
assert_contains "bash scripts/release/release.sh sign" "$release" "the checksum list is signed"
assert_contains "UPDATE_PUBLIC_KEY: \${{ vars.UPDATE_PUBLIC_KEY }}" "$release" "release builds carry the public key of the updates"
assert_contains "actions/attest-build-provenance@" "$release" "release files carry signed provenance"
assert_contains "sha256sum --check SHA256SUMS.txt" "$release" "checksums are verified before publishing"
assert_contains "bash scripts/release/release.sh finalize" "$release" "assets are finalized by the release script"

cache_line="$(grep -n 'rust-cache' <<<"$action" | head -n 1 | cut -d: -f1)"
inputs_line="$(grep -n 'release-inputs' <<<"$action" | head -n 1 | cut -d: -f1)"
[[ "$cache_line" -lt "$inputs_line" ]] || { echo "FAIL: the Rust cache is restored before the stamped version files are downloaded" >&2; failures=$((failures + 1)); }

assert_contains "bash scripts/release/notarize-app.sh" "$action" "the macOS build notarizes the app"
assert_contains "cargo build --locked --release -p ws-desktop" "$action" "the other platforms build the release executable"
assert_contains "bash scripts/release/release.sh package" "$action" "the build packages with the release script"
assert_contains "UPDATE_TEAM_ID" "$action" "the release build knows which team must sign its updates"

for variable in APPLE_CERTIFICATE_BASE64 APPLE_CERTIFICATE_PASSWORD APPLE_ID APPLE_TEAM_ID APPLE_APP_SPECIFIC_PASSWORD; do
  assert_contains "secrets.$variable" "$release" "release reads $variable"
done

# Each product is started by hand from its own workflow, so that a run shows one product's jobs only.
for product in desktop ios chrome; do
  workflow="$(cat ".github/workflows/release-$product.yml")"
  assert_contains "workflow_dispatch:" "$workflow" "the $product release can be started"
  assert_contains "RELEASE_PRODUCT: $product" "$workflow" "the scripts release $product"
  assert_contains "group: release-$product" "$workflow" "the $product release waits for none of the others"
  assert_contains "cancel-in-progress: false" "$workflow" "a running $product release is never cancelled"
  assert_contains "github.ref_name == github.event.repository.default_branch" "$workflow" "$product releases from the default branch only"
  assert_contains "uses: ./.github/actions/prepare-release" "$workflow" "the $product release prepares its version like the others"
done
# The lines of one job of a workflow: from its name to the next job's.
job() { awk -v name="  $2:" '$0 == name { inside = 1; print; next } /^  [a-z-]+:$/ { inside = 0 } inside' <<<"$1"; }
testflight_job="$(job "$ios" testflight)"
assert_contains "uses: ./.github/workflows/mobile.yml" "$(job "$ios" test-ios)" "an iOS release tests the app with the steps of the Mobile workflow"
assert_contains "package_tests_only: true" "$(job "$ios" test-ios)" "an iOS release runs the package tests only"
assert_contains "needs: [prepare, test-ios]" "$testflight_job" "nothing is uploaded before the app's tests passed"
assert_contains "RELEASE_TAG: \${{ needs.prepare.outputs.tag }}" "$testflight_job" "the iOS app carries the version of its release"
assert_contains "build: \${{ steps.version.outputs.build }}" "$(job "$ios" prepare)" "the iOS build number reaches the upload"
assert_contains "bash scripts/release/testflight.sh" "$testflight_job" "the upload goes through its script"
assert_contains "runs-on: xcode-27" "$testflight_job" "the upload is built with the iOS 27 SDK"
assert_contains "needs: [prepare, testflight]" "$(job "$ios" publish-ios)" "only an accepted upload gets a release"
assert_contains "bash scripts/release/release.sh package" "$(job "$chrome" publish-chrome)" "the extension is archived by the release script"

# A release with nothing in it skips what would build or publish it instead of failing.
assert_contains "needs.prepare.outputs.tag != ''" "$(job "$desktop" release)" "no platform is built without changes"
assert_contains "needs.prepare.outputs.tag != ''" "$testflight_job" "nothing is uploaded without changes"
assert_contains "needs.prepare.outputs.tag != ''" "$(job "$chrome" publish-chrome)" "no extension is published without changes"

# The mobile app is checked on macOS beside CI, without anything secret.
mobile="$(cat .github/workflows/mobile.yml)"
assert_contains "pull_request:" "$mobile" "the mobile app is checked on pull requests"
assert_contains "workflow_call:" "$mobile" "the iOS release can call it"
assert_contains "bash scripts/ci/test-mobile.sh" "$mobile" "its package tests run"
assert_contains "bash scripts/ci/test-mobile-simulator.sh" "$mobile" "the paired workflow runs in a simulator"
assert_contains "if: inputs.package_tests_only != true" "$mobile" "a caller can leave the simulator out, a push cannot"
assert_contains "crates/remote/**" "$mobile" "a change of the computer's protocol is tried against the phone"
assert_contains "remote-fixture" "$(cat scripts/ci/test-mobile.sh)" "the package tests run against the scripted computer"
assert_not_contains "secrets." "$mobile" "the mobile tests need no credential"

# Succeeds when the text (read from stdin) invokes a runtime other than shell and Rust. Whole-line and trailing shell or YAML
# comments are removed first, so documentation that merely mentions a runtime is not mistaken for an invocation.
uses_foreign_runtime() {
  sed -E 's/^[[:space:]]*#.*$//; s/[[:space:]]#.*$//' | grep -Eq '(^|[^a-z])(bun|npm|node|python3?|ruby)( |$)'
}

# Regression cases for the detector: real invocations are caught, comments and unrelated words are not.
uses_foreign_runtime <<<"  run: bun install" || { echo "FAIL: a bun invocation is detected" >&2; failures=$((failures + 1)); }
uses_foreign_runtime <<<"python3 build.py" || { echo "FAIL: a python3 invocation is detected" >&2; failures=$((failures + 1)); }
uses_foreign_runtime <<<"cargo build # node is not used" && { echo "FAIL: a trailing comment is ignored" >&2; failures=$((failures + 1)); }
uses_foreign_runtime <<<"# the node cache is pruned too" && { echo "FAIL: a comment line is ignored" >&2; failures=$((failures + 1)); }
uses_foreign_runtime <<<"  # Usage: bun is documented here" && { echo "FAIL: an indented comment line is ignored" >&2; failures=$((failures + 1)); }
uses_foreign_runtime <<<"cargo build --release" && { echo "FAIL: plain cargo commands are accepted" >&2; failures=$((failures + 1)); }

# App and release automation use shell and Rust. Docusaurus uses Bun in the documentation workflow.
for file in .github/workflows/*.yml .github/actions/*/action.yml scripts/*/*.sh; do
  [[ "$file" == .github/workflows/docs.yml || "$file" == scripts/tests/* ]] && continue
  if uses_foreign_runtime <"$file"; then
    echo "FAIL: $file uses a runtime other than shell and Rust" >&2
    failures=$((failures + 1))
  fi
done

# Quality only measures and searches: it runs weekly or by hand, so a change shows no duplicate or skipped checks.
quality="$(cat .github/workflows/quality.yml)"
assert_contains "schedule:" "$quality" "coverage and fuzzing run on a schedule"
assert_not_contains "pull_request:" "$quality" "coverage and fuzzing do not run per pull request"
assert_not_contains "push:" "$quality" "coverage and fuzzing do not run per push"

assert_contains "runner: windows-2025" "$test_job" "the Windows behaviour is tested on Windows"
assert_contains "platform_smoke" "$tests" "the terminal is exercised on ConPTY"
assert_contains "test-linux-desktop.sh" "$tests" "Linux is started under X11 and Wayland"

finish
