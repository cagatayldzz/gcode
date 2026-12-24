#!/bin/bash
# Usage: scripts/build/executable.sh <debug|release> [package...]
# Builds the desktop executable as target/<configuration>/ws-desktop with the chosen backend (docs/forge.md). The extra packages are
# built by cargo: in the same call as the executable, or after it when Forge built that one.
#   BUILD_BACKEND=cargo           the default: cargo and LLVM
#   BUILD_BACKEND=forge           opt-in: Forge, when the target is validated and the pinned release is installed; otherwise, and
#                                 when the Forge build fails, cargo, and the log says why
#   FORGE_VALIDATION=1            also allows a target that is not validated yet, and never falls back: what is being validated
#                                 has to be what Forge built
set -euo pipefail
[[ $# -ge 1 && ("$1" == debug || "$1" == release) ]] || { echo "Usage: scripts/build/executable.sh <debug|release> [package...]" >&2; exit 2; }
configuration="$1"
shift
# The extra packages, as cargo's package arguments.
companions=()
for package in "$@"; do companions+=(-p "$package"); done
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

flags=(--locked -p ws-desktop)
if [[ "$configuration" == release ]]; then flags+=(--release); fi

# Forge builds in a target directory of its own: it and cargo invalidate each other's output when they share one.
forge_target="target/forge"

# Prints why Forge cannot be used here; nothing when it can.
unavailable() {
  source "$root/scripts/ci/forge/pin.env"
  source "$root/scripts/ci/forge/target.sh"
  local target
  target="$(host_target)"
  if [[ "${FORGE_VALIDATION:-}" != 1 ]] && ! grep -qxF "$target" "$root/scripts/ci/forge/validated-targets"; then
    echo "$target is not a validated Forge target"
  elif ! command -v forge >/dev/null 2>&1; then
    echo "forge is not installed"
  elif [[ "$(forge --forge-version 2>/dev/null)" != *"${FORGE_VERSION#v}"* ]]; then
    echo "the installed forge is not the pinned $FORGE_VERSION"
  fi
}

# Build with cargo, at the place every later step reads. One call for everything, so cargo reports one build and resolves the
# shared dependencies' features once. The guarded expansion is for macOS's Bash 3.2, where an empty array counts as unset.
standard() {
  cargo build "${flags[@]}" ${companions[@]+"${companions[@]}"}
}

# Build the extra packages with cargo after Forge built the executable.
companions_only() {
  [[ ${#companions[@]} -gt 0 ]] || return 0
  local only=(--locked "${companions[@]}")
  if [[ "$configuration" == release ]]; then only+=(--release); fi
  cargo build "${only[@]}"
}

# Build with Forge and put the executable where cargo would have. Windows is not a Forge target, so there is no `.exe` here.
with_forge() {
  forge build "${flags[@]}" --target-dir "$forge_target" || return 1
  mkdir -p "target/$configuration"
  cp "$forge_target/$configuration/ws-desktop" "target/$configuration/ws-desktop"
}

case "${BUILD_BACKEND:-cargo}" in
  cargo) standard ;;
  forge)
    reason="$(unavailable)"
    if [[ -z "$reason" ]]; then
      echo "Build backend: Forge (experimental)." >&2
      if with_forge; then companions_only; exit; fi
      reason="the Forge build failed"
    fi
    if [[ "${FORGE_VALIDATION:-}" == 1 ]]; then
      echo "Build backend: cannot validate Forge, $reason." >&2
      exit 1
    fi
    echo "Build backend: standard compiler, because $reason." >&2
    standard
    ;;
  *) echo "BUILD_BACKEND is cargo or forge, not ${BUILD_BACKEND}." >&2; exit 2 ;;
esac
