#!/bin/bash
# The window system, fonts and GPU loaders the interface links against on Linux, plus any extra packages given as arguments.
set -euo pipefail

sudo apt-get update
sudo apt-get install -y --no-install-recommends clang cmake pkg-config libasound2-dev libfontconfig-dev libvulkan-dev \
  libwayland-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libssl-dev libzstd-dev "$@"
