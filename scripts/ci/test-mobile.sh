#!/bin/bash
# The mobile app's checks, on macOS with Xcode and Rust: the tests of its package, among them the workflows against the scripted
# computer (`remote-fixture`). They need no simulator, account or credential.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."

cargo build --locked -q -p ws-remote --bin remote-fixture
REMOTE_FIXTURE="$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/debug/remote-fixture" swift test --package-path apps/gcode-ios/Core
