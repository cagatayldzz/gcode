#!/bin/bash
# Usage:
#   scripts/release/release.sh [desktop|ios|chrome]
#                                          request a release of one product (desktop when none is named): dispatches the
#                                          Release workflow for the default branch
#   scripts/release/release.sh prepare    (CI) choose the next version from commits and stamp the build inputs
#   scripts/release/release.sh reserve    (CI) push the release's tag before anything is built
#   scripts/release/release.sh notes      (CI) write dist/RELEASE_NOTES.md from commit titles
#   scripts/release/release.sh priority   (CI) cancel the runs of other commits, so the release does not wait for a runner behind them
#   scripts/release/release.sh gate       (CI) wait until the CI and Security workflows succeeded for this very commit
#   scripts/release/release.sh retry      (CI) run a workflow's failed jobs again when GitHub never gave them a runner
#   scripts/release/release.sh watch      (CI) follow a run and start its jobs again when they wait too long for a runner
#   scripts/release/release.sh package    (CI) archive the build of the host platform as dist/<name>-<tag>-<platform>.<zip|tar.gz>
#                                              and record its checksum beside it
#   scripts/release/release.sh finalize   (CI) check the assets against those checksums and write dist/SHA256SUMS.txt
#   scripts/release/release.sh sbom       (CI) write dist/<name>-<tag>-sbom.cdx.json, the list of what the build is made of
#   scripts/release/release.sh sign       (CI) sign dist/SHA256SUMS.txt for the updaters of Linux and Windows
#   scripts/release/release.sh publish    (CI) publish the release; safe to run again after a failure
#
# The three products are released on their own, each with its own tags (`desktop-v*`, `ios-v*`, `chrome-v*`); in CI
# RELEASE_PRODUCT names the one a run releases. The first version of each is 0.1.0; after that it follows Conventional
# Commits: a breaking change is major, `feat` is minor, anything else is patch.
# The script can be sourced (the tests do) without running anything.

set -euo pipefail

usage="Usage: scripts/release/release.sh [desktop|ios|chrome|priority|gate|retry|watch|prepare|reserve|notes|package|finalize|sbom|sign|publish]"
# The workflows that must have succeeded on a commit before it can be released.
required_workflows=("ci.yml" "security.yml")
# The workflows that give up their runners to a release. The website and the security checks are short and stay.
yielding_workflows=("ci.yml" "quality.yml")
# How long a job may wait for a runner before it is queued again. GitHub hands out late runners about every five minutes (jobs start
# 5:03 to 5:06 after they were queued), so a limit of exactly five minutes would give up seconds before one arrives.
runner_wait_seconds=360
# How often a watched run is read, and how many times its jobs are queued again before GitHub's own limit applies.
watch_poll_seconds=30
watch_max_reruns=10
# How often the gate reads the checks that are still running, and how many times before it gives up (75 minutes in all, within the
# limit of the job that runs it).
gate_poll_seconds=30
gate_max_polls=150
# One archive per platform: <platform>.<extension>. Each is built by one entry of the release workflow's matrix.
release_targets=("macos-arm64.zip" "linux-x86_64.tar.gz" "linux-aarch64.tar.gz" "windows-x86_64.zip")
# The product being released, and the version its first release carries.
release_product="${RELEASE_PRODUCT:-desktop}"
first_version="0.1.0"
# The product's short name, which the app folders carry.
product_slug="$("$(dirname "${BASH_SOURCE[0]}")/../lib/product.sh" slug)"
# The product's name, from product.toml.
product_name="$("$(dirname "${BASH_SOURCE[0]}")/../lib/product.sh" name)"
sections=("New Features" "Bug Fixes" "Documentation" "Chores")

# Report invalid inputs or release preconditions to the caller.
fail() {
  echo "$1" >&2
  exit 1
}

# Pure helpers.

# Read full commit messages separated by NUL bytes on stdin and print major, minor or patch.
release_bump() {
  local message bump="patch"
  while IFS= read -r -d '' message; do
    if printf '%s\n' "$message" | grep -Eiq '^[a-z]+(\([^)]+\))?!:' || printf '%s\n' "$message" | grep -Eq '^BREAKING[ -]CHANGE:[[:space:]]'; then
      echo major
      return
    fi
    if printf '%s\n' "$message" | grep -Eiq '^feat(\([^)]+\))?:'; then
      bump="minor"
    fi
  done
  echo "$bump"
}

# next_version <current> <major|minor|patch>
next_version() {
  local current="$1" bump="$2" major minor patch
  [[ "$current" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail "Invalid stable version: $current"
  IFS=. read -r major minor patch <<<"$current"
  case "$bump" in
    major) echo "$((major + 1)).0.0" ;;
    minor) echo "$major.$((minor + 1)).0" ;;
    patch) echo "$major.$minor.$((patch + 1))" ;;
    *) fail "Release bump must be patch, minor or major." ;;
  esac
}

# artifact_names <tag>: one asset name per line.
artifact_names() {
  local tag="${1:-}" suffix
  [[ "$tag" =~ ^desktop-v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release tag."
  for suffix in "${release_targets[@]}"; do
    echo "$product_name-$tag-$suffix"
  done
}

# asset_name <tag> <platform>: the archive name of one platform.
asset_name() {
  local tag="$1" platform="$2" suffix
  [[ "$tag" =~ ^desktop-v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release tag."
  for suffix in "${release_targets[@]}"; do
    if [[ "$suffix" == "$platform."* ]]; then
      echo "$product_name-$tag-$suffix"
      return
    fi
  done
  fail "Unsupported release platform: $platform"
}

# host_platform: the release platform of the machine that runs the build, as written in asset names.
host_platform() {
  local system machine
  system="$(uname -s)"
  machine="$(uname -m)"
  case "$system/$machine" in
    Darwin/arm64) echo macos-arm64 ;;
    Linux/x86_64) echo linux-x86_64 ;;
    Linux/aarch64 | Linux/arm64) echo linux-aarch64 ;;
    MINGW*/x86_64 | MSYS*/x86_64) echo windows-x86_64 ;;
    *) fail "Unsupported release host: $system/$machine" ;;
  esac
}

# note_section <subject>: the release notes section a commit title belongs to.
note_section() {
  case "$1" in
    feat:* | feat\(*) echo "New Features" ;;
    fix:* | fix\(*) echo "Bug Fixes" ;;
    docs:* | docs\(*) echo "Documentation" ;;
    *) echo "Chores" ;;
  esac
}

# render_notes <repository> <tag> <previous-tag or empty>: commits as "<sha>TAB<subject>" lines on stdin.
render_notes() {
  local repository="$1" tag="$2" previous="$3" base commits section sha subject printed
  base="https://github.com/$repository"
  commits="$(cat)"
  [[ -n "$commits" ]] || fail "There are no changes to release."
  for section in "${sections[@]}"; do
    printed=""
    while IFS=$'\t' read -r sha subject; do
      [[ "$(note_section "$subject")" == "$section" ]] || continue
      if [[ -z "$printed" ]]; then
        printf '## %s\n\n' "$section"
        printed=1
      fi
      printf -- '- %s ([%s](%s/commit/%s))\n' "$subject" "${sha:0:7}" "$base" "$sha"
    done <<<"$commits"
    [[ -z "$printed" ]] || echo
  done
  printf '## Changelog\n\n'
  if [[ -n "$previous" ]]; then
    printf '[Full Changelog: %s...%s](%s/compare/%s...%s)\n\n' "$previous" "$tag" "$base" "$previous" "$tag"
  else
    printf '[Full Changelog](%s/commits/%s)\n\n' "$base" "$tag"
  fi
}

# Emit only the digest on both Linux and macOS runners.
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  else
    shasum -a 256 "$1" | cut -d ' ' -f 1
  fi
}

# Replace the first `version = "…"` after a matching header line, or every package whose name matches, in place.
rewrite() {
  local file="$1" tmp
  shift
  tmp="$(mktemp)"
  awk "$@" "$file" >"$tmp"
  cat "$tmp" >"$file"
  rm -f "$tmp"
}

# stamp_version <root> <version> <build-number>: write the version into every build input below <root>.
stamp_version() {
  local root="$1" version="$2" build="$3"
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid version: $version"
  [[ "$build" =~ ^[0-9]+$ ]] || fail "Invalid build number: $build"

  grep -q '^\[workspace\.package\]' "$root/Cargo.toml" || fail "Could not stamp [workspace.package] in Cargo.toml."
  rewrite "$root/Cargo.toml" -v v="$version" '
    /^\[/ { inside = ($0 == "[workspace.package]") }
    inside && !done && /^version = / { print "version = \"" v "\""; done = 1; next }
    { print }'

  grep -Eq '^name = "ws-[a-z-]+"$' "$root/Cargo.lock" || fail "Could not stamp the workspace packages in Cargo.lock."
  rewrite "$root/Cargo.lock" -v v="$version" '
    /^name = "ws-[a-z-]+"$/ { ours = 1; print; next }
    ours && /^version = / { print "version = \"" v "\""; ours = 0; next }
    { ours = 0; print }'

  grep -q '^  "version": ' "$root/package.json" || fail "Could not stamp package.json."
  sed -E -i.bak "s/^(  \"version\": \")[^\"]+/\1$version/" "$root/package.json"

  local plist="$root/apps/gcode-desktop/resources/Info.plist"
  sed -E -i.bak \
    -e "s#(<key>CFBundleShortVersionString</key><string>)[^<]+#\1$version#" \
    -e "s#(<key>CFBundleVersion</key><string>)[^<]+#\1$build#" "$plist"
  rm -f "$root/package.json.bak" "$plist.bak"
}

# stamp_extension <root> <version>: write the version into the Chrome extension's manifest.
stamp_extension() {
  local manifest="$1/apps/$product_slug-chrome/manifest.json" version="$2"
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid version: $version"
  grep -q '^  "version": ' "$manifest" || fail "Could not stamp the extension's manifest."
  sed -E -i.bak "s/^(  \"version\": \")[^\"]+/\1$version/" "$manifest"
  rm -f "$manifest.bak"
}

# require_tag <tag>: the tag has to be a version of the product being released.
require_tag() {
  [[ "${1:-}" =~ ^(desktop|ios|chrome)-v[0-9]+\.[0-9]+\.[0-9]+$ && "${1%-v*}" == "$release_product" ]] || fail "Invalid release tag."
}

# The product's name as release titles write it.
product_label() {
  case "$release_product" in
    desktop) echo Desktop ;;
    ios) echo iOS ;;
    chrome) echo Chrome ;;
    *) fail "Unknown product: $release_product" ;;
  esac
}

# The paths whose commits belong to the product being released, one git pathspec per line. The desktop app is everything but
# the other two, which only ship what is in their own folders (the iOS project also reads the name and the icon).
product_paths() {
  case "$release_product" in
    desktop) printf '%s\n' . ":(exclude)apps/$product_slug-ios" ":(exclude)apps/$product_slug-chrome" ;;
    ios) printf '%s\n' "apps/$product_slug-ios" product.toml "apps/$product_slug-desktop/resources/icon.png" ;;
    chrome) printf '%s\n' "apps/$product_slug-chrome" ;;
    *) fail "Unknown product: $release_product" ;;
  esac
}

# finalize_assets <directory> <tag>: check the archives, then write the shared checksum manifest.
finalize_assets() {
  local directory="$1" tag="$2" names name expected found digest
  names="$(artifact_names "$tag")"
  found="$(cd "$directory" && ls -1 | grep -E '\.(zip|tar\.gz|dmg)$' | sort || true)"
  expected="$(printf '%s\n' "$names" | sort)"
  [[ "$found" == "$expected" ]] || fail "Release assets do not match the required platform matrix."
  : >"$directory/SHA256SUMS.txt"
  while IFS= read -r name; do
    [[ -s "$directory/$name" ]] || fail "Empty release asset: $name"
    # The build recorded what it packaged; the archive that arrived here has to be that one.
    [[ -f "$directory/$name.sha256" ]] || fail "No build checksum for $name."
    digest="$(sha256_of "$directory/$name")"
    [[ "$(cat "$directory/$name.sha256")" == "$digest" ]] || fail "$name is not the archive the build produced."
    printf '%s  %s\n' "$digest" "$name" >>"$directory/SHA256SUMS.txt"
  done <<<"$names"
}

# Commands.

# Cancel what is queued or running for other commits: the release matters more, and runners (macOS above all) are few. Runs of the
# released commit stay, since the gate asks for them. A run that cannot be listed or cancelled never stops the release.
priority() {
  require_ci
  local repository="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" sha="${EXPECTED_SHA:?EXPECTED_SHA is required}"
  local workflow status id head
  for workflow in "${yielding_workflows[@]}"; do
    for status in queued pending waiting in_progress; do
      while read -r id head; do
        [[ -n "$id" && "$head" != "$sha" ]] || continue
        if gh run cancel "$id" --repo "$repository"; then
          echo "Cancelled run $id of $workflow."
        fi
      done < <(gh api "repos/$repository/actions/workflows/$workflow/runs?status=$status&per_page=100" \
        --jq '.workflow_runs[] | "\(.id) \(.head_sha)"' || true)
    done
  done
}

# Where a required workflow stands for one commit: `success`, or `pending` while its newest run is unfinished or not listed yet.
# A run that ended any other way fails the release.
workflow_state() {
  local repository="$1" sha="$2" workflow="$3" run
  run="$(gh api "repos/$repository/actions/workflows/$workflow/runs?head_sha=$sha&event=push&per_page=1" \
    --jq '.workflow_runs[] | "\(.status) \(.conclusion)"')" || fail "Could not read the runs of $workflow."
  case "$run" in
    "completed success") echo success ;;
    completed*) fail "$workflow did not succeed for $sha. Fix it and request the release again." ;;
    *) echo pending ;;
  esac
}

# The same for the simulator tests of the iOS app. Mobile runs only for pushes that touch what the app depends on, so the run that
# counts is the newest one of the released commit or of a commit before it; an older success never hides a later failed or
# unfinished run.
mobile_state() {
  local repository="$1" sha="$2" runs head conclusion
  # The API lists the newest run first.
  runs="$(gh api "repos/$repository/actions/workflows/mobile.yml/runs?event=push&per_page=50" \
    --jq '.workflow_runs[] | "\(.head_sha) \(.conclusion)"')" || fail "Could not read the runs of mobile.yml."
  while read -r head conclusion; do
    # Commits pushed after the released one are not part of it.
    git merge-base --is-ancestor "$head" "$sha" 2>/dev/null || continue
    case "$conclusion" in
      success) echo success ;;
      null) echo pending ;;
      *) fail "mobile.yml did not succeed for $head, its latest run for $sha. Fix it and request the release again." ;;
    esac
    return
  done <<<"$runs"
  fail "No run of mobile.yml covers $sha."
}

# Require a successful run of every required workflow for the commit that is about to be released, not for an earlier one. An iOS
# release also needs the app's own tests, which follow the rule of `mobile_state`. A release is often requested right after a
# push, so checks that are still running are waited for; all are read each round, so a failure ends the wait at once.
gate() {
  require_ci
  local repository="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" sha="${EXPECTED_SHA:?EXPECTED_SHA is required}"
  local workflow state waiting poll
  for ((poll = 1; poll <= gate_max_polls; poll++)); do
    waiting=""
    for workflow in "${required_workflows[@]}"; do
      # A failure is reported inside the substitution, which only ends its own shell.
      state="$(workflow_state "$repository" "$sha" "$workflow")" || exit 1
      [[ "$state" == success ]] || waiting="$waiting $workflow"
    done
    if [[ "$release_product" == ios ]]; then
      state="$(mobile_state "$repository" "$sha")" || exit 1
      [[ "$state" == success ]] || waiting="$waiting mobile.yml"
    fi
    [[ -n "$waiting" ]] || return 0
    echo "Waiting for$waiting."
    sleep "$gate_poll_seconds"
  done
  fail "Still not finished for $sha:$waiting. Request the release again once it is."
}

# Run the failed jobs of one attempt again, but only when every one of them is a job that GitHub never gave a runner (hosted macOS
# runners are short at times). Such a job has no steps and says so in an annotation; a real failure or a cancel by hand does not.
retry() {
  require_ci
  local repository="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" run="${RUN_ID:?RUN_ID is required}"
  local attempt="${RUN_ATTEMPT:?RUN_ATTEMPT is required}" jobs id steps annotations
  jobs="$(gh api "repos/$repository/actions/runs/$run/attempts/$attempt/jobs?per_page=100" \
    --jq '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | "\(.id) \(.steps | length)"')" ||
    fail "Could not read the jobs of run $run."
  if [[ -z "$jobs" ]]; then
    echo "No job to run again."
    return
  fi
  while read -r id steps; do
    annotations="$(gh api "repos/$repository/check-runs/$id/annotations" --jq '.[].message')" || fail "Could not read job $id."
    if [[ "$steps" != 0 || "$annotations" != *"was not acquired by Runner"* ]]; then
      echo "Job $id did not fail for lack of a runner; the run is left as it is."
      return
    fi
  done <<<"$jobs"
  gh run rerun "$run" --failed --repo "$repository" || fail "Could not run the jobs of run $run again."
  echo "Run $run is running again."
}

# Follow one run until it ends, and queue its jobs again when they wait too long for a runner. GitHub cancels whole runs only, so
# nothing is cancelled while another job still runs, after a real failure (running again would repeat that job too), or while a newer
# run waits for the same branch (the repeated run would push it out of the queue). `retry` covers what is left to GitHub's own limit.
watch() {
  require_ci
  local repository="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" run="${RUN_ID:?RUN_ID is required}"
  local attempt=1 reruns=0 cancelled="" tries=0 state status current workflow branch jobs newer
  while true; do
    sleep "$watch_poll_seconds"
    # A read that fails is repeated at the next turn; the time limit of the job ends a watch that never succeeds.
    state="$(gh api "repos/$repository/actions/runs/$run" --jq '"\(.status) \(.run_attempt) \(.workflow_id) \(.head_branch)"')" || continue
    read -r status current workflow branch <<<"$state"
    # Right after a rerun GitHub may still describe the attempt before it.
    [[ "$current" -ge "$attempt" ]] || continue
    # Someone else already started the next attempt, so there is nothing left to run again.
    [[ "$current" == "$attempt" ]] || cancelled=""
    attempt="$current"

    if [[ "$status" == completed ]]; then
      if [[ -z "$cancelled" ]]; then
        echo "Run $run has ended."
        return
      fi
      # Only a completed run can be started again, which is why this waits for the cancel to finish.
      if gh run rerun "$run" --failed --repo "$repository"; then
        reruns=$((reruns + 1)) attempt=$((attempt + 1)) cancelled="" tries=0
        echo "Run $run is queued again ($reruns of $watch_max_reruns)."
      else
        tries=$((tries + 1))
        [[ "$tries" -lt 5 ]] || fail "Could not run the jobs of run $run again."
      fi
      continue
    fi
    [[ -z "$cancelled" && "$reruns" -lt "$watch_max_reruns" ]] || continue

    # One "<status> <conclusion> <seconds since it was queued>" line per job.
    jobs="$(gh api "repos/$repository/actions/runs/$run/jobs?per_page=100" \
      --jq '.jobs[] | "\(.status) \(.conclusion) \(now - (.created_at | fromdateiso8601) | floor)"')" || continue
    waits_too_long "$runner_wait_seconds" <<<"$jobs" || continue
    newer="$(gh api -X GET "repos/$repository/actions/workflows/$workflow/runs" -f branch="$branch" -f status=pending --jq .total_count)" || continue
    [[ "$newer" == 0 ]] || continue
    if gh run cancel "$run" --repo "$repository"; then
      cancelled=1
      echo "Run $run got no runner in $runner_wait_seconds seconds."
    fi
  done
}

# waits_too_long <seconds>: whether, of the jobs on stdin, one waits longer than this and none is running or has failed.
waits_too_long() {
  local limit="$1" status conclusion age late=1
  while read -r status conclusion age; do
    case "$status/$conclusion" in
      completed/success | completed/skipped | completed/neutral | /) ;;
      queued/*) [[ "$age" -le "$limit" ]] || late=0 ;;
      *) return 1 ;;
    esac
  done
  return "$late"
}

# write_sbom <tag> <output>: a CycloneDX list of every crate the lockfile resolves, with its version and license.
write_sbom() {
  local tag="$1" output="$2"
  command -v jq >/dev/null 2>&1 || fail "jq is required to write the SBOM."
  cargo metadata --locked --format-version 1 | jq --arg name "$product_name" --arg version "${tag##*-v}" '{
    bomFormat: "CycloneDX", specVersion: "1.5", version: 1,
    metadata: { component: { type: "application", name: $name, version: $version } },
    components: [ .packages[] | select(.source != null) | {
      type: "library", name, version, purl: "pkg:cargo/\(.name)@\(.version)",
      licenses: (if .license then [ { expression: .license } ] else [] end) } ] }' >"$output"
}

# The SBOM of this release, published beside the archives.
sbom() {
  require_ci
  local tag="${RELEASE_TAG:-}"
  artifact_names "$tag" >/dev/null
  mkdir -p dist
  write_sbom "$tag" "dist/$product_name-$tag-sbom.cdx.json"
}

# Sign the checksum list with the release key. A public release without a signature could not be checked by anyone, so both halves
# of the key are required.
sign() {
  require_ci
  [[ -f dist/SHA256SUMS.txt ]] || fail "Run finalize before sign."
  [[ -n "${APPLE_UPDATE_SIGNING_KEY:-}" ]] || fail "Add the APPLE_UPDATE_SIGNING_KEY Actions secret: releases must be signed."
  [[ -n "${UPDATE_PUBLIC_KEY:-}" ]] || fail "Add the UPDATE_PUBLIC_KEY Actions variable: builds need it to check the signature."
  cargo run --locked --quiet -p ws-updater --bin ws-release-sign -- dist/SHA256SUMS.txt || fail "Could not sign the checksum list."
}

# Push the release's tag before anything is built. GitHub refuses the workflow token a new tag or release for a commit whose
# workflow files differ from the default branch's (403), so a tag made at publishing time fails whenever a workflow changed
# while the release was running. A tag whose release never gets published is removed by the next `prepare`.
reserve() {
  require_ci
  local tag="${RELEASE_TAG:-}" sha="${RELEASE_SHA:?RELEASE_SHA is required}"
  require_tag "$tag"
  git tag -f "$tag" "$sha" && git push origin "refs/tags/$tag" || fail "Could not push the tag $tag. Request the release again."
}

# Publish the release from dist/ on the tag that `reserve` pushed. Nothing is visible to users until the last step, and every step
# can be repeated: a draft left by an earlier attempt is replaced.
publish() {
  require_ci
  local tag="${RELEASE_TAG:-}" sha="${RELEASE_SHA:?RELEASE_SHA is required}" repository="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}"
  local state remote
  require_tag "$tag"
  # Only the desktop app and the extension have files to download; the iOS app is delivered by TestFlight.
  local files=() latest=false
  case "$release_product" in
    desktop)
      [[ -f dist/SHA256SUMS.txt ]] || fail "Run finalize before publish."
      # The updater and the download links read the latest release, so only a desktop release may be it.
      latest=true
      ;;
    chrome) [[ -f "dist/$product_name-$tag.zip" ]] || fail "Run package before publish." ;;
  esac
  state="$(gh release view "$tag" --repo "$repository" --json isDraft --jq .isDraft 2>/dev/null || true)"
  [[ "$state" != false ]] || fail "$tag is already published."
  remote="$(git ls-remote origin "refs/tags/$tag" | cut -f1)"
  [[ "$remote" == "$sha" ]] || fail "The tag $tag is not on the built commit. Request the release again."
  [[ "$state" != true ]] || gh release delete "$tag" --repo "$repository" --yes || fail "Could not replace the draft of $tag."
  # The tag exists already, so GitHub is not asked to create one.
  (
    cd dist
    case "$release_product" in
      desktop)
        files=(./*.zip ./*.tar.gz ./*.cdx.json SHA256SUMS.txt)
        [[ ! -f SHA256SUMS.txt.sig ]] || files+=(SHA256SUMS.txt.sig)
        ;;
      chrome) files=("$product_name-$tag.zip") ;;
    esac
    gh release create "$tag" ${files[@]+"${files[@]}"} \
      --repo "$repository" --verify-tag --title "$product_name $(product_label) ${tag##*-v}" --notes-file RELEASE_NOTES.md --draft
  ) || fail "Could not upload $tag. Run the publish job again."
  gh release edit "$tag" --repo "$repository" --verify-tag --draft=false "--latest=$latest" ||
    fail "Could not publish $tag. Run the publish job again."
}

# Order the product's stable release tags newest first while excluding prereleases.
stable_tags() {
  git tag --list "$release_product-v*" --sort=-version:refname |
    grep -E "^$release_product-v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$" || true
}

# published_tag <repository>: the newest tag of the product that has a published release, or nothing. A failed or running release
# has a tag already, which no version is counted from.
published_tag() {
  local published tag
  published="$(gh api --paginate "repos/$1/releases?per_page=100" --jq '.[] | select(.draft | not) | .tag_name')" ||
    fail "Could not read the releases."
  while IFS= read -r tag; do
    if grep -Fxq -- "$tag" <<<"$published"; then
      echo "$tag"
      return
    fi
  done < <(stable_tags)
}

# drop_unpublished_tags <repository>: remove the tags that failed releases left above the newest published one. Only `prepare`
# calls this: the workflow runs one release of a product at a time, so no running release owns such a tag.
drop_unpublished_tags() {
  local published tag
  published="$(published_tag "$1")" || return
  while IFS= read -r tag; do
    [[ -n "$tag" && "$tag" != "$published" ]] || break
    git push origin ":refs/tags/$tag" || fail "Could not remove the unpublished tag $tag."
    git tag -d "$tag" >/dev/null
  done <<<"$(stable_tags)"
}

# notes_base <previous tag or empty>: the tag the release notes start after. Before its own first tag the desktop app
# continues from the last `v*` release, which all products shared, so that its notes do not repeat the whole history.
notes_base() {
  if [[ -n "$1" || "$release_product" != desktop ]]; then
    echo "$1"
  else
    git tag --list 'v[0-9]*' --sort=-version:refname | head -n 1
  fi
}

# Keep artifact preparation tied to the release workflow environment.
require_ci() {
  [[ "${GITHUB_ACTIONS:-}" == true ]] || fail "This command runs only in GitHub Actions. Use scripts/release/release.sh without arguments."
}

# Verify that the local branch is published before dispatching the workflow.
request_release() {
  command -v gh >/dev/null 2>&1 || fail "Install GitHub CLI (brew install gh), then run gh auth login."
  [[ -z "$(git status --porcelain)" ]] || fail "Commit and push all changes before releasing."
  local repository branch sha remote_sha previous tag
  repository="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
  branch="$(gh repo view --json defaultBranchRef --jq .defaultBranchRef.name)"
  [[ "$(git branch --show-current)" == "$branch" ]] || fail "Release from the default branch: $branch."
  sha="$(git rev-parse HEAD)"
  remote_sha="$(gh api "repos/$repository/commits/$branch" --jq .sha)"
  [[ "$sha" == "$remote_sha" ]] || fail "Local HEAD must match the pushed default branch. Push or pull before releasing."
  # The workflow derives the next version from the product's latest tag and the commits since, so no version is sent. Fetch tags only to
  # preview the version and to fail early when there is nothing to release.
  git fetch --tags
  previous="$(published_tag "$repository")"
  tag="$(next_release_tag "$previous")"
  gh workflow run release.yml --repo "$repository" --ref "$branch" -f product="$release_product"
  echo "Release $tag requested from $branch."
  echo "Follow progress: https://github.com/$repository/actions/workflows/release.yml"
}

# Calculate the next release tag from the same commit history for the CLI and CI.
next_release_tag() {
  local previous="$1" base range bump version path paths=()
  base="$(notes_base "$previous")"
  range="HEAD"
  if [[ -n "$base" ]]; then
    git merge-base --is-ancestor "$base" HEAD || fail "The previous release tag is not an ancestor of HEAD."
    range="$base..HEAD"
  fi
  while IFS= read -r path; do paths+=("$path"); done < <(product_paths)
  [[ "$(git rev-list --count "$range" -- "${paths[@]}")" -gt 0 ]] || fail "There are no changes since the previous release."
  if [[ -z "$previous" ]]; then
    version="$first_version"
  else
    bump="$(git log --format=%B%x00 "$range" -- "${paths[@]}" | release_bump)"
    version="$(next_version "${previous##*-v}" "$bump")" || return
  fi
  printf '%s-v%s\n' "$release_product" "$version"
}

# The build number of the next iOS release: one more than the releases already tagged. TestFlight asks for a number that is
# unique within a version only, and every release has a new version.
next_ios_build() {
  echo "$(($(stable_tags | wc -l) + 1))"
}

# Choose the next tag from CI history, continuing from the latest release tag, before stamping any build inputs.
prepare() {
  require_ci
  local sha previous version tag
  sha="$(git rev-parse HEAD)"
  [[ -z "${EXPECTED_SHA:-}" || "$EXPECTED_SHA" == "$sha" ]] || fail "The checkout does not match the workflow source commit. Run the release again."
  drop_unpublished_tags "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}"
  previous="$(stable_tags | head -n 1)"
  tag="$(next_release_tag "$previous")"
  version="${tag##*-v}"
  mkdir -p dist
  printf 'PREVIOUS_TAG=%s\nTAG=%s\n' "$(notes_base "$previous")" "$tag" >dist/release-context.env
  # Stamp build inputs in the disposable CI checkout. Tags remain the version source of truth.
  case "$release_product" in
    desktop) stamp_version "$PWD" "$version" "${GITHUB_RUN_NUMBER:?GITHUB_RUN_NUMBER is required to prepare a release.}" ;;
    chrome) stamp_extension "$PWD" "$version" ;;
    # The iOS project takes its version and build number when testflight.sh generates it.
    ios) printf 'build=%s\n' "$(next_ios_build)" >>"${GITHUB_OUTPUT:?GITHUB_OUTPUT is required to prepare a release.}" ;;
  esac
  : "${GITHUB_OUTPUT:?GITHUB_OUTPUT is required to prepare a release.}"
  printf 'version=%s\ntag=%s\nsha=%s\n' "$version" "$tag" "$sha" >>"$GITHUB_OUTPUT"
  echo "Preparing $tag."
}

# Render the changelog from the same version boundaries chosen at preparation.
notes() {
  require_ci
  [[ -f dist/release-context.env ]] || fail "Run prepare before notes."
  local PREVIOUS_TAG TAG range path paths=()
  # shellcheck disable=SC1091
  source dist/release-context.env
  range="HEAD"
  [[ -z "$PREVIOUS_TAG" ]] || range="$PREVIOUS_TAG..HEAD"
  while IFS= read -r path; do paths+=("$path"); done < <(product_paths)
  git log --reverse --format='%H%x09%s' "$range" -- "${paths[@]}" | render_notes "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" "$TAG" "$PREVIOUS_TAG" >dist/RELEASE_NOTES.md
}

# Archive the build of the host platform. The macOS bundle is notarized first and keeps its resource forks; the other platforms ship
# the release executable inside a folder named after the product.
package() {
  local tag="${RELEASE_TAG:-}" platform archive stage executable
  require_tag "$tag"
  # The extension is its folder; it is the same on every system.
  if [[ "$release_product" == chrome ]]; then
    mkdir -p dist
    archive="$PWD/dist/$product_name-$tag.zip"
    rm -f "$archive"
    (cd "apps/$product_slug-chrome" && zip -q -r -X "$archive" . -x README.md '.*') || fail "Could not archive the extension."
    return
  fi
  [[ "$release_product" == desktop ]] || fail "The $release_product app is not packaged here."
  platform="$(host_platform)"
  archive="$(asset_name "$tag" "$platform")"
  case "$platform" in
    macos-*)
      [[ -x "dist/$product_name.app/Contents/MacOS/$product_name" ]] || fail "Build and notarize the macOS application first."
      ditto -c -k --sequesterRsrc --keepParent "dist/$product_name.app" "dist/$archive"
      ;;
    linux-*)
      executable="target/release/ws-desktop"
      [[ -x "$executable" ]] || fail "Build the release executable first: cargo build --locked --release -p ws-desktop."
      stage="dist/stage"
      rm -rf "$stage"
      mkdir -p "$stage/$product_name"
      cp "$executable" "$stage/$product_name/$product_name"
      bash scripts/build/licenses.sh "$stage/$product_name/Licenses"
      tar -czf "dist/$archive" -C "$stage" "$product_name"
      rm -rf "$stage"
      ;;
    windows-*)
      executable="target/release/ws-desktop.exe"
      [[ -f "$executable" ]] || fail "Build the release executable first: cargo build --locked --release -p ws-desktop."
      command -v 7z >/dev/null 2>&1 || fail "7z is required to create the Windows archive."
      stage="dist/stage"
      rm -rf "$stage"
      mkdir -p "$stage/$product_name"
      cp "$executable" "$stage/$product_name/$product_name.exe"
      bash scripts/build/licenses.sh "$stage/$product_name/Licenses"
      # Zip from inside the stage so the archive holds the product folder, not the build paths.
      (cd "$stage" && 7z a -tzip "../$archive" "$product_name" >/dev/null)
      rm -rf "$stage"
      ;;
  esac
  sha256_of "dist/$archive" >"dist/$archive.sha256"
}

# Validate the release asset matrix and generate its checksum manifest.
finalize() {
  finalize_assets dist "${RELEASE_TAG:-}"
}

# Dispatch the selected release operation for CLI and workflow callers.
main() {
  cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
  [[ $# -le 1 ]] || fail "$usage"
  case "${1:-}" in
    "") request_release ;;
    desktop | ios | chrome)
      release_product="$1"
      request_release
      ;;
    retry) retry ;;
    watch) watch ;;
    priority) priority ;;
    gate) gate ;;
    prepare) prepare ;;
    reserve) reserve ;;
    notes) notes ;;
    package) package ;;
    finalize) finalize ;;
    sbom) sbom ;;
    sign) sign ;;
    publish) publish ;;
    *) fail "$usage" ;;
  esac
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
