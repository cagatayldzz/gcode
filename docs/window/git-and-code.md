# Git, code and debugging

The computer's terminal, history, project actions, the title and side bars, the Git tab and debugging. Part of the [window layout](../window-layout.md).

**Computer's terminal.** The rail's Terminal button (`show_full_terminal`) shows shells that start in the home folder and
belong to no project; they fill the window and leave the project's terminals and their place as they were.

In the Git panel, **History** is one of three views (**Uncommitted**, **Branch**, **History**); while a view with no change chosen is shown, the
main area asks for one. The open files keep their tabs over the main area there, and choosing one goes back to the files. The
Explorer's title names the project; the search is opened with its key or from the menu.

**Project actions** (`workspace/project_actions.rs`, `project_action_form.rs`). Commands saved for a project (in `projects.json`)
are offered by the button in a conversation's header (in the footer while one is being written); whose menu runs each in a terminal and changes, deletes and adds
them.

**Title band.** One control: the project's button and, after a divider while there are commits to push, their count (opens the Git tab's
**History**); the branch menu and syncing are in the Git tab. The path row over a
file ends with the *Wrap* switch for long lines; the row under it holds the cursor (opens *Go to Line*) and the problem counts
while there are any (opens the list) at the left, and the number of lines, the encoding and the line endings at the right. There is no bar under the window.

**Side panel** (`render_sidebar`). Right of the rail's buttons; extension
views show here too.
It is *plain workspace content, not a dock panel*, in a Kit `h_resizable` pane. `⌥⌘B` shows or hides it, keeping its view and width. Zen
mode leaves it out.

**Git tab** (`workspace/git_panel.rs`). The branch button (the branch menu) with the sync, list/tree and `…` buttons at its right; then
**Uncommitted**, **Branch** (a comparison with another branch) or **History**. Uncommitted lists the changed files with their added and
removed lines, each with a box, under a filter (only for a long list). Under the files, at the bottom of the panel, are the message and one main button:
**Commit & Push** (**Commit** without a remote) for the ticked files, with the other ways to commit in the menu beside it. Without a message nothing is committed: the button is disabled. With a clean tree the branch's next step takes their place: publish, pull or push, and no button when none is due.
A side of the comparison lists 50 commits and a button under them reads the next 50; the tabs count them all.
**History** lists the
commits without a graph (*Commit Graph* draws one), each drawn as in **Branch** on three lines: the author and age; the message; then a
merge mark and the short hash, with the tags, branch and push marks at the right and an arrow that shows whether its files are unfolded. A search field is over them and an always visible
scrollbar. A commit the pointer rests on for a moment has a card with its short hash and whole message fade in beside its row, level with the row's top. Commits not pushed yet come first under their own heading and are marked with an arrow. A commit unfolds into its files, on a card under it;
its actions are in the right-click menu. Lists scroll under the Kit's scrollbar (`components::scrolling_row`). A file or a commit chosen
there fills the editor's place.

**Debug panel** (`workspace/debug_panel.rs`). While a test is being debugged in the open project, a panel under the editor (below
the Problems panel) has the controls in its header and three columns: the call stack, the variables as a tree and the program's
output. The editor's gutter shows breakpoints, and the line the program stands on has a band. The window has the `Debugging` key
context while the panel exists, so the stepping keys do nothing otherwise. The session, its adapter and the breakpoints are
`ws-debugger`; breakpoints are kept in memory only and shared by all windows.

**Activity log panel** (`activity_panel.rs`, debug builds). *View → Toggle Activity Log* (`ToggleActivityLog`) shows a 280 px panel fixed over
the bottom of the workspace content, to the right of the rail. The workspace content keeps its size. The panel's own close
button does the same, and its top edge is a grip that drags the height. It lists the lines of `ws_activity` oldest first in the Kit's read-only `Editor` (so text can be selected and scrolled), following
the newest line while it is at the bottom; new lines wait while text is selected. Filters, Copy (the selection, else everything) and Clear.
