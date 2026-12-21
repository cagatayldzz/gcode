#!/bin/bash
# Usage: scripts/build/prune-target.sh [target-dir] [keep] [max-age-days]
#
# Cargo never removes the build output of an earlier configuration, so `target` only grows: every change of a flag, feature set
# or compiler leaves a full copy of the crate's objects behind. This keeps the newest `keep` (default 2) copies of each unit and
# removes the older ones:
#   <profile>/build/<package>/<hash>   one folder per build of a package, kept per package and kind (lib, test, bin…)
#   <profile>/incremental/<crate>-<id> the incremental cache, kept per crate
# Removing a copy that is still needed only costs a rebuild of that crate, and a build script's copy is needed by every crate that
# depends on it: `build`, `test` and `check` each use a different set of features, so more than `keep` copies are in regular use, and
# pruning one made the next development build rebuild the whole GPUI dependency tree. So a build folder is also kept while it is
# younger than `max_age_days` (default 14, the third argument); only the incremental caches, which nothing else depends on, are
# pruned by count alone, except that one changed within the last hour always stays: the development app runs this script while
# cargo may be building, and removing the cache a compiler is writing to fails that build.

set -euo pipefail

target="${1:-$(cd "$(dirname "$0")/../.." && pwd)/target}"
keep="${2:-2}"
max_age_days="${3:-14}"
[[ -d "$target" ]] || exit 0
[[ "$keep" =~ ^[0-9]+$ && "$keep" -ge 1 ]] || { echo "keep must be a number of at least 1" >&2; exit 1; }

# The modification time of a path in seconds, on Linux and on macOS. GNU `stat -c` goes first: on Linux `stat -f` is accepted too
# (it describes the file system and exits successfully), so trying it first would return the wrong text there.
mtime() {
  stat -c %Y "$1" 2>/dev/null || stat -f %m "$1"
}

# Reads "group<TAB>time<TAB>path" lines and prints the paths that are not among the newest `keep` of their group and are older
# than the first argument in days (0: no age limit).
stale_paths() {
  local min_age_days="${1:-0}"
  sort -t "$(printf '\t')" -k1,1 -k2,2nr | awk -F '\t' -v keep="$keep" -v cutoff="$(($(date +%s) - min_age_days * 86400))" '
    $1 != group { group = $1; seen = 0 }
    { seen++; if (seen > keep && $2 <= cutoff) print $3 }'
}

# Removes the folders named on standard input and prints the size of each in KB, so the total can be added up at the end (the
# removals run in a pipeline, where a counter would be lost).
remove_all() {
  local path
  while IFS= read -r path; do
    [[ -n "$path" && -d "$path" ]] || continue
    du -sk "$path" | cut -f1
    rm -rf "$path"
  done
}

# Passes on the folders named on standard input that have not changed for an hour. The time is read just before the removal, not
# when the folders were listed, because listing a large target takes a while.
idle_paths() {
  local path
  while IFS= read -r path; do
    [[ -n "$path" && -d "$path" ]] || continue
    (($(mtime "$path") <= $(date +%s) - 3600)) && printf '%s\n' "$path"
  done
  return 0
}

# Every folder that holds `build` and `incremental` is a profile: target/debug, target/release, target/<triple>/debug…
while IFS= read -r build_dir; do
  profile="$(dirname "$build_dir")"

  # Builds of a package: the group is the package and the kind of unit named by its fingerprint file.
  while IFS= read -r unit; do
    stamp="$unit/fingerprint/invoked.timestamp"
    [[ -f "$stamp" ]] || continue
    kind="$(ls "$unit/fingerprint" | grep '^dep-' | head -1 || true)"
    printf '%s\t%s\t%s\n' "$(basename "$(dirname "$unit")")/$kind" "$(mtime "$stamp")" "$unit"
  done < <(find "$build_dir" -mindepth 2 -maxdepth 2 -type d) | stale_paths "$max_age_days" | remove_all

  # Incremental caches: the group is the crate name before the last dash.
  if [[ -d "$profile/incremental" ]]; then
    while IFS= read -r cache; do
      name="$(basename "$cache")"
      printf '%s\t%s\t%s\n' "${name%-*}" "$(mtime "$cache")" "$cache"
    done < <(find "$profile/incremental" -mindepth 1 -maxdepth 1 -type d) | stale_paths | idle_paths | remove_all
  fi
done < <(find "$target" -maxdepth 3 -type d -name build -exec test -d '{}/../incremental' \; -print) |
  awk '{ count++; kb += $1 } END { printf "Pruned %d old build folder(s), freed %d MB.\n", count, kb / 1024 }'
