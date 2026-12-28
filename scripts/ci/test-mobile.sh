#!/bin/bash
# The mobile app's checks, on macOS with Xcode: the unit tests of its package. They need no simulator, account or credential.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."

swift test --package-path apps/gcode-ios/Core
