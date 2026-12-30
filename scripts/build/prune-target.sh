#!/bin/bash
# Usage: scripts/build/prune-target.sh [target-dir] [keep] [max-age-days] [build-budget-kib]
# Prunes excess Cargo build units and incremental caches under a target folder.
set -euo pipefail

# Cargo's output is plain ASCII, and a fixed locale makes sorting the same on every system.
export LC_ALL=C

script="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
# Anything touched within the last hour may belong to a build that is running.
hour=3600
# The exit status of the lock commands when another process holds the lock.
busy=75

# GNU and BSD stat name the modification time and the file differently.
if stat -c %Y . >/dev/null 2>&1; then
  stat_format=(-c '%Y %n')
else
  stat_format=(-f '%m %N')
fi

# The command that holds a file lock of the kind Cargo takes, or exits with $busy without waiting.
if command -v flock >/dev/null; then
  lock=(flock -n -E "$busy")
else
  lock=(lockf -k -s -t 0)
fi

# Reads "group<TAB>mtime<TAB>path" lines and prints "mtime<TAB>path" of all but the newest $keep of each group that have been idle
# for an hour, oldest first.
excess() {
  sort -t $'\t' -k1,1 -k2,2nr -k3,3r |
    awk -F '\t' -v keep="$keep" -v limit="$((now - hour))" '++seen[$1] > keep && $2 <= limit { print $2 "\t" $3 }' |
    sort -t $'\t' -k1,1n -k2,2
}

# Prints "group<TAB>mtime<TAB>path" for the build units in the current folder, laid out as ./package/hash.
build_units() {
  find . -mindepth 2 -maxdepth 4 -exec stat "${stat_format[@]}" {} + | awk '
    {
      time = $1 + 0
      path = substr($0, index($0, " ") + 1)
      depth = split(path, part, "/")
      unit = "./" part[2] "/" part[3]
      output = depth == 4 && part[4] == "out"
      stamp = depth == 5 && part[4] == "fingerprint" && part[5] == "invoked.timestamp"
      # A unit with output but no stamp is unfinished and still counts.
      if (output || stamp) valid[unit] = 1
      # The newest of these times protects a unit that is in use.
      if ((depth == 3 || output || stamp) && time > used[unit]) used[unit] = time
      # Each kind of build of a package is counted apart.
      if (depth == 5 && part[4] == "fingerprint" && part[5] ~ /^dep-/ && (!(unit in kind) || part[5] < kind[unit])) kind[unit] = part[5]
    }
    END {
      for (unit in valid) {
        split(unit, part, "/")
        printf "%s/%s\t%d\t%s\n", part[2], kind[unit], used[unit], unit
      }
    }'
}

# Prints "group<TAB>mtime<TAB>path" for the incremental caches in the current folder, grouped by crate name.
incremental_caches() {
  find . -mindepth 1 -maxdepth 1 -type d -exec stat "${stat_format[@]}" {} + | awk '
    {
      path = substr($0, index($0, " ") + 1)
      group = path
      sub(/-[^-]*$/, "", group)
      printf "%s\t%d\t%s\n", group, $1, path
    }'
}

# Removes the "size<TAB>path" entries read from stdin and adds them to the totals.
remove() {
  local size path
  while IFS=$'\t' read -r size path; do
    [[ -n "$path" ]] || continue
    rm -rf -- "$path"
    count=$((count + 1))
    freed=$((freed + size))
  done
}

# Prunes one profile while its locks are held, and prints the number of removed folders and their KiB.
prune_profile() {
  local profile="$1" candidates sizes doomed
  count=0
  freed=0

  cd "$profile/build"
  candidates="$(build_units | excess)"
  # Measuring is slow, so it happens only when something may be removed.
  if [[ -n "$candidates" ]]; then
    sizes="$(du -k -d 2 .)"
    # Excess copies older than the age limit go; younger ones go too, oldest first, while the folder is above its budget.
    doomed="$(awk -F '\t' -v young="$((now - max_age))" -v budget="$budget" '
      NR == FNR { size[$2] = $1; next }
      FNR == 1 { remaining = size["."] }
      $1 > young && remaining <= budget { exit }
      { remaining -= size[$2]; print size[$2] "\t" $2 }
    ' <(printf '%s\n' "$sizes") <(printf '%s\n' "$candidates"))"
    remove <<<"$doomed"
  fi

  if [[ -d "$profile/incremental" && ! -L "$profile/incremental" ]]; then
    cd "$profile/incremental"
    candidates="$(incremental_caches | excess)"
    if [[ -n "$candidates" ]]; then
      sizes="$(du -k -d 1 .)"
      doomed="$(awk -F '\t' '
        NR == FNR { size[$2] = $1; next }
        { print size[$2] "\t" $2 }
      ' <(printf '%s\n' "$sizes") <(printf '%s\n' "$candidates"))"
      remove <<<"$doomed"
    fi
  fi

  echo "$count $freed"
}

# The script calls itself this way once it holds the locks of a profile.
if [[ "${1:-}" == --locked-profile ]]; then
  keep="$3" max_age="$4" budget="$5" now="$6"
  prune_profile "$2"
  exit
fi

root="$(cd "$(dirname "$0")/../.." && pwd)"
target="${1:-$root/target}"
keep="${2:-2}"
days="${3:-14}"
budget="${4:-$((40 * 1024 * 1024))}"
if ! [[ "$keep" =~ ^[0-9]+$ && "$days" =~ ^[0-9]+$ && "$budget" =~ ^[0-9]+$ ]] || ((10#$keep < 1)); then
  echo "keep must be positive and max-age-days and build-budget-kib must be nonnegative" >&2
  exit 2
fi
[[ -d "$target" ]] || exit 0
target="$(cd "$target" && pwd -P)"
max_age=$((10#$days * 24 * hour))
now="$(date +%s)"

# Cargo puts cross-compiled profiles one folder deeper than native profiles.
profiles=()
for directory in "$target"/*/; do
  directory="${directory%/}"
  [[ -d "$directory" && ! -L "$directory" ]] || continue
  if [[ -d "$directory/build" ]]; then
    profiles+=("$directory")
  else
    for nested in "$directory"/*/; do
      nested="${nested%/}"
      [[ -d "$nested" && ! -L "$nested" ]] && profiles+=("$nested")
    done
  fi
done

total=0
total_kib=0
for profile in ${profiles[@]+"${profiles[@]}"}; do
  [[ -d "$profile/build" && ! -L "$profile/build" ]] || continue
  # Holding both of Cargo's locks skips active builds and keeps new ones from racing with the cleanup.
  status=0
  result="$("${lock[@]}" "$profile/.cargo-lock" "${lock[@]}" "$profile/.cargo-build-lock" \
    bash "$script" --locked-profile "$profile" "$((10#$keep))" "$max_age" "$budget" "$now")" || status=$?
  if ((status == busy)); then
    echo "Skipped busy Cargo profile: $profile"
    continue
  elif ((status != 0)); then
    exit "$status"
  fi
  read -r removed kib <<<"$result"
  total=$((total + removed))
  total_kib=$((total_kib + kib))
done

echo "Pruned $total old build folder(s), freed $((total_kib / 1024)) MiB."
