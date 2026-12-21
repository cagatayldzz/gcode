# Projects

Add an existing folder, clone a repository, or start a new project. Each project keeps its own Explorer state, editor tabs, and terminal sessions. Removing a project from the list leaves its folder on disk.

## Adding a project

Press the folder button above the projects, or open **File → Add Project…**. The selected project opens as soon as the operation finishes.

| If you have… | Choose |
| --- | --- |
| A folder on this Mac | **Import**, then select that folder. |
| A repository URL | **Clone**, then enter the URL and choose a local location. |
| A repository in a connected account | **Clone → Browse my repositories…**, then select the repository to fill in its URL. |
| A project you want to start from scratch | **New**, then enter a name and location. The app creates a folder and an empty Git repository on `main`. Choose a location where that folder name is available. |

Use **Load more** to fetch the next page of repositories. The filter searches the repositories already loaded.

Cloning uses a [connected account](./accounts.md) when its host matches the repository. Otherwise it uses your SSH key or Git credential helper. If authentication fails, the dialog shows Git’s error.

## Switching projects

Press `⇧⌘P` and type the name of a project. The **Projects** column beside the rail lists your projects, each with its conversations under it, and **+** on a
project's row starts a new one.

![Switching from project A to project B restores B’s explorer, editor tabs and Git summary while A’s shells keep running.](../static/images/project-switching.svg)

Everything in the window belongs to the open project: the Git summary, the folder tree (with the folders you had opened and the
file you had selected), the file in the editor, the commit message you were typing and the terminals. A dev server running in project A is still running when you come back to it.

A push, pull, commit or branch change that is still running when you switch finishes in the project it started in: its result is
announced by a notification that names the project, for example
*Pushed origin (gcode).* Its progress shows only while that project is open.

If a project's folder disappears (deleted in Finder, by a command, by another app), gCode removes it from the list on its own, at the
next start, when the window comes to the front, and every few seconds, and tells you which one it removed. A folder that cannot be
read (no permission, an unmounted disk) is **not** counted as deleted.

## Categories

Group projects under headings in **Settings → Projects**.

### The Projects page

| You can | How |
| --- | --- |
| Add a category | **New category** (top right) asks for a name. |
| Move a project | Drag a row by its grip: onto a category title to put it in, onto **No category** to take it out, onto another project to put it right before that one. |
| Per project | **Name, icon and color**, the category menu, **Move up / down**, and **Remove from gCode** (asks first; its terminals stop, the folder and files stay). |
| Per category | **Rename**, **Move up / down**, **Fold / unfold** in the menu, and **Delete** (the projects stay). |

The top of the same page holds the projects folder (where new and cloned projects go) and **Add all**, which adds every Git repository
directly inside that folder at once.

## Favorites and project settings

Right-click a project in the column to start a conversation, add it to or remove it from the favorites, open its
**Project settings…** or remove it. A conversation starts in a new worktree with a branch of its own (the default) or in the project's
folder.

Where the assistant supports it, the conversation is shown as messages rather than a terminal: you are asked before it uses a tool you
have not allowed, and can stop it. The project must be trusted. A project's conversations are listed under its button until you
delete them.

**Project settings** holds the project's icon and name, and removes the project from the list.

## Profiles

A **profile** is a separate set of projects, settings and connected accounts, like a browser profile. Each window shows one profile;
windows of the same profile share their settings, windows of different profiles do not.

- The **Profiles** menu lists every profile with a check beside the one the window in front shows. Choosing one brings its window
  forward or opens one. A profile can have only one window.
- The Dock menu lists the profiles too.
- **Settings → Profiles** shows each profile as a card: its avatar, how many projects and connected accounts it holds, and a mark for
  **This window**, **Open** (a window of it is open) and **Default**. **Open** or **Switch to** brings its window forward.
- **Add Profile…** and **Settings → Profiles** create, rename and delete profiles. A profile with an open window cannot be deleted.
- Tokens of a non-default profile live in their own Keychain entries, so accounts are never shared between profiles.

The default profile keeps its files directly in the data directory; others live in `profiles/<id>/`
(see [Persistence](../../../docs/persistence.md)).
