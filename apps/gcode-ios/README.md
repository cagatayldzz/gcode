# Mobile app

A native SwiftUI app that follows and continues the desktop app's conversations. How it pairs and talks, its limits and how to build
it are in [`docs/mobile.md`](../../docs/mobile.md).

| Folder | Holds |
| --- | --- |
| `App/Sources` | the screens, the current pairing and the Keychain |
| `Core` | pairing link, protocol, pinned TLS connection and the session of a pairing, with tests that run on macOS |
| `project.yml`, `generate.sh` | the Xcode project, generated so that the product's name stays in `product.toml` |
