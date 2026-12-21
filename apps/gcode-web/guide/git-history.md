# Git: History

Open **Git** and select **History** to review the current branch’s commits, grouped by age, with those not pushed yet first and marked; search them or show only the unpushed ones. Right-click a commit for its actions. Select a commit to unfold the files it changed (**Open commit** shows it whole), select a file to see its message and diff (double-click opens the file itself; the menu beside the path moves between the commit’s files), or choose **Branch** at the top of the panel to compare with another branch. The newest commits come first. Select **Load 50 more commits** or scroll to the end to see the next page.

![The History panel can compare branches. An up arrow marks an unpushed commit and tags appear on the right.](../static/images/history-panel.svg)

Each row is one commit on its lane, with the subject, the author and its tag. The commit that is checked out shows the branch name, and a cloud marks the newest commit the remote has. Hover a row for its id and time.

## A commit in the main area

Choosing a commit shows it in place of the editor:

- its **subject**, and its **message** in a fixed-width scrolling box (the button beside the subject unfolds it to most of the window and
  writes out the author's e-mail, the full id and the added and removed lines);
- the author and any co-authors (from `Co-authored-by:` lines), the short id and the `+` / `-` totals;
- the **files it changed** on the left and the **diff** of the chosen one on the right. **Double-click** a file to open the file itself
  in the editor, with the Explorer (the file as it is on the disk now; a file that no longer exists shows a notification).

The first commit is shown when you open the tab. The editor tabs come back when you return to Changes or another sidebar tab.

## The commit menu

Right-click a commit:

| Item | Does |
| --- | --- |
| **Revert Changes in Commit…** | Asks, then adds a **new commit that undoes** this one. Nothing is rewritten. A merge commit is reverted against its first parent. |
| **Create Branch from Commit…** | Asks for a name, creates a branch at that commit and switches to it. |
| **Cherry-pick Commit to ▸** | Lists your other local branches. Choosing one switches to it and copies the commit onto it. Only a commit with one parent can be cherry-picked. |
| **Reset to This Commit ▸** | Moves HEAD to the selected commit after confirming the reset mode. |
| **Undo Commit…** | Only the **last** commit, and only while the remote does not have it. It goes back like `git reset --soft`: the changes return to Changes and the message to the commit box. The **Undo** button under the commit button does the same for the last commit while it waits to be pushed. |
| **Create Tag…** | Adds a lightweight tag to the commit. It stays local until you push it. |
| **Copy SHA** | Copies the full commit id. |

:::info[Safe by design]

Revert and cherry-pick need a clean working tree. If either one hits a **conflict**, gCode aborts it, puts you back on the branch you
started on and tells you which files conflicted. **Nothing is left half done.**

:::

```text
 revert / cherry-pick
   ├─ working tree dirty?    → refused ("Commit or discard your changes before …")
   ├─ success                → new commit, history reloads
   └─ conflict               → git <revert|cherry-pick> --abort
                               switch back to the original branch
                               "… conflicts in a.txt. Nothing was changed."
```

## Resetting to a commit

Right-click a commit and choose **Reset to This Commit**. The confirmation shows the current branch and target. A reset moves local
history. For a published commit that needs to be undone, **Revert Changes in Commit…** creates a new commit on top of it.

| Mode | Staging area | Working files |
| --- | --- | --- |
| **Soft Reset** | Preserved | Preserved |
| **Mixed Reset** | Reset to the selected commit | Preserved |
| **Hard Reset** | Reset to the selected commit | Tracked files reset. Obstructing untracked or ignored files can be removed. |

## Comparing branches

Above the list, **Select Branch to Compare…** lists the other branches as the branch menu does: the default branch, your **Favorites**, the five
**Recent Branches** (newest commit first), then all the **Other Branches** (local and remote), also newest first. Each shows how many commits it is **behind (↓)** and **ahead (↑)** of the current branch. Type to
narrow the list; Enter takes the first match.

Choosing a branch shows two tabs:

| Tab | Shows |
| --- | --- |
| **Behind (n)** | The commits of that branch the current one does not have. |
| **Ahead (n)** | The commits of the current branch that one does not have. |

Each list shows up to 300 commits (the number in the tab is the real count). Click a commit to see it in the main area. While the other
branch is ahead, **Create a merge commit** merges it — see [Merging](./git-branches.md#merging). The cross in the field goes back to
the plain History list.
