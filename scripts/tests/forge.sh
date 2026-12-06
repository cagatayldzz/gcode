#!/bin/bash
# Check the Forge wrapper's platform, compiler and argument handling without downloading a release.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh

scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/project/scripts" "$scratch/bin" "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/bin" "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/backend"
touch "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin/backend/librustc_codegen_forge.dylib"
cp scripts/forge.sh "$scratch/project/scripts/forge.sh"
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
output="$(env PATH="$test_path" bash "$scratch/project/scripts/forge.sh" test --locked -p ws-index)"
assert_eq "$(printf '%s\ntest\n--locked\n-p\nws-index' "$scratch/project/target/forge/0.1.3/aarch64-apple-darwin")" "$output" "the wrapper uses its pinned installation and forwards arguments"
assert_fails "an incompatible compiler is refused" env PATH="$test_path" TEST_FORGE_RUST=1.99.0 bash "$scratch/project/scripts/forge.sh" check
assert_fails "an unsupported platform is refused" env PATH="$test_path" TEST_FORGE_OS=Unknown bash "$scratch/project/scripts/forge.sh" check
finish
