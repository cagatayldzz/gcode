#!/bin/bash
# Check the Forge wrapper's platform, compiler and argument handling without downloading a release.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/project/scripts/build" "$scratch/bin" "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/bin" "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/backend"
touch "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/backend/librustc_codegen_forge.dylib"
cp scripts/build/forge.sh "$scratch/project/scripts/build/forge.sh"
cat > "$scratch/bin/uname" <<'EOF'
#!/bin/bash
case "$1" in -s) printf '%s\n' "${TEST_FORGE_OS:-Darwin}" ;; -m) printf 'arm64\n' ;; esac
EOF
cat > "$scratch/bin/rustc" <<'EOF'
#!/bin/bash
printf 'rustc %s (test)\n' "${TEST_FORGE_RUST:-1.100.1}"
EOF
cat > "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/bin/forge" <<'EOF'
#!/bin/bash
printf '%s\n' "$FORGE_HOME" "$@"
EOF
chmod +x "$scratch/bin/uname" "$scratch/bin/rustc" "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/bin/forge"
test_path="$scratch/bin:$PATH"
output="$(env PATH="$test_path" bash "$scratch/project/scripts/build/forge.sh" test --locked -p ws-index)"
assert_eq "$(printf '%s\ntest\n--locked\n-p\nws-index' "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin")" "$output" "the wrapper uses its pinned installation and forwards arguments"
# Simulate first-run setup to ensure checksum validation uses the portable shasum interface.
mkdir -p "$scratch/fresh-project/scripts/build"
cp scripts/build/forge.sh "$scratch/fresh-project/scripts/build/forge.sh"
cat > "$scratch/bin/curl" <<'EOF'
#!/bin/bash
while (($#)); do
  if [[ "$1" == --output ]]; then touch "$2"; fi
  shift
done
EOF
cat > "$scratch/bin/shasum" <<'EOF'
#!/bin/bash
[[ "$*" == '-a 256 -c -' ]] || exit 1
cat >/dev/null
EOF
cat > "$scratch/bin/tar" <<'EOF'
#!/bin/bash
destination="${@: -1}"
mkdir -p "$destination/bin" "$destination/backend"
touch "$destination/backend/librustc_codegen_forge.dylib"
cat > "$destination/bin/forge" <<'FORGE'
#!/bin/bash
printf '%s\n' "$FORGE_HOME" "$@"
FORGE
chmod +x "$destination/bin/forge"
EOF
chmod +x "$scratch/bin/curl" "$scratch/bin/shasum" "$scratch/bin/tar"
output="$(env PATH="$test_path" bash "$scratch/fresh-project/scripts/build/forge.sh" check)"
assert_eq "$(printf '%s\ncheck' "$scratch/fresh-project/target/forge/0.1.3/aarch64-apple-darwin")" "$output" "first-run setup verifies the release with portable shasum flags"
assert_fails "an incompatible compiler is refused" env PATH="$test_path" TEST_FORGE_RUST=1.99.0 bash "$scratch/project/scripts/build/forge.sh" check
assert_fails "an unsupported platform is refused" env PATH="$test_path" TEST_FORGE_OS=Unknown bash "$scratch/project/scripts/build/forge.sh" check
finish
