#!/bin/bash
# The warnings and slow tests of a run's logs become issues, each distinct one once.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/report-warnings.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The same compiler warning on two platforms, a count line and an annotation of GitHub.
collect_warnings "$work" <<'LOG'
@@job Build / Windows
2026-01-01T10:00:00.0000000Z warning: constant `CANVAS` is never used
2026-01-01T10:00:00.0000000Z   --> crates\ui\src\browser.rs:38:7
2026-01-01T10:00:00.0000000Z    |
2026-01-01T10:00:00.0000000Z 38 | const CANVAS: &str = "";
2026-01-01T10:00:00.0000000Z    = note: on by default
2026-01-01T10:00:00.0000000Z 
2026-01-01T10:00:00.0000000Z warning: `ws-ui` (lib) generated 1 warning
@@job Build / Linux
2026-01-01T10:00:00.0000000Z warning: constant `CANVAS` is never used
2026-01-01T10:00:00.0000000Z   --> crates/ui/src/browser.rs:40:7
2026-01-01T10:00:00.0000000Z    Compiling ws-app
2026-01-01T10:00:00.0000000Z ##[warning]An action is deprecated.
LOG

assert_eq 'Build warning: constant `CANVAS` is never used (crates/ui/src/browser.rs)' "$(cat "$work/1.title")" "the title names the file"
assert_eq $'- Build / Windows\n- Build / Linux' "$(cat "$work/1.jobs")" "one warning lists every job"
assert_contains "38 | const CANVAS" "$(cat "$work/1.text")" "the quoted source is kept"
assert_eq "Build warning: An action is deprecated." "$(cat "$work/2.title")" "annotations are warnings too"
assert_eq "no" "$([[ -f "$work/3.title" ]] && echo yes || echo no)" "count lines are not warnings"

# A test reported as slow is filed with the file it is in; one name in two files is two issues.
mkdir "$work/slow"
collect_warnings "$work/slow" <<'LOG'
@@job Tests / macOS
2026-01-01T10:00:00.0000000Z      Running tests/retention.rs (target/debug/deps/retention-0)
2026-01-01T10:00:00.0000000Z test closing_releases has been running for over 60 seconds
2026-01-01T10:00:00.0000000Z test closing_releases ... ok
@@job Tests / Windows
2026-01-01T10:00:00.0000000Z      Running tests\retention.rs (target\debug\deps\retention-0.exe)
2026-01-01T10:00:00.0000000Z test closing_releases has been running for over 60 seconds
2026-01-01T10:00:00.0000000Z      Running tests/other.rs (target/debug/deps/other-0)
2026-01-01T10:00:00.0000000Z test closing_releases has been running for over 60 seconds
LOG
assert_eq "Slow test: closing_releases (tests/retention.rs)" "$(cat "$work/slow/1.title")" "a slow test is reported with its file"
assert_eq $'- Tests / macOS\n- Tests / Windows' "$(cat "$work/slow/1.jobs")" "a slow test lists every job"
assert_eq "Slow test: closing_releases (tests/other.rs)" "$(cat "$work/slow/2.title")" "tests of one name in two files are apart"

# Stand in for GitHub: the first warning already has an issue.
gh() {
  case "$1 $2" in
    "label create") ;;
    "issue list") cat "$work/1.title" ;;
    "issue create") echo "$6" >>"$work/created" ;;
    *) echo "unexpected gh $*" >&2; return 1 ;;
  esac
}

open_issues owner/repository 1 "$work" "" >/dev/null
assert_eq "Build warning: An action is deprecated." "$(cat "$work/created")" "only warnings without an issue are opened"

# Stand in again, for closing: issue 1 is still in the logs, 2 is gone, 3 lists a job that did not pass, 4 was written by hand and
# 5 was reported by a later run.
found() { printf 'Found in the logs of https://github.com/owner/repository/actions/runs/%s\n\nJobs:\n%s\n\n```text\n- no job\n```\n' "$@"; }
gh() {
  case "$1 $2 ${7:-}" in
    api*) printf 'Build / Linux\nBuild / Windows\n' ;;
    "issue list "*) printf '1\n2\n3\n4\n5\n' ;;
    "issue view title") if [[ "$3" == 1 ]]; then cat "$work/1.title"; else echo "Build warning: gone $3"; fi ;;
    "issue view body")
      case "$3" in
        2) found 10 $'- Build / Linux\n- Build / Windows' ;;
        3) found 10 $'- Build / Linux\n- Tests / macOS' ;;
        4) echo "Seen on my machine." ;;
        5) found 30 '- Build / Linux' ;;
      esac ;;
    "issue close "*) echo "$3" >>"$work/closed" ;;
    *) echo "unexpected gh $*" >&2; return 1 ;;
  esac
}

close_fixed owner/repository 20 "$work" "" >/dev/null
assert_eq "2" "$(cat "$work/closed")" "only a warning that its jobs no longer print is closed"

for product in desktop:publish ios:publish-ios; do
  report="$(sed -n '/^  report:$/,$p' ".github/workflows/release-${product%:*}.yml")"
  assert_contains "bash scripts/release/report-warnings.sh" "$report" "a ${product%:*} release reports its warnings"
  assert_contains "needs: ${product#*:}" "$report" "only a published ${product%:*} release is reported"
done

finish
