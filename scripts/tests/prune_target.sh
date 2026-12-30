#!/bin/bash
# Pruning of old build output: the newest copies of each unit stay, the older ones go.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
target="$work/target"

# A build folder of a package with a fingerprint of the given kind, last invoked at the given time (touch -t format).
unit() {
  local package="$1" hash="$2" kind="$3" time="$4"
  mkdir -p "$target/debug/build/$package/$hash/fingerprint" "$target/debug/build/$package/$hash/out"
  echo x >"$target/debug/build/$package/$hash/out/object.o"
  : >"$target/debug/build/$package/$hash/fingerprint/$kind"
  touch -t "$time" "$target/debug/build/$package/$hash/fingerprint/invoked.timestamp"
  touch -t "$time" "$target/debug/build/$package/$hash" "$target/debug/build/$package/$hash/out"
}

# An incremental cache folder of a crate, changed at the given time.
cache() {
  mkdir -p "$target/debug/incremental/$1"
  touch -t "$2" "$target/debug/incremental/$1"
}

unit ui aaa dep-lib-ui 202601010000
unit ui bbb dep-lib-ui 202601020000
unit ui ccc dep-lib-ui 202601030000
unit ui ddd dep-lib-ui 202601040000
# Another kind of the same package is counted apart, so a test build is not pushed out by library builds.
unit ui eee dep-test-lib-ui 202601010000
unit app fff dep-lib-app 202601010000
cache ui-1 202601010000
cache ui-2 202601020000
cache ui-3 202601030000
cache app-1 202601010000

output="$(bash scripts/build/prune-target.sh "$target" 2)"

assert_contains "Pruned 3 old build folder(s)" "$output" "the two oldest library builds and the oldest cache are counted"
assert_eq "no" "$([[ -d $target/debug/build/ui/aaa ]] && echo yes || echo no)" "the oldest build is removed"
assert_eq "no" "$([[ -d $target/debug/build/ui/bbb ]] && echo yes || echo no)" "the second oldest build is removed"
assert_eq "yes" "$([[ -d $target/debug/build/ui/ccc && -d $target/debug/build/ui/ddd ]] && echo yes || echo no)" "the newest two builds stay"
assert_eq "yes" "$([[ -d $target/debug/build/ui/eee && -d $target/debug/build/app/fff ]] && echo yes || echo no)" "other kinds and packages stay"
assert_eq "no" "$([[ -d $target/debug/incremental/ui-1 ]] && echo yes || echo no)" "the oldest incremental cache is removed"
assert_eq "yes" "$([[ -d $target/debug/incremental/ui-2 && -d $target/debug/incremental/ui-3 && -d $target/debug/incremental/app-1 ]] && echo yes || echo no)" "the newest caches stay"

# A recent build folder is kept even beyond the newest copies: other feature sets (build, test, check) are in regular use.
now="$(date +%Y%m%d%H%M)"
unit gpui r1 dep-lib-gpui "$now"
unit gpui r2 dep-lib-gpui "$now"
unit gpui r3 dep-lib-gpui "$now"
output="$(bash scripts/build/prune-target.sh "$target" 2)"
assert_eq "yes" "$([[ -d $target/debug/build/gpui/r1 && -d $target/debug/build/gpui/r2 && -d $target/debug/build/gpui/r3 ]] && echo yes || echo no)" "young builds beyond the newest two stay"
# A cache changed a moment ago may belong to a build that is running, so it stays beyond the count too.
now="$(date +%Y%m%d%H%M)"
cache web-1 "$now"
cache web-2 "$now"
cache web-3 "$now"
bash scripts/build/prune-target.sh "$target" 2 >/dev/null
assert_eq "yes" "$([[ -d $target/debug/incremental/web-1 && -d $target/debug/incremental/web-2 && -d $target/debug/incremental/web-3 ]] && echo yes || echo no)" "a cache in use is not removed"

# The budget takes precedence over the age limit for idle excess builds only.
unit gpui idle dep-lib-gpui 202601010000
unit gpui hot dep-lib-gpui "$now"
output="$(bash scripts/build/prune-target.sh "$target" 2 9999 0)"
assert_contains "Pruned 1 old build folder(s)" "$output" "disk pressure removes the idle copy inside the age window"
assert_eq "no" "$([[ -d $target/debug/build/gpui/idle ]] && echo yes || echo no)" "idle output is removed above the budget"
assert_eq "yes" "$([[ -d $target/debug/build/gpui/r1 && -d $target/debug/build/gpui/r2 && -d $target/debug/build/gpui/r3 && -d $target/debug/build/gpui/hot ]] && echo yes || echo no)" "recent output stays above the budget"

unit gpui locked dep-lib-gpui 202601010000
# Cargo locks with flock, which Linux offers as `flock` and macOS as `lockf`.
if command -v flock >/dev/null; then hold=(flock); else hold=(lockf -k); fi
output="$("${hold[@]}" "$target/debug/.cargo-build-lock" \
  bash scripts/build/prune-target.sh "$target" 2 9999 0)"
assert_contains "Skipped busy Cargo profile" "$output" "cleanup skips an active build"
assert_eq "yes" "$([[ -d $target/debug/build/gpui/locked ]] && echo yes || echo no)" "locked build output stays"
assert_fails "refuses a keep below one" bash scripts/build/prune-target.sh "$target" 0

finish
