#!/bin/bash
# Usage:
#   scripts/release/report-warnings.sh [--dry-run] [run-id]
#
# Reads the job logs of a run and opens one issue, labelled `log`, for every distinct warning in them. A test that Cargo reports as
# running for over 60 seconds counts as one. The desktop and iOS release workflows run it after a successful publication; by hand it takes the id of any run (the number in the run's address). `--dry-run` only prints what
# would be opened or closed. A warning that already has an open issue, or one closed as "not planned", is not opened again. An open
# issue is closed as completed once a later run no longer prints its warning in any of the jobs the issue lists.
# The script can be sourced (the tests do) without running anything.

set -euo pipefail

usage="Usage: scripts/release/report-warnings.sh [--dry-run] [run-id]"
log_label="log"
# The most issues one run may open, so that a broken toolchain cannot flood the tracker.
max_issues=20

# Report invalid inputs to the caller.
fail() {
  echo "$1" >&2
  exit 1
}

# collect_warnings <directory>: read job logs on stdin, each introduced by an "@@job <name>" line, and write <n>.title, <n>.text and
# <n>.jobs below the directory for every distinct warning.
collect_warnings() {
  # Colours and carriage returns go first, so that the patterns below see plain lines.
  sed -e $'s/\x1b\\[[0-9;]*m//g' -e $'s/\r$//' | awk -v out="$1" '
    # File the warning collected so far under its title. The title leaves out the line number, so that moved code stays one issue.
    function flush(    title, n) {
      if (message == "") return
      title = kind ": " message (file == "" ? "" : " (" file ")")
      title = substr(title, 1, 250)
      if (!(title in seen)) {
        seen[title] = n = ++count
        print title > (out "/" n ".title")
        printf "%s", text > (out "/" n ".text")
        close(out "/" n ".title")
        close(out "/" n ".text")
      }
      n = seen[title]
      # A job is listed once, however often it repeats the warning.
      if (!((n, job) in listed)) {
        listed[n, job] = 1
        print "- " job >> (out "/" n ".jobs")
        close(out "/" n ".jobs")
      }
      message = ""
    }
    /^@@job / { flush(); job = substr($0, 7); suite = ""; next }
    {
      # Drop the byte order mark and the time GitHub puts in front of every line.
      sub(/^\357\273\277/, "")
      sub(/^[0-9][0-9-]*T[0-9:.]*Z /, "")
    }
    # The file of the tests that run from here on, which tells tests of the same name apart.
    /^ +Running / {
      flush()
      suite = $2 == "unittests" ? $3 : $2
      gsub(/\\/, "/", suite)
      next
    }
    # The test runner names a test that takes long; the line stands alone.
    /^test .+ has been running for over [0-9]+ seconds$/ {
      flush()
      kind = "Slow test"
      message = $0
      sub(/^test /, "", message)
      sub(/ has been running for over [0-9]+ seconds$/, "", message)
      file = suite
      text = $0 "\n"
      flush()
      next
    }
    /^(warning(\[[^]]*\])?: |##\[warning\])/ {
      flush()
      # Cargo counting the warnings it has just printed is not a warning of its own.
      if ($0 ~ /generated [0-9]+ warnings?/ || $0 ~ /warnings? emitted$/) next
      kind = "Build warning"
      message = $0
      sub(/^(warning(\[[^]]*\])?: |##\[warning\])/, "", message)
      file = ""
      text = $0 "\n"
      next
    }
    # The lines of a compiler diagnostic: its location, the quoted source and the notes below it.
    message != "" && /^ *(-->|:::|\||=|\.\.\.|[0-9]+ +\||(note|help):)/ {
      if (file == "" && $1 == "-->") {
        file = $2
        # Windows writes its paths with backslashes; the same warning has to read the same on every platform.
        gsub(/\\/, "/", file)
        sub(/:[0-9]+:[0-9]+$/, "", file)
      }
      text = text $0 "\n"
      next
    }
    { flush() }
    END { flush() }'
}

# fetch_logs <repository> <run-id>: the logs of every finished job of the run, in the form `collect_warnings` reads.
fetch_logs() {
  local repository="$1" run="$2" jobs id name
  jobs="$(gh api "repos/$repository/actions/runs/$run/jobs?per_page=100" \
    --jq '.jobs[] | select(.status == "completed" and .conclusion != "skipped") | "\(.id) \(.name)"')" ||
    fail "Could not read the jobs of run $run."
  # A newer gh holds back coloured output unless told otherwise; an older one, as on some runners, does not know the flag.
  local raw=()
  [[ "$(gh api --help)" != *--allow-escape-sequences* ]] || raw=(--allow-escape-sequences)
  while read -r id name; do
    [[ -n "$id" ]] || continue
    printf '@@job %s\n' "$name"
    gh api ${raw[@]+"${raw[@]}"} "repos/$repository/actions/jobs/$id/logs" </dev/null || fail "Could not read the log of $name."
  done <<<"$jobs"
}

# open_issues <repository> <run-id> <directory> <dry-run or empty>: open an issue for every collected warning that has none yet.
open_issues() {
  local repository="$1" run="$2" directory="$3" dry="$4" known="" title body n=1 opened=0
  if [[ -z "$dry" ]]; then
    gh label create "$log_label" --repo "$repository" --color FBCA04 --description "Warnings found in build logs" --force >/dev/null ||
      fail "Could not create the $log_label label."
  fi
  # Open issues and those closed as not planned stay as they are; a fixed warning that comes back is reported anew.
  known="$(gh issue list --repo "$repository" --label "$log_label" --state all --limit 1000 --json title,state,stateReason \
    --jq '.[] | select(.state == "OPEN" or .stateReason == "NOT_PLANNED") | .title')" || fail "Could not read the existing issues."
  while [[ -f "$directory/$n.title" ]]; do
    title="$(cat "$directory/$n.title")"
    if ! grep -Fxq -- "$title" <<<"$known"; then
      if [[ "$opened" -ge "$max_issues" ]]; then
        echo "Stopped after $max_issues issues; the rest are reported by a later run."
        break
      fi
      body="$(printf 'Found in the logs of https://github.com/%s/actions/runs/%s\n\nJobs:\n%s\n\n```text\n%s\n```\n' \
        "$repository" "$run" "$(cat "$directory/$n.jobs")" "$(head -c 20000 "$directory/$n.text")")"
      if [[ -n "$dry" ]]; then
        printf 'Would open: %s\n%s\n\n' "$title" "$body"
      else
        gh issue create --repo "$repository" --title "$title" --body "$body" --label "$log_label" || fail "Could not open: $title"
      fi
      opened=$((opened + 1))
    fi
    n=$((n + 1))
  done
  echo "Warnings: $((n - 1)) checked, $opened new."
}

# close_fixed <repository> <run-id> <directory> <dry-run or empty>: close the issues whose warning a later run no longer has.
close_fixed() {
  local repository="$1" run="$2" directory="$3" dry="$4" passed open number title body found jobs job ran closed=0
  # Only a job that succeeded shows that a warning is gone; a failed or skipped one may have stopped before reaching it.
  passed="$(gh api "repos/$repository/actions/runs/$run/jobs?per_page=100" \
    --jq '.jobs[] | select(.conclusion == "success") | .name')" || fail "Could not read the jobs of run $run."
  open="$(gh issue list --repo "$repository" --label "$log_label" --state open --limit 1000 --json number --jq '.[].number')" ||
    fail "Could not read the open issues."
  for number in $open; do
    title="$(gh issue view "$number" --repo "$repository" --json title --jq .title)" || fail "Could not read issue $number."
    ! cat "$directory"/*.title 2>/dev/null | grep -Fxq -- "$title" || continue
    body="$(gh issue view "$number" --repo "$repository" --json body --jq .body | tr -d '\r')" || fail "Could not read issue $number."
    # An issue written by hand names no run, and a run older than the one that reported it proves nothing.
    found="$(sed -n '1s|^Found in the logs of https://github.com/.*/actions/runs/\([0-9][0-9]*\)$|\1|p' <<<"$body")"
    [[ -n "$found" ]] && ((run > found)) || continue
    jobs="$(awk '/^```/ { exit } listed && /^- / { print substr($0, 3) } /^Jobs:$/ { listed = 1 }' <<<"$body")"
    ran="$jobs"
    while IFS= read -r job; do
      grep -Fxq -- "$job" <<<"$passed" || ran=""
    done <<<"$jobs"
    [[ -n "$ran" ]] || continue
    if [[ -n "$dry" ]]; then
      echo "Would close: #$number $title"
    else
      gh issue close "$number" --repo "$repository" --reason completed \
        --comment "No longer in the logs of https://github.com/$repository/actions/runs/$run" || fail "Could not close issue $number."
    fi
    closed=$((closed + 1))
  done
  echo "Fixed warnings: $closed."
}

# Take the run from the argument, or from the workflow that is running.
main() {
  local dry="" run repository directory
  if [[ "${1:-}" == --dry-run ]]; then
    dry=1
    shift
  fi
  run="${1:-${GITHUB_RUN_ID:-}}"
  [[ $# -le 1 && "$run" =~ ^[0-9]+$ ]] || fail "$usage"
  command -v gh >/dev/null 2>&1 || fail "Install GitHub CLI (brew install gh), then run gh auth login."
  repository="${GITHUB_REPOSITORY:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
  directory="$(mktemp -d)"
  # Expanded now: the variable is gone when the trap runs.
  trap "rm -rf '$directory'" EXIT
  # The logs are saved first, so that a failed download stops here instead of being read as a log without warnings.
  fetch_logs "$repository" "$run" >"$directory/logs"
  collect_warnings "$directory" <"$directory/logs"
  open_issues "$repository" "$run" "$directory" "$dry"
  close_fixed "$repository" "$run" "$directory" "$dry"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
