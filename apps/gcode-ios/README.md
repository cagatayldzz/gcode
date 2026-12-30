# Mobile app

A native SwiftUI app that follows and continues the desktop app's conversations, approves their work and shows its files, Git changes,
terminals and shared development servers. How it pairs and talks, its limits and how to build
it are in [`docs/mobile.md`](../../docs/mobile.md).

| Folder | Holds |
| --- | --- |
| `App/Sources` | the screens, the saved computers and the one in use, the system's notifications and background looks, and the Keychain |
| `Activity/Sources` | the widget extension that draws the Live Activity of ongoing work |
| `Core` | pairing link, protocol, pinned TLS connection, the saved computers, their probes and connection log, the session of a pairing and what to notify, with tests that run on macOS |
| `project.yml`, `generate.sh` | the Xcode project, generated so that the product's name stays in `product.toml` |
