<div align="center">
  <img src="apps/gcode-desktop/resources/icon.png" width="96" alt="">
  <h1>gCode</h1>
  <p><strong>A native macOS workspace for code, terminals, and Git.</strong></p>
  <p>
    <img alt="macOS 15+" src="https://img.shields.io/badge/macOS-15%2B-000000?logo=apple&logoColor=white">
    <img alt="Apple Silicon" src="https://img.shields.io/badge/Apple%20Silicon-arm64-555555">
    <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-b7410e?logo=rust&logoColor=white">
    <img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-1f6feb">
  </p>
  <p>
    <a href="https://github.com/cagatayldzz/gcode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&sort=semver&color=2ea043"></a>
    <img alt="Signed and notarized" src="https://img.shields.io/badge/release-signed%20%26%20notarized-2ea043?logo=apple&logoColor=white">
    <img alt="Hosting: GitHub, GitLab, Azure DevOps" src="https://img.shields.io/badge/hosting-GitHub%20%C2%B7%20GitLab%20%C2%B7%20Azure%20DevOps-0969da">
    <img alt="Language servers for TypeScript, Rust, Python, Go, Swift and C" src="https://img.shields.io/badge/language%20servers-TS%20%C2%B7%20Rust%20%C2%B7%20Python%20%C2%B7%20Go%20%C2%B7%20Swift%20%C2%B7%20C-3178c6">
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

Everything a project needs lives in one window: an editor with language servers, terminals that keep running while you switch
projects, a Git client with hunk-level staging, and AI-written commit messages. It follows the system appearance, or wears your own colors.

## Your workspace

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>Editor</h3>
      Open files instantly, edit side by side, and search and replace across a project. Snippets, breadcrumbs and large-file mode are built in;
      sticky scroll and inline blame are experiments you can turn on in **Settings → Experimental**.<br><br>
      <a href="apps/gcode-web/guide/editor.md">Editor guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Terminals</h3>
      Dock a terminal under or beside the editor, or give it the whole window. Split panes, apply layout presets, search your command
      history and run project scripts.<br><br>
      <a href="apps/gcode-web/guide/terminals.md">Terminal guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Git</h3>
      Review diffs, stage single hunks and commit what you picked. Compare branches, rebase, bisect, and manage stashes, submodules and
      linked worktrees.<br><br>
      <a href="apps/gcode-web/guide/git-changes.md">Git guide →</a>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>Projects</h3>
      Create, clone or import projects, or start from your own template. Group and star them, and switch between them while their
      terminals keep running.<br><br>
      <a href="apps/gcode-web/guide/projects.md">Project guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Accounts and hosting</h3>
      Connect GitHub, GitLab or Azure DevOps to browse repositories and open pull requests. On GitHub, review pull requests and follow
      workflow runs.<br><br>
      <a href="apps/gcode-web/guide/accounts.md">Accounts guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Secrets and trust</h3>
      Keep secrets in the system's credential store and hand them only to the trusted projects you choose. Profiles keep work and
      personal setups apart.<br><br>
      <a href="docs/hosting.md">How trust works →</a>
    </td>
  </tr>
</table>

## Code with context

- **Language servers.** TypeScript and JavaScript, Rust, Python, Go, Swift and C/C++/Objective-C: diagnostics, completion, hover, go to
  definition, find references, rename and Quick Fix. They are off until you turn them on (the first file of a language offers it) and run only for projects you approve;
  **Settings → Language servers** shows which are found. TypeScript is bundled on macOS; install the others yourself.
- **Find your way.** Go to File, go to any symbol in the project, outline, clickable breadcrumbs, and Go to Package for monorepos.
- **More than text.** Preview Markdown, SVG and images, view JSON as a tree and CSV or TSV as a table, and inspect binary files as
  hexadecimal.
- **Nothing lost.** Unsaved drafts survive restarts and crashes, and a local file history keeps earlier versions.

## Git, the way you read a diff

Tick the files, pick single lines or hunks, write the message and commit. History, branch comparison, rebase and worktrees are one click
away in the same panel.

- **Stage exactly what you mean.** Partial staging by file, hunk or line, with an inline diff and a *Commit Staged* button.
- **Merge without leaving the window.** See how many files would conflict before you merge, compare base, ours, theirs and the result,
  and resolve each conflict by taking a side or editing the file.
- **Read history.** Browse the commit graph, bookmark commits, search messages and changed text, and recover from the reflog with a
  preview of what comes back.
- **Do the rest too.** Stashes, bisect, submodules, tags, Git LFS, patch export and import, permalinks, hooks, signing and repository
  health checks.
- **Hosting.** Open pull requests on GitHub, GitLab or Azure DevOps. On GitHub, read the diff, comment on lines and submit a review.

## Terminals that remember

- Each project keeps its own tabs and panes; their layout comes back after a restart, with new shells.
- With shell integration in zsh and bash, **Command History** lists past commands with their exit status, and long commands announce
  when they finish.
- **Export Output** shows the text with common secrets masked before saving it.
- Named environment profiles, saved SSH connections and `.gcode/tasks.json` keep a project's setup one command away.

## Make it yours

- Edit the theme's colors for light and dark, with contrast warnings, and import or export them.
- Rebind shortcuts, star favorite commands, and reorder or hide activity bar buttons.
- Switch layouts or focus with **Zen Mode**.

## Extensions

Features that not everyone needs are extensions with their own code, installed from the Extensions view and removed completely when you
switch them off: their button leaves the activity bar and their settings disappear. [How extensions work](docs/extensions.md)

| Extension | What it adds |
| --- | --- |
| **Issues** | Issues on GitHub and GitLab, work items on Azure Boards: browse, create, edit, comment and close them without leaving the app. |
| **Notes** | Notes about the open project, kept on your computer, with pinning and search. |
| **Simulator** | Browse and launch iOS simulators and Android virtual devices, with Android Emulator set up without Android Studio. |

A project can recommend extensions in `.gcode/extensions.json`; they are marked **Recommended** in the Extensions view.

## Start with the keyboard

| Shortcut | Action |
| --- | --- |
| `⇧⌘P` | Open the Command Palette |
| `⌘P` | Go to a project file |
| `⇧⌘F` | Search in the project |
| `⌘J` | Toggle the terminal |
| `⌥⌘J` | Dock the terminal below the editor |
| `⌥⌘Z` | Toggle Zen Mode |
| `⌘D` | Add the next occurrence of the selection (multiple cursors) |
| `⌘W` | Close the tab; unsaved files ask to save first |
| `⇧⌘G` | Open the repository on its hosting service |
| `⌘,` | Open Settings |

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

## License

[Apache License 2.0](LICENSE). Fonts, icons and dependencies keep their own licenses; see [third-party notices](THIRD_PARTY_NOTICES.md).

<div align="center">
  <br>
  <a href="apps/gcode-web/guide/index.md">User guide</a> · <a href="docs/index.md">Architecture</a> · <a href="apps/gcode-web/development/index.md">Development</a> · <a href="AGENTS.md">Contributor conventions</a>
</div>
