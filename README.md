<div align="center">
  <img src="apps/gcode-desktop/resources/icon.png" width="96" alt="">
  <h1>gCode</h1>
  <p><strong>A native macOS workspace for code, terminals, and Git.</strong></p>
  <p>
    <img alt="macOS 15+" src="https://img.shields.io/badge/macOS-15%2B-000000?logo=apple&logoColor=white">
    <a href="https://github.com/cagatayldzz/gcode/releases/latest"><img alt="Latest desktop release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&filter=desktop-v*&label=desktop&color=2ea043"></a>
    <a href="https://github.com/cagatayldzz/gcode/releases?q=ios-v"><img alt="Latest iOS release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&filter=ios-v*&label=iOS&color=2ea043"></a>
    <a href="https://github.com/cagatayldzz/gcode/releases?q=chrome-v"><img alt="Latest Chrome extension release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&filter=chrome-v*&label=Chrome&color=2ea043"></a>
    <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-b7410e?logo=rust&logoColor=white">
    <img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-1f6feb">
  </p>
  <p>
    <a href="https://github.com/cagatayldzz/gcode/releases/latest"><strong>Download for macOS</strong></a>
    &nbsp;·&nbsp;
    <a href="apps/gcode-web/guide/index.md">User guide</a>
    &nbsp;·&nbsp;
    <a href="#run-from-source">Run from source</a>
  </p>
</div>

<br>

Your projects live in one window: Claude Code and Codex conversations you can follow and approve, an editor with language servers,
terminals that keep running while you switch projects, a Git client with block-level staging, a built-in browser, and iOS and Android
devices beside your code.

## One window

The left sidebar holds the project filter, a rail of views and the view you chose. The band beside it holds the tabs and tools of what
is in the main area. [How the window is composed](docs/window-layout.md)

| View | What it is for |
| --- | --- |
| **Issues & PRs** | Issues and pull requests of every project whose repository a connected account serves. |
| **Activity** | A new thread, beside every conversation with an assistant. |
| **Code** | The folder tree, project search and replace, and the editor with its terminals. |
| **Git** | Uncommitted changes, branch comparison and history. |
| **Terminal** | Shells that belong to no project. |
| **Extensions** | The features you switch on: Automations, Notes and the Simulator. |

## What you can do

| | |
| --- | --- |
| **Assistants** | Pick the assistant, model and permissions, allow or deny tool requests, review what changed, then approve the push and the merge. Restore files to before a message, and watch limits and costs. [Guide](apps/gcode-web/guide/assistants.md) |
| **Editor** | Side-by-side editing, project search and replace, language servers, previews for Markdown, images, JSON and tables, and drafts that survive a crash. [Guide](apps/gcode-web/guide/editor.md) |
| **Terminals** | Split panes, layout presets, command history and project scripts. On macOS a running command goes on while the app is closed or updated. [Guide](apps/gcode-web/guide/terminals.md) |
| **Git** | Stage single blocks, resolve conflicts, browse the commit graph, rebase, bisect and manage stashes and submodules. [Guide](apps/gcode-web/guide/git-changes.md) |
| **Projects and accounts** | Create, clone or import projects, keep work and personal profiles apart, and connect GitHub, GitLab or Azure DevOps. [Projects](apps/gcode-web/guide/projects.md) · [Accounts](apps/gcode-web/guide/accounts.md) |
| **Devices and browser** | Run simulators and emulators beside your code, and attach a marked-up page of your local server to a message. [Guide](apps/gcode-web/guide/devices.md) |
| **Make it yours** | Theme colors, rebindable shortcuts, a second editor group and Zen Mode. [Settings](apps/gcode-web/guide/settings.md) |

Secrets stay in the system's credential store and reach only the projects you trust ([how trust works](docs/hosting.md)). An encrypted
backup moves your setup to a new machine ([backup](docs/backup.md)).

## iPhone and Chrome

- **iPhone app** (iOS 17 or later). Follow and continue your conversations, answer permission requests, and open code, Git and
  terminals of your computer. It is distributed through TestFlight. [Mobile access](docs/mobile.md)
- **Chrome extension.** Lets assistants read the tabs you share from your own Chrome; they cannot click or type there.
  [Install the extension](apps/gcode-chrome/README.md)

## Start with the keyboard

| Shortcut | Action |
| --- | --- |
| `⇧⌘P` | Command Palette |
| `⇧⌘O` | New thread |
| `⌘P` | Go to File |
| `⇧⌘F` | Search in project |
| `⌘J` | Show or hide the terminals |
| `⌘,` | Settings |

[All shortcuts](apps/gcode-web/guide/shortcuts.md)

## Platform support

The desktop app is validated on Apple Silicon with macOS 15 or later. Releases also package Linux (x86-64, AArch64) and Windows
(x86-64), which have less test coverage; the iOS simulator needs macOS. [Support matrix](apps/gcode-web/guide/platforms.md)

## Run from source

On Apple Silicon with macOS 15 or later, install the Xcode Command Line Tools, Rust 1.101.0, Bun and Git. [Development setup](apps/gcode-web/development/index.md)

```sh
git clone https://github.com/cagatayldzz/gcode.git
cd gcode
bun install
bun run dev
```

## Help

[User guide](apps/gcode-web/guide/index.md) · [Privacy](apps/gcode-web/guide/privacy.md) · [Troubleshooting](apps/gcode-web/guide/troubleshooting.md)

## License

[MIT License](LICENSE). Fonts, icons and dependencies keep their own licenses; see [third-party notices](THIRD_PARTY_NOTICES.md).

<div align="center">
  <br>
  <a href="apps/gcode-web/guide/index.md">User guide</a> · <a href="docs/index.md">Architecture</a> · <a href="apps/gcode-web/development/index.md">Development</a> · <a href="AGENTS.md">Contributor conventions</a>
</div>
