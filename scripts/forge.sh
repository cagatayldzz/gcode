#!/bin/bash
# Run a pinned, checksum-verified Forge release without changing the user's toolchain installation.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/.." && pwd)"
version='0.1.3'

# Forge does not publish a native Windows binary yet; keep the existing Windows build functional.
case "$(uname -s):$(uname -m)" in
  Darwin:arm64) target='aarch64-apple-darwin'; extension='dylib'; checksum='60145e5ea18d75374defd68edb9d185ce42ed6537545c52042b683fb542eaaf1' ;;
  Linux:x86_64) target='x86_64-unknown-linux-gnu'; extension='so'; checksum='7b7c93c691922ddb6ed48fbe229a2e4d851fce9f705f392540cb53efba0e384c' ;;
  Linux:aarch64|Linux:arm64) target='aarch64-unknown-linux-gnu'; extension='so'; checksum='9e8763ba7aa3b322c47858fc7b28cd73e33a414d8f9d39d10b91fa8ea40584ad' ;;
  MINGW*:*|MSYS*:*|CYGWIN*:*) exec cargo "$@" ;;
  *) printf 'Forge has no supported release for this platform.\n' >&2; exit 1 ;;
esac

# The backend is built against one exact Rust version; refuse an incompatible compiler instead of silently falling back.
rust_version="$(rustc --version)"
if [[ "$rust_version" != 'rustc 1.100.1 '* ]]; then
  printf 'Forge %s requires Rust 1.100.1. Install it with rustup and select it for this project.\n' "$version" >&2
  exit 1
fi

root="$project_dir/target/forge/$version/$target"
binary="$root/bin/forge"
if [[ ! -x "$binary" ]]; then
  mkdir -p "$(dirname "$root")"
  staging="$(mktemp -d "$(dirname "$root")/.forge.XXXXXXXX")"
  trap 'rm -rf -- "$staging"' EXIT
  archive="forge-v$version-$target.tar.gz"
  curl --fail --location --proto '=https' --tlsv1.2 --output "$staging/$archive" "https://github.com/0xtlt/forge/releases/download/v$version/$archive"
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$staging/$archive" | sha256sum --check --status
  else
    printf '%s  %s\n' "$checksum" "$staging/$archive" | shasum -a 256 -c - >/dev/null
  fi
  mkdir "$staging/unpacked"
  tar -xzf "$staging/$archive" -C "$staging/unpacked"
  [[ -x "$staging/unpacked/bin/forge" ]] || { printf 'The Forge archive has no executable.\n' >&2; exit 1; }
  # A concurrent setup may have finished first; never replace a working installation.
  if [[ ! -x "$binary" ]]; then
    [[ ! -e "$root" ]] || { printf 'The Forge installation is incomplete: %s\n' "$root" >&2; exit 1; }
    mv "$staging/unpacked" "$root"
  fi
fi

# Keep Forge's backend and shared cache isolated from the user's other projects.
export FORGE_HOME="$root"
export FORGE_BACKEND="$root/backend/librustc_codegen_forge.$extension"
[[ -f "$FORGE_BACKEND" ]] || { printf 'The Forge backend is missing: %s\n' "$FORGE_BACKEND" >&2; exit 1; }
exec "$binary" "$@"
