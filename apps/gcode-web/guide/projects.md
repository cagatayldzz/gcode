# Projects

Add an existing folder, clone a repository, or start a new project. Each project keeps its own Explorer state, editor tabs, and terminal sessions. Removing a project from the list leaves its folder on disk.

## Adding a project

Open the project menu in the title band and press **Add**, or open **File → Add Project…**. The selected project opens as soon as the operation finishes.

| If you have… | Choose |
| --- | --- |
| Folders on this Mac | **Import**, then select one or more folders. All of them are added and the first one opens. |
| A repository URL | **Clone**, then enter the URL and choose a local location. |
| A repository in a connected account | **Clone → Browse my repositories…**, then select the repository to fill in its URL. |
| A project you want to start from scratch | **New**, then enter a name and location. The app creates a folder and an empty Git repository on `main`. Choose a location where that folder name is available. |

Use **Load more** to fetch the next page of repositories. The filter searches the repositories already loaded.

Cloning uses a [connected account](./accounts.md) when its host matches the repository. Otherwise it uses your SSH key or Git credential helper. If authentication fails, the dialog shows Git’s error.

## Switching projects

Choose a project in the project menu of the title band, or press `⇧⌘P` and type its name. The menu has a search field and lists
**Favorites** first, then the other projects. A project whose remote belongs to a connected account also shows how many issues are open.

![Switching from project A to project B restores B’s explorer, editor tabs and Git summary while A’s shells keep running.](../static/images/project-switching.svg)

Everything in the window belongs to the open project: the Git summary, the folder tree (with the folders you had opened and the
file you had selected), the file in the editor, the commit message you were typing and the terminals. A dev server running in project A is still running when you come back to it.

A push, pull, commit or branch change that is still running when you switch finishes in the project it started in: its result is
announced by a notification that names the project, for example
*Pushed origin (gcode).* Its progress shows only while that project is open.

If a project's folder disappears (deleted in Finder, by a command, by another app), gCode removes it from the list on its own, at the
next start, when the window comes to the front, and every few seconds, and tells you which one it removed. A folder that cannot be
read (no permission, an unmounted disk) is **not** counted as deleted.

## Favorites and project settings

In the project menu, the star on a row adds the project to your favorites or removes it, and the gear that appears on the row opens
**Project settings**.

**Project settings** holds the project's icon and name, its [tool servers and instruction files](./assistants.md#tool-servers-and-instructions),
resetting it to the defaults and removing it from the list. Removing a project leaves its files on disk.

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

## Several folders in one window

**Add Folder to Window**, in the command palette and the Explorer's menu, shows another folder beside the project's. The Explorer
gives each folder its own heading with its branch and number of changes, and Go to File, project search and replace cover all of
them. The project stays what terminals, threads, trust and the Git tab belong to; **Open as Project** in a heading's menu gives a
folder its own. **Remove Folder from Window** takes it away again. The added folders are remembered for the project.
