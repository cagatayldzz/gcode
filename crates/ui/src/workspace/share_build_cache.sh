#!/usr/bin/env bash
# Gives a new linked worktree the main checkout's compiled Rust dependencies, so that its first build does not start from
# nothing. Run by the app in the new worktree. The copy is an APFS clone: it takes almost no disk space, and neither checkout
# sees what the other builds afterwards.
set -euo pipefail

# Only APFS can clone; elsewhere `cp -c` means something else.
if [[ "$(uname)" != Darwin ]]; then
  exit 0
fi

# Git lists the main checkout first.
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
here=$(git rev-parse --show-toplevel)
source="$main/target/debug"
# Nothing to do in the main checkout, without a build there, or where a build already exists.
if [[ "$here" == "$main" || ! -d "$source" || -e "$here/target/debug" ]]; then
  exit 0
fi

# Incremental state and finished programs belong to one checkout's sources; only what dependencies need is taken. The copy is
# put in place in one step, so a build never sees half of it.
partial="$here/target/debug.partial"
rm -rf "$partial"
mkdir -p "$partial"
for part in .fingerprint build deps; do
  # Without clone support a real copy would cost tens of gigabytes, so the build starts from nothing instead.
  if [[ -d "$source/$part" ]] && ! cp -c -p -R "$source/$part" "$partial/$part"; then
    rm -rf "$partial"
    exit 0
  fi
done
if [[ -e "$here/target/debug" ]]; then
  rm -rf "$partial"
else
  mv "$partial" "$here/target/debug"
fi
