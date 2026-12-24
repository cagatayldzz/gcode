<div align="center">
  <img src="apps/gcode-desktop/resources/icon.png" width="96" alt="">
  <h1>gCode</h1>
  <p><strong>A native macOS workspace for code, terminals, and Git.</strong></p>
  <p>
    <img alt="macOS 15+" src="https://img.shields.io/badge/macOS-15%2B-000000?logo=apple&logoColor=white">
    <a href="https://github.com/cagatayldzz/gcode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/cagatayldzz/gcode?display_name=tag&sort=semver&color=2ea043"></a>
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

Everything a project needs lives in one window: Claude Code and Codex conversations you can follow and approve, an editor with language
servers, terminals that keep running while you switch projects, a Git client with hunk-level staging, a browser for your local server,
and iOS and Android devices beside your code. It follows the system appearance, or wears your own colors.

## One window

A narrow rail at the left picks what the side panel and the main area show; the title band above holds the project menu, the branch and
the tabs of the open files. [How the window is composed](docs/window-layout.md)

| View | What it is for |
| --- | --- |
| **Activity** | Every conversation with an assistant, across all projects: what waits for your approval, what is working and what is done. |
| **Code** | The folder tree, project-wide search and replace, and the editor with its terminals. |
| **Git** | Uncommitted changes, branch comparison and history, with the commit box. |
| **Terminal** | Shells in your home folder that belong to no project. |
| **Extensions** | The features you switch on, such as Issues, Notes, Automations and the Simulator. |

## Work with assistants

- **Start from a message.** Pick the assistant, its model, reasoning level and permissions, attach files and pictures, and choose the
  project.
- **Approve what is done.** A conversation goes from **Draft** to **Working** (**Needs approval** when a tool asks for permission) and **Code changed**; your approval commits and pushes its branch and opens a pull request (**Pull request**), and your second approval has the hosting service merge it into the base: then it is **Done**.
  Waiting ones are cards with the last answer, the branch, changed lines and written files; approve them one by one, and
  allow or deny tool requests in place.
- **Read what happened.** Messages, thinking summaries and tool runs, with copy, edit, ask again and **Cite** for a piece of an answer.
  Conversations are saved and resume with the assistant's own session.
- **Keep the context at hand.** *Thread details* shows the project's actions, branch and changes, the context in use, the files written
  and the files attached. A terminal and a browser open in a drawer under the conversation or in a panel beside it.
- **Take a turn back, or split the work.** Put the files back to how they were before a message, delegate tasks that run in separate
  copies of the repository, and merge or discard the work of threads. [Assistant guide](apps/gcode-web/guide/assistants.md)
- **Know what you use.** The **Usage** window shows the 5-hour and weekly limits, and the cost and tokens of the last 24 hours to 90 days,
  estimated at API list prices from the session logs on your computer.
- **Only where you trust it.** Assistants start only in projects you have marked trusted.

## Your workspace

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>Editor</h3>
      Open files instantly, edit side by side, and search and replace across a project with case, whole-word and regular-expression
      switches and include and exclude filters. Snippets, breadcrumbs and large-file mode are built in; sticky scroll and inline blame are
      experiments you can turn on in **Settings → Experimental**.<br><br>
      <a href="apps/gcode-web/guide/editor.md">Editor guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Terminals</h3>
      Put the terminals under or beside the editor, or give them the whole area. Split panes, apply layout presets, search your command
      history and run project scripts.<br><br>
      <a href="apps/gcode-web/guide/terminals.md">Terminal guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Git</h3>
      Review diffs, stage single hunks and commit what you picked. Compare branches, read the commit graph page by page, rebase, bisect,
      and manage stashes and submodules.<br><br>
      <a href="apps/gcode-web/guide/git-changes.md">Git guide →</a>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>Projects</h3>
      Create, clone or import projects, or start from your own template. Star them, see their open issues, and switch
      between them while their terminals keep running.<br><br>
      <a href="apps/gcode-web/guide/projects.md">Project guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Accounts and hosting</h3>
      Connect GitHub, GitLab or Azure DevOps to browse repositories, open pull requests and work with issues. On GitHub, review pull
      requests and follow workflow runs.<br><br>
      <a href="apps/gcode-web/guide/accounts.md">Accounts guide →</a>
    </td>
    <td width="33%" valign="top">
      <h3>Secrets, trust and backup</h3>
      Keep secrets in the system's credential store and hand them only to trusted projects. Profiles keep work and personal setups apart,
      and an encrypted backup moves everything to a new machine.<br><br>
      <a href="docs/hosting.md">How trust works →</a> · <a href="docs/backup.md">Backup →</a>
    </td>
  </tr>
</table>

## Code with context

- **Language servers.** TypeScript and JavaScript, Rust, Python, Go, Swift and C/C++/Objective-C: diagnostics, completion, hover, go to
  definition, find references, rename and Quick Fix. They are off until you turn them on (the first file of a language offers it) and run
  only for projects you approve; **Settings → Language servers** shows which are found. TypeScript is bundled on macOS; install the others
  yourself.
- **Find your way.** Go to File, go to any symbol in the project, outline, clickable breadcrumbs, and Go to Package for monorepos.
- **More than text.** Preview Markdown, SVG and images, view JSON as a tree and CSV or TSV as a table, and inspect binary files as
  hexadecimal.
- **Nothing lost.** Unsaved drafts survive restarts and crashes, and a local file history keeps earlier versions.

## Git, the way you read a diff

Tick the files or stage blocks of changes, write the message and commit. AI-written commit messages come from any OpenAI-compatible
service you configure. History, branch comparison, and rebase are one click away in the same panel.

- **Stage exactly what you mean.** Partial staging by file or block of changes, with an inline diff and **Commit staged**.
- **Merge without leaving the window.** See how many files would conflict before you merge, compare base, ours, theirs and the result,
  and resolve each conflict by taking a side or editing the file.
- **Read history.** Browse the commit graph with a **Load more** button instead of reading everything at once, bookmark commits, search
  messages and changed text, and recover from the reflog with a preview of what comes back.
- **Do the rest too.** Stashes, bisect, submodules, tags, Git LFS, patch export and import, permalinks, hooks, signing and repository
  health checks.
- **Hosting.** Open pull requests on GitHub, GitLab or Azure DevOps. On GitHub, read the diff, comment on lines and submit a review.

## Terminals that remember

- Each project keeps its own tabs and panes. On macOS, a command that is running goes on while the app is closed, restarted or updated,
  and its terminal comes back in a tab of its project.
- With shell integration in zsh and bash, **Command History** lists past commands with their exit status, and long commands announce
  when they finish.
- **Export Output** shows the text with common secrets masked before saving it.
- Named environment profiles, saved SSH connections and `.gcode/tasks.json` keep a project's setup one command away.

## Make it yours

- Edit the theme's colors for light and dark, with contrast warnings, and import or export them.
- Rebind shortcuts and star favorite commands.
- Put a second editor group beside the first (a file, a terminal or a device) and maximize either one, or switch to **Zen Mode**.

## Devices and browser

- **iOS and Android beside your code.** Start a simulator or an emulator in the right panel or in a second editor group, touch and swipe
  it, record it, install an app or open a deep link ([device guide](apps/gcode-web/guide/devices.md)). Two devices can stand side by side. Touching an iOS simulator needs
  [AXe](https://github.com/cameroncooke/AXe), which the app offers to set up.
- **Built-in browser (macOS).** Open your local server next to a conversation, take a screenshot or mark up the page, and attach it to
  your message.

## Extensions

Features that not everyone needs are extensions with their own code, switched on and off in the Extensions view: one that is off has no
button on the rail. [Extension guide](apps/gcode-web/guide/extensions.md) · [How extensions work](docs/extensions.md)

| Extension | What it adds |
| --- | --- |
| **Automations** | Ready-made and scheduled assistant tasks. |
| **Notes** | Notes about the open project, kept on your computer, with pinning and search. |
| **Issues** | The issues of the open project's repository on GitHub, GitLab or Azure DevOps: list, search, create, edit, comment and close. |
| **Simulator** | Browse and start iOS simulators and Android virtual devices, and set up the Android emulator without Android Studio. |

A project can recommend extensions in `.gcode/extensions.json`; they are marked **Recommended** in the Extensions view.

## Start with the keyboard

| Shortcut | Action |
| --- | --- |
| `⇧⌘P` | Open the Command Palette |
| `⇧⌘O` | Start a new thread |
| `⌘T` | Open a terminal |
| `⌘P` | Go to a project file |
| `⇧⌘F` | Search in the project |
| `⌘J` | Toggle the terminal |
| `⌥⌘J` | Move the terminals to the next place |
| `⌥⌘Z` | Toggle Zen Mode |
| `⌘D` | Add the next occurrence of the selection (multiple cursors) |
| `⌘W` | Close the tab; unsaved files ask to save first |
| `⇧⌘G` | Open the repository on its hosting service |
| `⌘,` | Open Settings |

See the [full shortcut list](apps/gcode-web/guide/shortcuts.md).

## Privacy and help

[Privacy](apps/gcode-web/guide/privacy.md) · [Troubleshooting](apps/gcode-web/guide/troubleshooting.md)

## Platform support

The desktop app is validated on Apple Silicon with macOS 15 or later. Releases also package Linux x86-64 and AArch64 and Windows x86-64; the iOS simulator needs macOS. See the [support matrix](apps/gcode-web/guide/platforms.md) for archive names, test coverage, and update behavior.

## Run from source

On Apple Silicon with macOS 15 or later, install the Xcode Command Line Tools, Rust 1.100.1, Bun and Git. [Development setup](apps/gcode-web/development/index.md)

```sh
git clone https://github.com/cagatayldzz/gcode.git
cd gcode
bun install
bun run dev
```

## License

[MIT License](LICENSE). Fonts, icons and dependencies keep their own licenses; see [third-party notices](THIRD_PARTY_NOTICES.md).

<div align="center">
  <br>
  <a href="apps/gcode-web/guide/index.md">User guide</a> · <a href="docs/index.md">Architecture</a> · <a href="apps/gcode-web/development/index.md">Development</a> · <a href="AGENTS.md">Contributor conventions</a>
</div>
