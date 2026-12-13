# Projects

Add an existing folder, clone a repository, or start a new project. Each project keeps its own Explorer state, editor tabs, and terminal sessions. Removing a project from the list leaves its folder on disk.

## Adding a project

Open **File → Add Project…** or click **+** in the title bar. The selected project opens as soon as the operation finishes.

| If you have… | Choose |
| --- | --- |
| A folder on this Mac | **Import**, then select that folder. |
| A repository URL | **Clone**, then enter the URL and choose a local location. |
| A repository in a connected account | **Clone → Browse my repositories…**, then select the repository to fill in its URL. |
| A project you want to start from scratch | **New**, then enter a name and location. The app creates a folder and an empty Git repository on `main`. Choose a location where that folder name is available. |

Use **Load more** to fetch the next page of repositories. The filter searches the repositories already loaded.

Cloning uses a [connected account](./accounts.md) when its host matches the repository. Otherwise it uses your SSH key or Git credential helper. If authentication fails, the dialog shows Git’s error.

## Switching projects

Choose a project from the **project menu** at the left of the title bar, or click one of the favorite projects shown as tabs.

![Switching from project A to project B restores B’s explorer, editor tabs and Git summary while A’s shells keep running.](../static/images/project-switching.svg)

Everything in the window belongs to the open project: the Git summary, the folder tree (with the folders you had opened and the
file you had selected), the file in the editor, the commit message you were typing and the terminals. A dev server running in project A is still running when you come back to it.

A push, pull, commit or branch change that is still running when you switch finishes in the project it started in: its result is
shown in that project's tab (the ↑ mark goes away when the push ends), and its notification names the project, for example
*Pushed origin (gcode).* Its progress shows only while that project is open.

If a project's folder disappears (deleted in Finder, by a command, by another app), gCode removes it from the list on its own, at the
next start, when the window comes to the front, and every few seconds, and tells you which one it removed. A folder that cannot be
read (no permission, an unmounted disk) is **not** counted as deleted.

## What is waiting in a project

Beside each project in the menu, two marks can appear:

| Mark | Meaning |
| --- | --- |
| ↑ arrow | Commits are waiting to be pushed: the branch is ahead of its remote, or was never published while the repository has a remote. |
| ● blue dot | Files have uncommitted changes. |

They are read when the menu opens and kept up to date while it is open. A project's tab is updated the moment you leave it and when its own
push, pull or commit ends.

## Favorites and categories

- **Favorites** — press the star at the left of a project in the menu (it appears while the pointer is on the row). Favorites are listed
  first, under **Favorites**, are not repeated under their category, and also become tabs in the title bar.
- **Categories** — group projects under headings in the menu. Projects without one are listed under **No category**. A category that
  loses its last project goes away, unless you created it yourself: a category you named stays until you delete it.

The sort button beside **Add** in the menu opens **Settings → Projects**, where you manage both.

### The Projects page

| You can | How |
| --- | --- |
| Add a category | **New category** (top right) asks for a name. |
| Move a project | Drag a row by its grip: onto a category title to put it in, onto **No category** to take it out, onto another project to put it right before that one. |
| Per project | **Name, icon and color**, the category menu, **Move up / down**, and **Remove from gCode** (asks first; its terminals stop, the folder and files stay). |
| Per category | **Rename**, **Move up / down**, **Fold / unfold** in the menu, and **Delete** (the projects stay). |

The top of the same page holds the projects folder (where new and cloned projects go) and **Add all**, which adds every Git repository
directly inside that folder at once.

## Project settings

The folder-gear button in the activity bar opens the settings of the open project. They fill the area like the terminals do; click the
button again, or Explorer, Git or the terminal button, to leave.

| Page | Does |
| --- | --- |
| **General** | **Display name** replaces the folder's name in the menu and Explorer. Clearing it goes back to the folder's name. When the name differs from the folder's, **Also rename the folder on disk** renames the folder too (terminals restart, open files close, unsaved files block it). **Git remote** holds the address of the remote; edit it by hand when the repository moves. |
| **Appearance** | **Color** tints the avatar and fills it while the project is open; **Icon** shows one of 20 icons instead of the first letter. **Default** and **Aa** go back to the theme's blue and the first letter. |
| **Index** | Shows the saved list of the project's files that searching starts from: status (ready, out of date, not made yet), file count, size, when it was made and where it is kept. **Rebuild index** walks the project again; **Delete index** removes the saved one. |
| **Remove project** | Takes the project out of gCode. The folder stays on disk. |

### Renaming the repository with the project

When the remote of the project belongs to a service a [connected account](./accounts.md) serves (GitHub, GitLab or Azure DevOps) and you
change the display name to something other than the repository's name, **General** also offers **Also rename the repository on &lt;service&gt;**
(ticked by default). On **Save**:

1. a dialog asks first — *"owner/old will be renamed to new on GitHub…"* — because it changes the repository for everyone who uses it;
2. the repository is renamed on the service (the service may adjust the name, for example GitHub turns spaces into hyphens);
3. only when that worked, the project's remote address is updated to the new name (HTTPS and SSH forms alike) and the rest of the settings are saved.

If the service refuses, nothing is changed and the message names what the token lacks: renaming needs permission to administer the repository (GitHub: **Administration: Read and write** on a fine-grained token, or the `repo` scope on a classic one). Change the token's permissions, or connect the account again in **Settings → Accounts**, then save again. The option
is hidden while you are editing the remote address by hand.

**Save changes** sits under the fields of the General and Appearance pages and is available once something changed. Enter in the name field also saves. There is no bar at the bottom of the view; leave it with the project settings button of the activity bar.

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
