#!/bin/bash
# Stands in for cargo and forge in forge_backend.sh: records its build calls and builds nothing.
if [[ "$1" == --forge-version ]]; then
  source "$PWD/scripts/ci/forge/pin.env"
  echo "forge ${FORGE_VERSION#v}"
  exit 0
fi
echo "$(basename "$0") $*" >>"$CALLS"
if [[ "$(basename "$0")" == forge && -n "${FORGE_FAILS:-}" ]]; then exit 1; fi
