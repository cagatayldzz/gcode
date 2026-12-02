#!/bin/bash
# Usage:
#   scripts/release.sh            request a release: dispatches the Release workflow for the default branch
#   scripts/release.sh prepare    (CI) choose the next version from commits and stamp the build inputs
#   scripts/release.sh notes      (CI) write dist/RELEASE_NOTES.md from commit titles
#   scripts/release.sh package    (CI) archive the build of the host platform as dist/<name>-<tag>-<platform>.<zip|tar.gz>
#   scripts/release.sh finalize   (CI) check the assets and write checksums and dist/install.sh
#
# The version follows Conventional Commits: a breaking change is major, `feat` is minor, anything else is patch.
# The script can be sourced (the tests do) without running anything.

set -euo pipefail

usage="Usage: scripts/release.sh [prepare|notes|package|finalize]"
# One archive per platform: <platform>.<extension>. Each is built by one entry of the release workflow's matrix.
release_targets=("macos-arm64.zip" "linux-x86_64.tar.gz" "linux-aarch64.tar.gz" "windows-x86_64.zip")
# The product's name, from product.toml.
product_name="$("$(dirname "${BASH_SOURCE[0]}")/product.sh" name)"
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
  [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release tag."
  for suffix in "${release_targets[@]}"; do
    echo "$product_name-$tag-$suffix"
  done
}

# asset_name <tag> <platform>: the archive name of one platform.
asset_name() {
  local tag="$1" platform="$2" suffix
  [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release tag."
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

  local plist="$root/apps/gcode-desktop/macos/Info.plist"
  sed -E -i.bak \
    -e "s#(<key>CFBundleShortVersionString</key><string>)[^<]+#\1$version#" \
    -e "s#(<key>CFBundleVersion</key><string>)[^<]+#\1$build#" "$plist"
  rm -f "$root/package.json.bak" "$plist.bak"
}

# finalize_assets <directory> <tag>: check the archives, then write the shared checksum manifest.
finalize_assets() {
  local directory="$1" tag="$2" names name expected found
  names="$(artifact_names "$tag")"
  found="$(cd "$directory" && ls -1 | grep -E '\.(zip|tar\.gz|dmg)$' | sort || true)"
  expected="$(printf '%s\n' "$names" | sort)"
  [[ "$found" == "$expected" ]] || fail "Release assets do not match the required platform matrix."
  : >"$directory/SHA256SUMS.txt"
  while IFS= read -r name; do
    [[ -s "$directory/$name" ]] || fail "Empty release asset: $name"
    printf '%s  %s\n' "$(sha256_of "$directory/$name")" "$name" >>"$directory/SHA256SUMS.txt"
  done <<<"$names"
}

# Commands.

# Order the stable release tags newest first while excluding prereleases.
stable_tags() {
  git tag --list 'v*' --sort=-version:refname | grep -E '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' || true
}

# Keep artifact preparation tied to the release workflow environment.
require_ci() {
  [[ "${GITHUB_ACTIONS:-}" == true ]] || fail "This command runs only in GitHub Actions. Use scripts/release.sh without arguments."
}

# Verify that the local branch is published before dispatching the workflow.
request_release() {
  command -v gh >/dev/null 2>&1 || fail "Install GitHub CLI (brew install gh), then run gh auth login."
  [[ -z "$(git status --porcelain)" ]] || fail "Commit and push all changes before releasing."
  local repository branch sha remote_sha
  repository="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
  branch="$(gh repo view --json defaultBranchRef --jq .defaultBranchRef.name)"
  [[ "$(git branch --show-current)" == "$branch" ]] || fail "Release from the default branch: $branch."
  sha="$(git rev-parse HEAD)"
  remote_sha="$(gh api "repos/$repository/commits/$branch" --jq .sha)"
  [[ "$sha" == "$remote_sha" ]] || fail "Local HEAD must match the pushed default branch. Push or pull before releasing."
  gh workflow run release.yml --repo "$repository" --ref "$branch"
  echo "Release requested from $branch. The version increment is automatic."
  echo "Follow progress: https://github.com/$repository/actions/workflows/release.yml"
}

# Calculate the release version and save the stamped inputs for later CI jobs.
prepare() {
  require_ci
  local sha previous range current bump version tag count
  sha="$(git rev-parse HEAD)"
  [[ -z "${EXPECTED_SHA:-}" || "$EXPECTED_SHA" == "$sha" ]] || fail "The checkout does not match the workflow source commit. Run the release again."
  previous="$(stable_tags | head -n 1)"
  range="HEAD"
  if [[ -n "$previous" ]]; then
    git merge-base --is-ancestor "$previous" HEAD || fail "The previous release tag is not an ancestor of HEAD."
    range="$previous..HEAD"
  fi
  count="$(git rev-list --count "$range")"
  [[ "$count" -gt 0 ]] || fail "There are no changes since the previous release."
  current="${previous#v}"
  [[ -n "$current" ]] || current="$(sed -n 's/^  "version": "\(.*\)",\{0,1\}$/\1/p' package.json | head -n 1)"
  bump="$(git log --format=%B%x00 "$range" | release_bump)"
  version="$(next_version "$current" "$bump")"
  tag="v$version"
  mkdir -p dist
  printf 'PREVIOUS_TAG=%s\nTAG=%s\n' "$previous" "$tag" >dist/release-context.env
  # Stamp build inputs in the disposable CI checkout. Tags remain the version source of truth.
  stamp_version "$PWD" "$version" "${GITHUB_RUN_NUMBER:?GITHUB_RUN_NUMBER is required to prepare a release.}"
  : "${GITHUB_OUTPUT:?GITHUB_OUTPUT is required to prepare a release.}"
  printf 'version=%s\ntag=%s\nsha=%s\n' "$version" "$tag" "$sha" >>"$GITHUB_OUTPUT"
  echo "Preparing $tag ($bump) from $count commits."
}

# Render the changelog from the same version boundaries chosen at preparation.
notes() {
  require_ci
  [[ -f dist/release-context.env ]] || fail "Run prepare before notes."
  local PREVIOUS_TAG TAG range
  # shellcheck disable=SC1091
  source dist/release-context.env
  range="HEAD"
  [[ -z "$PREVIOUS_TAG" ]] || range="$PREVIOUS_TAG..HEAD"
  git log --reverse --format='%H%x09%s' "$range" | render_notes "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}" "$TAG" "$PREVIOUS_TAG" >dist/RELEASE_NOTES.md
}

# Archive the build of the host platform. The macOS bundle is notarized first and keeps its resource forks; the other platforms ship
# the release executable inside a folder named after the product.
package() {
  local tag="${RELEASE_TAG:-}" platform archive stage executable
  artifact_names "$tag" >/dev/null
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
      # Zip from inside the stage so the archive holds the product folder, not the build paths.
      (cd "$stage" && 7z a -tzip "../$archive" "$product_name" >/dev/null)
      rm -rf "$stage"
      ;;
  esac
}

# Prefix the installer template with the verified release and bundle identifiers.
write_installer() {
  local directory="$1" tag="$2" repository="$3" archive bundle_id
  [[ "$repository" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] || fail "Invalid release repository."
  archive="$(asset_name "$tag" macos-arm64)"
  bundle_id="$(scripts/product.sh bundle_id)"
  {
    printf '#!/bin/bash\nset -euo pipefail\n'
    printf 'product_name=%q\nbundle_id=%q\narchive=%q\nrelease_url=%q\n' \
      "$product_name" "$bundle_id" "$archive" "https://github.com/$repository/releases/download/$tag"
    cat scripts/install-release.sh
  } >"$directory/install.sh"
  chmod +x "$directory/install.sh"
}

# Validate the release asset matrix before generating the installer.
finalize() {
  finalize_assets dist "${RELEASE_TAG:-}"
  write_installer dist "$RELEASE_TAG" "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is required}"
}

# Dispatch the selected release operation for CLI and workflow callers.
main() {
  cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  [[ $# -le 1 ]] || fail "$usage"
  case "${1:-}" in
    "") request_release ;;
    prepare) prepare ;;
    notes) notes ;;
    package) package ;;
    finalize) finalize ;;
    *) fail "$usage" ;;
  esac
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
