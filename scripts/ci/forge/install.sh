#!/bin/bash
# Usage: scripts/ci/forge/install.sh <forge-home>
# Installs the pinned Forge release (pin.env) into an empty directory. Forge is unvetted third-party code: this is meant for a
# throwaway CI runner without secrets. Nothing from the download runs before its SHA-256 matches the pin and its signature
# matches allowed_signers. The upstream installer is not used, so that nothing is read from a moving branch.
# FORGE_ARCHIVE_DIR=<directory> takes the archive and its `.sig` from there instead of downloading them.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: scripts/ci/forge/install.sh <forge-home>" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/pin.env"
source "$here/target.sh"
home="$1"

# Only the targets that upstream ships a prebuilt backend for and that are pinned here.
target="$(host_target)"
digest_name="FORGE_SHA256_${target//-/_}"
digest="${!digest_name:-}"
[[ -n "$digest" ]] || { echo "Forge $FORGE_VERSION is not pinned for $target: use the standard compiler." >&2; exit 3; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
archive="forge-$FORGE_VERSION-$target.tar.gz"
for name in "$archive" "$archive.sig"; do
  if [[ -n "${FORGE_ARCHIVE_DIR:-}" ]]; then
    cp "$FORGE_ARCHIVE_DIR/$name" "$work/$name"
  else
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$work/$name" \
      "https://github.com/0xtlt/forge/releases/download/$FORGE_VERSION/$name"
  fi
done

# Both checks have to pass: the digest pins the exact file, the signature says who published it.
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$work/$archive" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 "$work/$archive" | cut -d' ' -f1)"
fi
[[ "$actual" == "$digest" ]] || { echo "SHA-256 mismatch for $archive: expected $digest, got $actual." >&2; exit 1; }
ssh-keygen -Y verify -f "$here/allowed_signers" -I releases@forge.prismsdk.dev -n file \
  -s "$work/$archive.sig" <"$work/$archive" >&2 || { echo "The signature of $archive does not verify." >&2; exit 1; }

# Forge loads its backend only from directories that no other user can write to.
mkdir -p "$home"
chmod 700 "$home"
tar -xzf "$work/$archive" -C "$home"
FORGE_HOME="$home" "$home/bin/forge" setup --no-download >&2
FORGE_HOME="$home" "$home/bin/forge" --forge-version >&2
