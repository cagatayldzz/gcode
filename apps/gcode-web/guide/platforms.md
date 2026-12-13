# Platform support

Choose the archive for your system from the [latest release](https://github.com/cagatayldzz/gcode/releases/latest). The archive name ends with one of the suffixes below. Each release includes a SHA256 checksum manifest.

| Platform | OS baseline and architecture | Release archive suffix | Validation | Updates |
| --- | --- | --- | --- | --- |
| macOS | macOS 15 or later, Apple Silicon | `macos-arm64.zip` | Full Rust workspace tests on macOS 15, including headless window rendering. The bundle is signed and notarized. | [In-app download and installation](./settings.md#updates) |
| Linux | x86-64 and AArch64, built on Ubuntu 24.04 runners | `linux-x86_64.tar.gz`, `linux-aarch64.tar.gz` | Core Rust tests on Ubuntu 24.04 x86-64. Both architectures build and package in release automation. Desktop features and other distributions have no validated support baseline. | Download and extract a new archive |
| Windows | x86-64, built on Windows Server 2025 runners | `windows-x86_64.zip` | The executable builds and packages in release automation. Desktop features and minimum client Windows versions have no validated support baseline. | Download and extract a new archive |

The macOS workspace suite covers editor, Git, terminal, hosting, and AI commit generation behavior. Linux desktop builds use native graphics and window-system libraries. Windows and Linux releases have no automated desktop or credential-store validation.
