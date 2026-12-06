<div align="center">
  <img src="apps/gcode-desktop/macos/icon.png" width="96" alt="">
  <h1>gCode</h1>
  <p><strong>A native macOS workspace for code, terminals, Git, and AI agents.</strong></p>
  <p>
    <img alt="macOS 15+" src="https://img.shields.io/badge/macOS-15%2B-000000?logo=apple&logoColor=white">
    <img alt="Apple Silicon" src="https://img.shields.io/badge/Apple%20Silicon-arm64-555555">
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

<table>
  <tr>
    <td width="50%"><img src="apps/gcode-web/static/images/git-light.svg" alt="Light theme: a partially staged file, an inline diff and the Commit Staged button"></td>
    <td width="50%"><img src="apps/gcode-web/static/images/git-dark.svg" alt="Dark theme: a partially staged file, an inline diff and the Commit Staged button"></td>
  </tr>
  <tr>
    <td align="center"><sub>Light</sub></td>
    <td align="center"><sub>Dark</sub></td>
  </tr>
</table>

Tick the files, pick single lines or hunks, write the message and commit. History, branch comparison, rebase and worktrees are one click
away in the same panel.

## Extensions

Features that not everyone needs are extensions with their own code, installed from the Extensions view and removed completely when you
switch them off: their button leaves the activity bar and their settings disappear. [How extensions work](docs/extensions.md)

## Start with the keyboard

| Shortcut | Action |
| --- | --- |
| `⇧⌘P` | Open the Command Palette |
| `⌘P` | Open a project file |
| `⌘J` | Toggle the terminal |
| `⇧⌘A` | Toggle the AI view |

See the [full shortcut list](apps/gcode-web/guide/shortcuts.md).

## Run from source

On Apple Silicon with macOS 15 or later, install the Xcode Command Line Tools, Rust 1.100.1, Bun and Git. The build scripts download and verify Forge 0.1.3 on first use. [Development setup](apps/gcode-web/development/index.md)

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
