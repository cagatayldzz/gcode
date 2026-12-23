#!/bin/bash
# The warnings of a run's logs become issues, each distinct one once.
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

assert_contains "bash scripts/release/report-warnings.sh" "$(sed -n '/^  report:$/,$p' .github/workflows/release.yml)" \
  "a release reports its warnings"
assert_contains "needs: publish" "$(sed -n '/^  report:$/,$p' .github/workflows/release.yml)" "only a published release is reported"

finish
