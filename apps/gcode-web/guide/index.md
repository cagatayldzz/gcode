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

1. Press the folder button above the projects. Choose **Import** to open an existing folder, **Clone** to download a repository, or **New** to create a project. See [adding a project](./projects.md#adding-a-project) for clone credentials and folder options.
2. Double-click a file in **Explorer** to keep its tab open, or press `⌘P` to find it by name. Edit the file and press `⌘S` to save.
3. Press `⌘J` to open the terminal in the project folder. To keep the terminal and editor visible together, press `⌥⌘J` to dock the terminal below the editor.
4. Open **Git → Changes** in the side panel. Click the edited file to review its diff. Select the files you want in the commit, enter a summary, and click **Commit**. See [committing changes](./git-changes.md#committing) for partial staging and other options.
5. Press `⇧⌘P` whenever you need to find a command by name.

## The window at a glance

![The editor occupies the main area.](../static/images/window-layout.svg)

| Area | What you can do there |
| --- | --- |
| **Title band** (top) | A button to add a project, and your favorite projects with the open one. A project's button lists its conversations; right-click it for its actions. |
| **Profile avatar** (over Settings) | Switch profiles. |
| **Activity bar** | **Activity** lists the conversations with assistants in every project by status (Draft to Done), which you can set from a card. Also open the terminals and extensions. **Settings** sits at the bottom. |
| **Projects** (left) | Your projects with their conversations, and **Threads**, conversations that belong to no project. |
| **Side panel** (left) | **Code** and **Changes** on the rail switch between the files and the repository. Drag the divider to resize it; `⌥⌘B` hides it. |
| **Command palette** (`⇧⌘P`) | Find a project or run any command. |
| **Main area** | Edit a file, review a diff, or work in a terminal. |

## Where to go next

| I want to… | Read |
| --- | --- |
| Organize several repositories or keep work and personal projects separate | [Projects and profiles](./projects.md) |
| Edit side by side, format a file, or search across a repository | [Explorer & editor](./editor.md) and [Search & navigation](./search.md) |
| Run a project script | [Terminals](./terminals.md) |
| Review, commit, or sync my changes | [Changes & commits](./git-changes.md), [History](./git-history.md), and [Branches, sync & merging](./git-branches.md) |
| Connect a hosting account | [Accounts](./accounts.md) |
| Share editor settings and tasks with my team | [The project folder](./project-folder.md) |
| Customize the workspace or look up a key binding | [Settings](./settings.md) and [Keyboard shortcuts](./shortcuts.md) |
