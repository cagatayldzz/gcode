---
slug: /guide/
---

# Getting started

Open a project, edit a file, run a command, and review your changes in one macOS window. Each project keeps its own editor tabs and terminal sessions when you switch to another one.

## Install

The macOS installation below requires an Apple Silicon Mac running macOS 15 or later. See [platform support](./platforms.md) for Linux and Windows archives and their validation status.

1. Download the latest macOS ZIP from [GitHub Releases](https://github.com/cagatayldzz/gcode/releases/latest).
2. Unzip the download and move the app to **Applications**.
3. Open the app. To check for a newer release later, go to [**Settings → About**](./settings.md#updates).

The release is signed and notarized. To build from source, follow the [development setup](../development/index.md).

## Your first five minutes

1. Open the project menu in the title band and press **Add** (or **File → Add Project…**). Choose **Import** to open an existing folder, **Clone** to download a repository, or **New** to create a project. See [adding a project](./projects.md#adding-a-project) for clone credentials and folder options.
2. Double-click a file in **Explorer** to keep its tab open, or press `⌘P` to find it by name. Edit the file and press `⌘S` to save.
3. Press `⌘J` to open the terminal in the project folder. `⌥⌘J` moves it between the right of the editor, below it and the whole area.
4. Choose **Git** on the rail. On the **Uncommitted** tab, click the edited file to review its diff, tick the files you want in the commit, write a message, and click **Commit & Push** (**Commit** without a remote). See [committing changes](./git-changes.md#committing) for partial staging and other options.
5. Press `⇧⌘P` whenever you need to find a command by name.

## The window at a glance

| Area | What you can do there |
| --- | --- |
| **Title band** (top) | The project button opens the menu of projects (favorites first), the branch button beside it opens the branch menu, and a count shows the commits waiting to be pushed. The open files have their tabs here. |
| **Rail** (left edge) | **Inbox** (issues and pull requests of every project), **Activity** (conversations with assistants in every project), **Code** (the folder tree and editor), **Git** and **Terminal** (shells that belong to no project), then **Extensions** and the buttons of the extensions you switched on. Your profile's mark at the bottom holds the profiles and **Settings**. |
| **Side panel** | The folder tree, the Git views or the list of threads, depending on the button chosen. Drag the divider to resize it; `⌥⌘B` hides it. |
| **Command palette** (`⇧⌘P`) | Find a project or run any command. |
| **Main area** | A file, a diff, a conversation or a terminal. |

## Where to go next

| I want to… | Read |
| --- | --- |
| Organize several repositories or keep work and personal projects separate | [Projects and profiles](./projects.md) |
| Edit side by side, format a file, or search across a repository | [Explorer & editor](./editor.md) and [Search & navigation](./search.md) |
| Work with a coding assistant and approve what it changed | [Assistants](./assistants.md) |
| Run a project script | [Terminals](./terminals.md) |
| Review, commit, or sync my changes | [Changes & commits](./git-changes.md), [History](./git-history.md), and [Branches, sync & merging](./git-branches.md) |
| Connect a hosting account | [Accounts](./accounts.md) |
| Try an app on a simulator or emulator | [Devices](./devices.md) |
| Switch features on or add one | [Extensions](./extensions.md) |
| Know what is stored and what leaves this computer | [Privacy](./privacy.md) |
| Fix something that does not work | [Troubleshooting](./troubleshooting.md) |
| Share editor settings and tasks with my team | [The project folder](./project-folder.md) |
| Customize the workspace or look up a key binding | [Settings](./settings.md) and [Keyboard shortcuts](./shortcuts.md) |
