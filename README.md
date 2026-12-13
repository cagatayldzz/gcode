<div align="center">
  <img src="apps/gcode-mac/resources/icon.png" width="96" alt="">
  <h1>gCode</h1>
  <p><strong>A native macOS workspace for code, terminals, Git, and AI agents.</strong></p>
  <p>
    <img alt="macOS 15+" src="https://img.shields.io/badge/macOS-15%2B-000000?logo=apple&logoColor=white">
    <img alt="Apple Silicon" src="https://img.shields.io/badge/Apple%20Silicon-arm64-555555">
    <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-b7410e?logo=rust&logoColor=white">
    <img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-1f6feb">
  </p>
  <p>
    <a href="https://github.com/cagatayldzz/gcode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&sort=semver&color=2ea043"></a>
    <img alt="Signed and notarized" src="https://img.shields.io/badge/release-signed%20%26%20notarized-2ea043?logo=apple&logoColor=white">
    <img alt="Agents: Codex and Claude" src="https://img.shields.io/badge/agents-Codex%20%C2%B7%20Claude-8957e5">
    <img alt="Hosting: GitHub, GitLab, Azure DevOps" src="https://img.shields.io/badge/hosting-GitHub%20%C2%B7%20GitLab%20%C2%B7%20Azure%20DevOps-0969da">
    <img alt="TypeScript language server" src="https://img.shields.io/badge/language%20server-TypeScript-3178c6?logo=typescript&logoColor=white">
    <img alt="Light and dark" src="https://img.shields.io/badge/theme-light%20%26%20dark-555555">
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

<table>
  <tr>
    <td width="50%"><img src="apps/gcode-web/static/images/workspace-light.svg" alt="Light theme: the workspace folder tree, a Rust file in the editor and a bottom terminal"></td>
    <td width="50%"><img src="apps/gcode-web/static/images/workspace-dark.svg" alt="Dark theme: the workspace folder tree, a Rust file in the editor and a bottom terminal"></td>
  </tr>
  <tr>
    <td align="center"><sub>Light</sub></td>
    <td align="center"><sub>Dark</sub></td>
  </tr>
</table>

Everything a project needs lives in one window: an editor, terminals that keep running while you switch projects, a Git client with
hunk-level staging, and AI agents that work in their own worktrees. It follows the system appearance.

## Your workspace

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>Editor</h3>
      Open files instantly, edit side by side, and search and replace across a project. JavaScript and TypeScript get completion, hover,
      go to definition and Quick Fix from the project's own language server.<br><br>
      <a href="apps/gcode-web/guide/editor.md">Editor guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Terminals</h3>
      Dock a terminal under the editor or switch to a full terminal workspace. Split panes, and run project scripts from the Command
      Palette.<br><br>
      <a href="apps/gcode-web/guide/terminals.md">Terminal guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Git</h3>
      Review diffs, stage single hunks and commit what you picked. Compare branches, rebase, and manage linked worktrees. Commit
      messages can be written for you.<br><br>
      <a href="apps/gcode-web/guide/git-changes.md">Git guide →</a>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>AI agents</h3>
      Run Codex and Claude in separate Git worktrees. Review each session's changes against its starting commit and commit from its own
      Git panel.<br><br>
      <a href="apps/gcode-web/guide/agents.md">Agent guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Projects</h3>
      Create, clone or import projects. Group and star them, and switch between them while their terminals and agents keep running.<br><br>
      <a href="apps/gcode-web/guide/projects.md">Project guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Accounts and issues</h3>
      Connect GitHub, GitLab or Azure DevOps to browse repositories and open pull requests. The Issues extension shows the issues or work
      items of the open repository.<br><br>
      <a href="apps/gcode-web/guide/accounts.md">Accounts guide →</a>
    </td>
  </tr>
</table>

## Git, the way you read a diff

Tick the files, pick single lines or hunks, write the message and commit. History, branch comparison, rebase and worktrees are one click
away in the same panel.

- **Stage exactly what you mean.** Partial staging by file, hunk or line, with an inline diff and a *Commit Staged* button.
- **Merge without leaving the window.** Compare two branches, see how many files would conflict before you merge, and resolve each
  conflict by taking a side or editing the file. Uncommitted changes in the way can be stashed for the merge.
- **History and branches.** Browse commits, compare branches by what each side is missing, rebase, and manage linked worktrees.
- **Hosting.** Connect GitHub, GitLab or Azure DevOps to open pull requests and see a repository's issues.

## Extensions

Features that not everyone needs are extensions with their own code, installed from the Extensions view and removed completely when you
switch them off: their button leaves the activity bar and their settings disappear. [How extensions work](docs/extensions.md)

| Extension | What it adds |
| --- | --- |
| **AI Agent** | Codex and Claude sessions in their own view, and AI commit messages in the commit box. |
| **Issues** | The issues of the repository's host: browse, open and close them without leaving the app. |
| **Simulator** | Browse and launch iOS simulators and Android virtual devices, with Android Emulator set up without Android Studio. |

A project can recommend extensions in `.gcode/extensions.json`; they are marked **Recommended** in the Extensions view.

## Start with the keyboard

| Shortcut | Action |
| --- | --- |
| `⇧⌘P` | Open the Command Palette |
| `⌘P` | Go to a project file |
| `⇧⌘F` | Search in the project |
| `⌘J` | Toggle the terminal |
| `⇧⌘A` | Toggle the AI view |
| `⌘D` | Add the next occurrence of the selection (multiple cursors) |
| `⌘W` | Close the tab; unsaved files ask to save first |
| `⇧⌘G` | Open the repository on its hosting service |

See the [full shortcut list](apps/gcode-web/guide/shortcuts.md).

## Platform support

The desktop app is validated on Apple Silicon with macOS 15 or later. Releases also package Linux x86-64 and AArch64 and Windows x86-64. See the [support matrix](apps/gcode-web/guide/platforms.md) for archive names, test coverage, and update behavior.

## Run from source

On Apple Silicon with macOS 15 or later, install the Xcode Command Line Tools, Rust 1.100.1, Bun and Git. [Development setup](apps/gcode-web/development/index.md)

```sh
git clone https://github.com/cagatayldzz/gcode.git
cd gcode
bun install
bun run dev
```

<div align="center">
  <br>
  <a href="apps/gcode-web/guide/index.md">User guide</a> · <a href="docs/index.md">Architecture</a> · <a href="apps/gcode-web/development/index.md">Development</a> · <a href="AGENTS.md">Contributor conventions</a>
</div>
