# Window layout

One `Workspace` entity renders one window. This page explains how the pieces are composed and which state decides what is shown.

```text
 ┌────┬──────────────────────────────────────────────────────────────────────────┐
 │ ● ●│ project filter │ title band: tabs, page header, tools        TOOLBAR_HEIGHT│
 ├────┼───────────────┬──────────────────────────────────────────────────────────┤
 │ ◎  │ Explorer, Git │  DockArea ── EditorPanel                                  │
 │ ▦  │ or the        │   or ChangeView / CommitView / AllChanges                 │
 │ ⑂  │ sessions      │   (a second editor group: files, terminals, a device)     │
 │ ▸  │               │                                                           │
 │ ◉  │ SIDE PANEL    │                                                           │
 │ ⚙  │ one width     │                                                           │
 └────┴───────────────┴──────────────────────────────────────────────────────────┘
```

This page covers the sidebar, the title band, the sessions list and the project card. The other parts have pages of their own:

- [Conversations](./window/conversation.md): starting, writing and reading a conversation.
- [Panels and terminals](./window/panels.md): the second group, the panel beside a conversation, the drawer, the browser and the areas that take over the window.
- [Git, code and debugging](./window/git-and-code.md): the computer's terminal, history, project actions, the title and side bars, the Git tab and debugging.
- [Devices](./window/devices.md): the Simulator extension's device list and device panes.
- [Settings, projects and usage](./window/settings.md): settings, project dialogs, assistant updates and the usage figures.
- [Appearance and accessibility](./window/appearance.md): sizing, themes, keyboard use and layouts.

## The pieces

**Left sidebar.** One column from the top of the window to the bottom (`TITLE_BAR_INSET`, `sidebar_edge`): the window buttons and the
project filter at its top, the rail's buttons down its left edge (`render_project_rail`) and the view of the selected button beside them.
The buttons are Activity, Code (the Explorer and the editor), Git, Issues & PRs, Terminal, then Extensions with the enabled extension shortcuts (Automations, Notes);
at the bottom the update badges (the assistant programs', then the app's own), the profile's mark (a menu of profiles, *Manage Profiles…*, Settings and, outside the default profile, *Log out*), with a
warning badge while an account needs attention. The views with a column have the same width (`sidebar_width` in `preferences.json`, saved when a drag
ends), so widening the column in one widens it in the others.

**Notification center** (experimental, `workspace/feed.rs`; off until switched on under Settings → Experimental). A button
beside the project switcher in the title band with the count of new entries. Its list logs issues and pull requests that are new or
changed (taken from each refresh of Issues & PRs, so it covers the same repositories and only open items; what a repository holds the
first time counts as known) and conversations whose turn ended or was interrupted. Each has one entry, moved to the top when
something new happens to it. An item opens in the browser, a conversation in the window.

**Issues & PRs** (`inbox.rs`, `inbox/`, `workspace/inbox.rs`). A rail page over the whole main area, under Git on the rail: the issues and pull requests
of every project whose remote a connected account serves. At its left is a column laid out like the thread list, with the one width of
the sidebar: the search field with its funnel (`inbox/filter_menu.rs`, what the choices let through in `inbox_filter.rs`), whose panel is
the thread column's (`filter_panel.rs`): *Assigned to me*, the provider (with several connected services), the statuses, the age, the
types, the projects and, while a choice differs from the default, *Clear filters*; a row with *Refresh*, *Mark all as read* and
*Add connection*; and the tabs *Open*, *Closed* and *All*, which are sets of states. Below them is one card for each item
(`inbox/list.rs`): its state, project and last change; its title; its number, labels, comments, status and a button that opens the item's
conversation or starts one. A click on a card shows the item beside the column (comments, a comment field, and for a GitHub pull request
its changes and checks); while none is chosen, that side says to choose one.
The column shows 25 cards and a button that adds the next 25; a new search or filter starts over, and *Mark all as read* still covers every
listed item. It is ordered by the last change, under the headings the History list, the Automations list (below *Running*, by the
latest run) and the compare list of branches share (`time_periods.rs`): the five newest under *Recent*, the rest under *Today*,
*Yesterday*, *Last 7 days*, *Last 1 month*, *Last 3 months* and *Older*.
⌘ clicks pick several cards, and *Start conversations* of their right click starts
one for each and sends it at once (`start_each_about`), with the assistant and choices a new conversation would offer; closed items
and those that have one are left out.
The services are asked 15 seconds after the window opens, every five minutes after that and when the page is opened or refreshed; the
rail shows a dot while an open item changed since it was seen. *Open in new session* does not type the item into the message box: it is kept beside the draft (`TaskContext`), shown as a
strip over the box that a cross removes, and leads the first message when the conversation starts, which links it to an issue.
An item whose address a conversation's first message names (`linked_addresses`, issues and pull requests) is linked to it: its card
gets a button, and the chosen item *Open session* in place of *Open in new session*, also once the item is closed. The link is read
from the conversations, so nothing more is stored; deleting the conversation brings *Open in new session* back.

**Automations** (`automations_page.rs`, `workspace/automations.rs`). A rail page over the whole main area, without the session list, shown while the Automations extension is on.
Each run's prompt ends with a note (`automation_claims.md`) that lists the issues other conversations of the project are on and asks the run to name the ones it
takes (`Claimed issues: #N`). A run of a task that solves issues changes nothing itself: it picks up to 5 close issues, one line each
(`Issue group: #N — title`; only duplicates share a line), and the app opens one conversation per line (`workspace/automation_groups.rs`, `automation_group.md`).
The run lasts until those have finished their turns, and its line lists the issues of all of them and, once clicked, their conversations. Issues are held until their conversation
is archived, discarded or deleted. A time that comes while a repeating automation's run is still going is skipped, and the next run starts
at a scheduled time. The note also asks for a name (`Title: …`), which replaces the automation's name as the conversation's title and names
its line on the page. At the end a run names what it solved (`Solved issues: #N`), and its line lists those and the ones it took and has not solved.
Beside the chosen one's facts, the usage meter of the message box shows the limits of the account its runs use; its popover chooses that account, and with it the agent. Until then they use the one new conversations use, and a run whose chosen account was removed fails.
**Solved issues** (`ws-conversation`'s `solved_issues.rs`, `workspace/solved_issues.rs`). The numbers on a reply's `Solved issues:` line, in
any conversation, are linked to it; claimed ones are not. Once its work is on `origin`'s default branch the app comments the commit under each and
closes it through the hosting service's API, without asking an assistant. A push of the app's own, a merge it made, or a later move of that branch
(a push from the Git panel or a terminal) triggers this; the first look at a conversation only notes where the branch is, so opening the app closes
nothing. A card under the latest answer that names them shows each issue as waiting, closed or in error, with a button to close or retry; it scrolls with the messages. The state is saved in the
conversation (`solved`). A repeat writes no second comment that names the same commit, and an issue closed by someone else is left as it is.

A run is claimed once per due time, never overlaps the run before it, is tried up to three times when its turn fails, and is kept in a short history. The page lists the profile's
saved ones at the left, in a column laid out like the thread list (a search by name, then rows grouped as running, scheduled,
paused and completed, each with its project and next run), and shows the chosen one's instructions and runs beside it, with a panel at the right of them
for what can be done with it (run, edit, delete, switch) and its project, schedule, next run and usage meter; while a run is followed, its panel takes that place and those move above the instructions. An editor there writes and changes them, with
the task at the left and, in a fixed column at the right, who runs it and when, with a preview of the next run. A new one can be filled from the ready-made tasks of
`assets/automations.json`, shown as cards in the editor and, while no automation is chosen, in the page's introduction, where a card opens the editor filled from it. The conversations of runs are listed among the threads (the Activity list) like any other, also once they are over, but
are never in that button's count. Their lines
on this page show them in a panel at the right, where the run goes on as it is watched (the conversation without its header and usage meter, under a row that opens it in full or closes the panel); the ones too old to be kept in the history follow as earlier runs, and the rail button counts those that wait
for the user. With the automation deleted or the extension off they are threads like any other. A run the user starts from the page opens in that panel, a
scheduled one leaves the window as it is. In a project not agreed to yet, a run the user starts asks first, while a scheduled or remote one is noted as failed. Every window looks at the schedule once a minute and starts nothing while the extension is off.
A deleted automation is recorded in the profile's preferences (`agents.deleted_automations`: id, name, time). Saving, reading and the
minute's look at the schedule apply that record, so another running copy of the app that still holds the automation cannot bring it back.

**Title band** (`TOOLBAR_HEIGHT`). The part right of the sidebar's edge is drawn by the window from what the page offers: the editor's tabs with
the split, bottom-terminal and maximize buttons (`editor/tab_actions.rs`), a diff's or a conversation's header (`band_slot`), or the second
group's tabs. Dragging an empty part moves the window. A page that fills the window from its top (the computer's terminal, the window of a
new conversation) is drawn over the band through `terminal_overlay`, opaque, so that nothing of the band shows through.

**Activity** (`workspace/activity.rs`). The rail button opens the window of a new conversation in the project of the list's filter, else in the open one, without changing its branch; a second click stays there and returns the keyboard to the message box. There is no page of its own. The sidebar and the count on the rail button take only the sessions of the profile's projects (those the project menu lists) and those of no project; conversations and drafts are saved in folders all profiles share, so this is what keeps another profile's out. The sidebar lists these sessions as cards (`navigator_sessions.rs`) with a search
field and a new-thread button. Two project buttons work independently: the one in the band chooses the open project, which the code and Git
views show, without changing the page the rail shows (a window of a new conversation follows the choice); the funnel beside the new-thread
button (in the row under the search field, with the funnel and the new-thread button at the right, the funnel's menu opening downward) (the accounts' limits are not here: their meter stands in the row under the message box, right of the branch, with the logo, 5-hour bar and shares of the selected agent only, and its popover, which opens upward, lists every connected agent's accounts, with one **Add account…** that asks for which agent; `workspace/status_footer.rs`) only limits this list and leaves the open project alone: its menu has a box to tick for each project (several can be ticked, shown as overlapping avatars), no search and no Add. The search field is a row of its own with a line under it (`workspace/thread_search.rs`: it finds a thread by its title, project, branch, the messages and answers in it and what the tools were used on, such as file names; a draft by its text), with the filter at its end (`workspace/session_filter.rs`): a panel drawn like the project menu, with *Archived*, which lists the archived conversations instead of the active ones; the statuses, several of which can be chosen; how long ago a thread began (all time, today, the last 7 or 30 days); and the assistants of the threads, all chosen until one is taken out. It stays open while choices are made, until a click outside or Escape, and its icon is tinted while a choice is in force. "No project" lists the conversations that belong to none (the new-conversation window offers it too). Every conversation is in the one list: after the pinned ones, those whose turn still runs (at work, or waiting for an answer) stand under *Working*, the others not done under *Recent* whatever their age, and the done ones under *Today*, *Yesterday*, *Last 7 days* and *Older* by the day they began. Within a group the latest begun is on top (a conversation by its first message, a draft by when it was first written, a terminal by when its pane was made), so a row keeps its place within its group and only changes group when its turn starts or ends (a pinned one stays put); a conversation's card can be set to one line with *Detail* in its menu (off by default, kept with the conversation), which leaves the status icon, the title, the pin and the last update; otherwise each card has three lines, laid out like an item of the inbox: the icon of its status (nine dots lighting in turn while at work, a warning while a permission is asked, a spinner while a git step such as *Commit & push* is on its way) and its project's name with the last update; its title; and its project's letter with its branch and changed lines and, at the right edge, chips for its pull request and for the word that asks for attention; no line parts the cards. Only the ten latest begun done threads have a row (and the open conversation, wherever it stands); **Show more** under the list adds ten. The headings are plain labels over a line (`workspace/thread_groups.rs`): the groups are always open and have no menu. The list scrolls under the Kit's scrollbar (`components::scrolling_row`). Archiving a conversation shows a notification with an Undo button for a few seconds. An empty list says why and offers a new thread; the new-thread button opens the conversation in that
project, else in the open one. Pictures dropped on the window of a new conversation wait above its text as thumbnails. A click on a card opens the
conversation.

The status follows from what happens to a conversation,
with one choice left to the user. A message that was written but not sent is a **Draft**. Apart from that there are five statuses to see
and filter by (`Status::shown`): **Working** while the assistant is busy; **Waiting for you** while it asks for permission; **Review** while changed
code waits for the user and while a pull request waits to be merged; **Open** for talk that changed no code; and **Done** for work that was merged or
taken back. Talk is **Done** only when the user says so: the status mark in the header is then a menu of **Open** and **Done** (**Review** and
**Done** for work that was not merged). A done card says **Merged**, **Unmerged** (marked done while its work never reached the base) or
**Discarded**. The finer state behind
**Review** still decides what comes next: approving changed code pushes its branch and opens a pull request, and a second approval merges it.
A new message starts over. What a turn changed is told by looking at the folder after each tool call
(`workspace/folder_claims.rs`, `ws-git`'s `claims.rs`): a tool that names its file takes the changes in that file, a command takes all that nobody
has taken yet. A command that finishes while another conversation's tool still runs in the folder takes nothing: the changes wait for the tool that finishes
last. An edit made by hand, or by another conversation whose tools all finished in the meantime, counts for that command, since nothing tells them apart.
A conversation has no branch until the user creates one for it with **Create Branch** in the header's Git menu (`workspace/work_branches.rs`,
`ws-git`'s `work_branch.rs`); no name is chosen, kept or shown before that. The new branch is made at the checked-out commit without switching to it.
**Commit** and **Create pull request** of work that has no branch are refused with a message that says how to create one.
**Commit & push** of such work goes to the checked-out branch instead, after the same confirmation: it commits the ticked files
there and pushes it, never by force, opens no pull request and records no branch for the conversation, which is then **Done**
(`workspace/push_work.rs`).
The panel beside the conversation lists it under *Repository*; a click, or **Edit…** in its menu, changes the name (renaming the Git branch when it
has commits), and the next message tells the assistant. A name that another branch or conversation has is refused.
With *Commit each turn to its branch* (Settings → Commits, off by default) a turn's work is committed there when it ends and waits for approval. From a file
that several conversations changed only the conversation's own lines are taken. When a change builds on lines the branch does not have, or may hold a
secret, nothing is committed and a notification offers a dialog, in which such files are committed whole. When no message can be written, nothing is committed and a notification says why;
text from the conversation never becomes a commit or pull request message. There are two approvals. **Commit & push** first asks to confirm, listing the files that are still uncommitted, then commits what is left, pushes the branch to `origin` and opens a
pull request into its base, titled by the branch's commits rather than the conversation (or takes the open one of that branch). **Merge pull request** has the hosting service merge it, as one commit where the
repository allows it, and only if the branch is still at the pushed commit. Apart from **Commit & push** without a branch, the app never commits to the local base, and it checks out no branch: other
conversations work in the same folder. Once work is committed to its branch it is taken out of the folder, which then shows the base without it (`ws-git`'s `set_work_aside`), so that it does not end up in other branches; the card counts it and the panel's diff lists it from the branch (`ws-git`'s `thread.rs`). **Push to branch…** in the header's git menu sends it without a pull request (`workspace/push_work.rs`) to any number of branches, ticked in a searchable list laid out like the branch menu (the base is ticked at first) or named anew, after a second dialog that lists them. The base is pushed last, and not at all when another branch failed, and work that reached its base is **Done**. In the folder, edits that overlap it or are staged are left as they are. The next message of that conversation brings the work back first (`workspace/pull_request_work.rs`). A merge the service refuses because of conflicts with the base on `origin` shows a **Fix** button: the conflicting files are written to `.merge-conflicts/`, the conversation's assistant combines them, and the app commits the result to the branch and pushes it, after which **Merge pull request** is pressed again. A pull request with failed checks is not merged, and the notification naming them has a **Fix** button too, which asks the conversation's assistant to fix them. When the app merged by itself it brings the checked-out base up to `origin` (`ws-git`'s `fast_forward`): uncommitted changes are combined with the merged ones and stay uncommitted. Where they overlap, or a merged file has staged changes, nothing is changed and a notification names the files and offers **Try again**. Without a connected account for `origin` the branch is pushed, the failure is What a thread's git work reports (a push, commit, pull request, merge, discard or move, with its buttons) is on screen only while that thread is (`workspace/chat_notices.rs`): leaving it takes the notification down. One that closes by itself is then done with; one that waits for the user (it has a button, or does not autohide) returns with its thread until it is closed.
told and the button reads **Open pull request**. A pull request merged elsewhere is found as well: coming back to the window fetches (at most once
a minute) for conversations with a pushed branch, and a push, pull or fetch of the user's looks again; a branch whose work `origin`'s base or default
branch has, also as a squash or rebase, moves its conversation to **Done**. Without an `origin` the push fails, says so, and the commit stays on the branch.
A conversation's assistant is told the same when it starts
(`assets/shared_folder.md`): it keeps the checked-out branch and leaves its work uncommitted for the app. Commit hooks run only for commits to the checked-out branch.

Naming a thread's branch after one that exists moves its work there (`ws-git`'s `prepare_combination`): committed and known uncommitted
changes are applied on top of the branch (continued from `origin` when that is ahead), without a checkout. Conflicting files are written to
`.merge-conflicts/` and nothing else changes until they are resolved, by hand or by the assistant, and the move is finished. A thread that
works on the branch takes the moving one in (both histories, its files, and a summary for its assistant) and the other is archived; with
none, the thread goes on bound to the branch, which discarding then takes back instead of deleting it.

Threads can be picked together in the sessions list with ⌘ and ⇧ clicks (Escape or a plain click lets go). Their menu merges, archives or
deletes them. **Merge threads…** (threads of one repository only) asks which one remains and moves the others' work onto its branch the same
way; conflicts are handed to its assistant at once, and the user reviews the result and finishes the merge.

**Discard work…** in a thread's menu takes its work back (`ws-git`'s `discard_work`): its uncommitted changes and those on its branch are
undone in the folder, file by file, and the branch is deleted. A file whose changes cannot be told apart from other edits stays and is named.
The checked-out and the main branch are never deleted, merged work is not rewritten, and the branch on `origin` and the pull request are only
removed when ticked. Before anything changes, what is about to go is kept under `refs/discarded/` in the repository; the thread's transcript
says how to restore it, and the thread is marked **Discarded** until its next message, which tells the assistant.
Each status is a card that can be folded: questions for permission and changed code on top, then those with a pull request, the working ones, the drafts and the finished ones.
Waiting rows have the button of their next approval; a question for permission stands under its row and is allowed or denied there. `J`/`K` or the arrows
choose a waiting row (not in a folded card), `A` approves, `Enter` opens. With nothing waiting a short line says so and offers a new thread.
A conversation's header starts with its status as an icon alone, before the project's name; the tooltip names and explains it. A new thread shows the draft icon there. The next step of work that waits for approval is taken in the header of the conversation.


**Project card.** Beside a conversation, also a new one: the project's actions (run in the terminal drawer under the
conversation, or in the panel at the right when the action says so), its branch and the local servers its programs listen on (`workspace/project_card.rs`, `ws-process` `listening`). The actions are the ones the user saved for the project, then the
commands of its `tasks.json` (see [persistence](./persistence.md)); a saved action replaces a command of the same name, and only saved
ones are edited or deleted from the card. Actions are square cards, three to a row, and the + beside their heading adds one.

**A cut off turn** (`workspace/resume_card.rs`): when the last turn was interrupted, or held for an account's limit, a card under it lists every connected account with its limits. Choosing one asks first; then that account is chosen for the app and the work goes on. The held state is saved with the conversation.
