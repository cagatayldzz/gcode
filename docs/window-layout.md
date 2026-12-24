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

## The pieces

**Left sidebar.** One column from the top of the window to the bottom (`TITLE_BAR_INSET`, `sidebar_edge`): the window buttons and the
project filter at its top, the rail's buttons down its left edge (`render_project_rail`) and the view of the selected button beside them.
The buttons are Activity, Code (the Explorer and the editor), Git, Terminal, then Extensions with the enabled extension shortcuts (Automations, Issues, Notes);
at the bottom the update badges (the assistant programs', then the app's own), the profile's mark (a menu of profiles, *Manage Profiles…*, Settings and *Log out*), with a
warning badge while an account needs attention. All six views have the same width (`sidebar_width` in `preferences.json`, saved when a drag
ends), so widening the column in one widens it in the others.

**Automations** (`automations_page.rs`, `workspace/automations.rs`). A rail page over the whole main area, without the session list, shown while the Automations extension is on.
A run is claimed once per due time, never overlaps the run before it, is tried up to three times when its turn fails, and is kept in a short history. It offers the ready-made tasks of `assets/automations.json` (run at once in the chosen project, or scheduled) and lists the profile's
saved ones with their next run; a dialog writes and changes them. A run the user starts opens its conversation in Activity's drawer, a
scheduled one leaves the window as it is. Every window looks at the schedule once a minute and starts nothing while the extension is off.

**Title band** (`TOOLBAR_HEIGHT`). The part right of the sidebar's edge is drawn by the window from what the page offers: the editor's tabs with
the split, bottom-terminal and maximize buttons (`editor/tab_actions.rs`), a diff's or a conversation's header (`band_slot`), or the second
group's tabs. Dragging an empty part moves the window. A page that fills the window from its top (the computer's terminal, the window of a
new conversation) is drawn over the band through `terminal_overlay`, opaque, so that nothing of the band shows through.

**Activity** (`workspace/activity.rs`). The page, the sidebar and the count on the rail button take only the sessions of the profile's projects (those the project menu lists) and those of no project; conversations and drafts are saved in folders all profiles share, so this is what keeps another profile's out. The sidebar lists these sessions as cards (`navigator_sessions.rs`) with a search
field and a new-thread button. Two project buttons work independently: the one in the band chooses the open project, which the code and Git
views show, without changing the page the rail shows (a window of a new conversation follows the choice); the funnel beside the new-thread
button (in a row under the Threads and Archived tabs, the funnel and the status button at the left, the usage and new-thread buttons at the right, the funnel's menu opening downward) only limits this list and leaves the open project alone: its menu has a box to tick for each project (several can be ticked, shown as overlapping avatars), no search and no Add. The status button beside the funnel limits the list to any number of statuses: it opens a panel of boxes like the funnel's, one per status with its count under the tab, search and projects in force, which stays open while boxes are ticked, and "All statuses" clears the choice; the icon is tinted while a choice is in force. "No project" lists the conversations that belong to none (the new-conversation window offers it too). Every conversation is in the one list, newest first under the headings *Last 24 hours*, *Last 7 days* and *Older*; each card starts with the mark of what the conversation is doing (a spinner while at work) and its title, over its project and branch with an icon each, and a hairline parts the cards under one heading. The list scrolls under the Kit's scrollbar (`components::scrolling_row`). The drawer of a conversation opens with a row of its status (shown only), project, assistant and branch. Archiving a conversation shows a notification with an Undo button for a few seconds. An empty list says why and offers a new thread; the new-thread button opens the conversation in that
project, else in the open one. Pictures dropped on the window of a new conversation wait above its text as thumbnails. A click on a card opens the
conversation.

The main area is the approval queue (`workspace/approvals.rs`). The status follows from what happens to a conversation;
nobody sets it by hand. A message that was written but not sent is a **Draft**. While the assistant is busy the conversation is
**Working**, and at **Needs approval** when it asks for permission in between; the answer puts it back to work. A turn that changed code leaves it at **Code changed**, where it waits for the user's approval. Approving pushes its branch and opens a pull request, and it stands at **Pull request**,
where it waits for a second approval that merges it; then it is **Done**. Talk that changed no code is **Done**, and a new message starts over. Work that earlier versions called done
without merging it stands at **Code changed** again. What a turn changed is told by looking at the folder after each tool call
(`workspace/folder_claims.rs`, `ws-git`'s `claims.rs`): a tool that names its file takes the changes in that file, a command takes all that nobody
has taken yet. An edit made by hand, or by another conversation's command, while a command runs counts for that command, since nothing tells them apart.
Every conversation has a branch of its own (`workspace/work_branches.rs`, `ws-git`'s `work_branch.rs`), named after the project's code and the
next free number, such as `gc-3`: the name is kept for it from the start and shown on its card, and Git gets the branch with the first commit.
The panel beside the conversation lists it under *Repository*; a click, or **Edit…** in its menu, changes the name (renaming the Git branch when it
has commits), and the next message tells the assistant. A name that another branch or conversation has is refused.
When a turn ends its work is committed there (*Commit each turn to its branch* in Settings → Commits, on by default) and the work waits for approval. From a file
that several conversations changed only the conversation's own lines are taken. When a change builds on lines the branch does not have, or may hold a
secret, nothing is committed and a notification offers a dialog, in which such files are committed whole. Without a generated message, the commit is
named after the changed files; text from the conversation never becomes a commit or pull request message. There are two approvals. **Commit & push** commits what is left, pushes the branch to `origin` and opens a
pull request into its base, titled by the branch's commits rather than the conversation (or takes the open one of that branch). **Merge pull request** has the hosting service merge it, as one commit where the
repository allows it, and only if the branch is still at the pushed commit. The app never commits to the local base and checks out no branch: other
conversations work in the same folder. Once the pull request is open, its work is taken out of the folder, which then shows the base without it (`ws-git`'s `set_work_aside`), so that it does not end up in other branches; edits that overlap it or are staged are left and named. The next message of that conversation brings the work back first (`workspace/pull_request_work.rs`). A merge the service refuses because of conflicts with the base on `origin` shows a **Fix** button: the conflicting files are written to `.merge-conflicts/`, the conversation's assistant combines them, and the app commits the result to the branch and pushes it, after which **Merge pull request** is pressed again. When the app merged by itself it brings the checked-out base up to `origin` (`ws-git`'s `fast_forward`): uncommitted changes are combined with the merged ones and stay uncommitted. Where they overlap, or a merged file has staged changes, nothing is changed and a notification names the files and offers **Try again**. Without a connected account for `origin` the branch is pushed, the failure is
told and the button reads **Open pull request**. A pull request merged elsewhere is found as well: coming back to the window fetches (at most once
a minute) for conversations at **Pull request**, and a push, pull or fetch of the user's looks again; a branch whose work `origin`'s base or default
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
A conversation's header starts with its status as an icon alone, before the project's name; the tooltip names and explains it. A new thread shows the draft icon there. While something waits for approval, the button at the right carries the status's icon and color and names the next step (the status's name is in its tooltip).

**New conversation** (`workspace/composer.rs`, `composer_places.rs`). Takes the main area: the question, with the project's name as
the menu that changes it (or opens or clones another), over a message box with attached files as `@` mentions. The model button of
the box opens the card of `model_card.rs`: a rail with the starred models and the assistants (`assets/assistants.json`, less the
ones the project switched off), a searchable list of models (⌘1–⌘9) as the installed programs report them (`model_discovery.rs`, further ones behind *Show more*), the reasoning levels and the permissions. Under the box: the
branch the project has checked out and the permissions again. A conversation works in the project's folder.

**Drafts** (`workspace/drafts.rs`, `ws-conversation`'s `draft.rs`). As soon as something is written in the window of a new conversation, it
stands in the thread column and under **Draft** on the Activity page, named by its first line and marked *Draft*. A click goes on
writing it, with its pictures, project, model, permissions and account. It stays, also over a restart, until it is sent (the
conversation takes its place), emptied, or deleted from its menu. A new thread always starts empty, so several drafts can wait.

**Conversation** (`chat.rs`, `workspace/chats.rs`, the `ws-conversation` crate). An assistant that talks in JSON lines is shown as a
conversation in the main area: messages, the time it worked with the tools it used (folded until clicked), requests to allow a tool, a stop button, the
context in use and the account's usage. It starts only in a trusted project, with the same environment as other assistant processes.
Each is saved as `conversations/<id>.json` in the data directory, listed under its project and in Activity, and goes on with the
assistant's own session. An assistant without that protocol runs in a terminal and its command is typed there.
A message of the user has copy and edit (back into the box); an answer has copy and ask again. While the assistant works, pulsing dots stand beside the
title. A conversation opens on its newest message and stays at the end while it grows, until the reader scrolls back (`chat/follow.rs`).
The header shows the title with the project, branch and assistant under it, then the approval button when one waits, over the
whole width. Text selected in an answer offers **Cite**, with an optional comment; the quotes
wait above the message box and are sent before the text (`chat/selection.rs`, `chat/cite.rs`). A summary of the assistant's thinking shows where it happened, folded once finished. A thread's right-click menu copies its id;
a message that names that id takes the other conversation's transcript along (`ws-conversation`, `reference.rs`). With two or more messages, short lines at the right edge stand for them: hovering shows the message and a click scrolls to it. The message
box is the one of the new conversation (`message_box.rs`): it grows with its text up to eight lines, then scrolls. A paste longer than that shows as a mark such as
`[Pasted text #1 +561 lines]` (`pasted.rs`), so the box never lays all of it out; sending puts the text back, and a draft keeps it.

**Summary of a conversation** (`chat/summary.rs`). *Toggle thread details*, beside the drawer and panel switches (in the header when the
conversation is in the drawer), opens a panel beside the transcript: the project's actions, the assistant and
its model, one-line meters for the context and the account's 5-hour and weekly limits, the project's branch and changes (with the lines added
and removed in all uncommitted files, counted while the panel is open), the files the
assistant wrote and the files attached with `@` (pictures as thumbnails that open large). The panel scrolls
as a whole when it is taller than the conversation, so it never runs over the terminal below.

**Second group.** **+** at the end of the tab row (*Open in this pane*) opens the project's **Terminal** or the **Simulator** in the place of the
second editor; the tab sits in the title band left of **+**. With a second group open, **Maximize Panel** (`⌥⌘E`, `ToggleSplitMaximize`)
gives it the whole main area while the sidebar stays, and *Toggle Split Editor* closes it. The buttons dispatch their actions through the
window, so they work while the second group is not drawn.

**Devices.** The device list is a page of the Simulator extension (`extensions/simulator`): the iOS simulators and the Android
emulators as rows of a card, each with icon buttons to start or show it, to turn a running iOS device off and to delete it (after a
question). Where Google's Android CLI is installed, the Android card starts with **Run an APK**, which hands a chosen file to the
CLI's experimental `apksim` (`apksim.rs`); the first run downloads it in a dialog, with the CLI's percentage as progress and a
question it asks (a license) shown in full and answered only by the user. In a trusted project the row also runs the newest `.apk` found
under a `build` or `dist` folder, and while an app runs it offers **Stop**, which ends the tool's process group. Long jobs (the Android setup, `apksim`, AXe) list
their steps, with the one at work showing its progress and latest output.

Starting a device says what it is doing and can be cancelled, which ends only an emulator that start launched; an Android device that
runs already is used as it is. A failed start tells the emulator's own reason. Running devices can be restarted or turned off, and the
devices the user made are never reconfigured on their own.

**Creating and configuring** (`extensions/simulator/src/manage.rs` over `ws-devices` `manage.rs`). The page's **New device** and
**Runtimes** buttons, and each row's rename and wipe buttons, open screens in the place of the list. Simulators go through `simctl`
(`create`, `rename`, `erase`, `runtime delete`) and runtimes are downloaded by `xcodebuild -downloadPlatform iOS`; virtual devices go
through `avdmanager` and images through `sdkmanager`, after the user agrees to the licenses. Wiping an Android device removes its data
and snapshot files and keeps its definition. Downloads are dialog jobs with progress; everything else runs on the panel's background
thread.

A device is shown in the pane itself (`device_screen.rs` over `ws-devices` `Device`), and two can stand side by side. Its **More** menu
follows the device log (`logcat`, or `log stream` on a simulator) in a terminal tab, and the list reads the devices again when a screen
starts or turns one off.

- **Android** runs without a window, sound, boot animation, cameras or metrics, drawn by the Mac's GPU, with its screen made 720
  pixels wide (same size in dots; `-skin` and a density property, nothing written to the virtual device) and its own quick-start
  snapshot. Pictures and touches go over the emulator's console, one connection kept open (`console.rs`).
- **iOS** is booted headless. Clicks and drags need [AXe](https://github.com/cameroncooke/AXe), installed from the screen's **Set
  up** button. AXe takes one input command at a time, so touches go through one `axe serve` session; the picture is AXe's raw pixel
  stream at half size (`stream.rs`), without it `simctl` screenshots about twice a second. The finger goes down when the pointer does
  and follows it while it is held (`finger.rs`, which sends only the newest of the moves that gathered). A simulator shown here has search, Siri,
  media analysis and similar background services stopped until it is turned off (`slim_services.txt`). Rotate uses the Simulator
  application's menu, which asks once for the Accessibility permission.

The screen also records video (`simctl io recordVideo`, or `screenrecord` on the Android device, which ends it after three minutes),
and its **More** menu installs an app (a simulator `.app` or an `.apk`, which is opened afterwards when its identifier can be read)
and opens a deep link (`tools.rs`).

A device row whose button is at work (starting, turning off, deleting) fades under a moving bar that says what is being done.

**Panel beside a conversation.** The line between the conversation and the panel at its right can be dragged.

**Settings** (`settings_window.rs`). Pages in a list at the left with a search, the chosen one at the right as headed cards of
rows. The pages are grouped as *Application* (General,
Appearance, Keyboard shortcuts), *Code* (Editor, Terminal, Language servers), *Git* (Commits, Git accounts), *Agents* (Agents,
Agent accounts), *Projects* (Projects folder, Secrets, Trust) and *System* (Profiles, Backup, Experimental, About). *General* holds
the language and notifications; *Editor* saving and the minimap; *Terminal* shell integration and history; *Commits* the message check
and what follows a turn; *Keyboard shortcuts* every
command with its key as the keymap has it. *Backup* shows the last backup and **Back up now**, then the folder and schedule;
the other options, what is included and Cloudflare R2 open from their own lines. General, Appearance, Editor, Terminal and Commits offer **Restore defaults** while something differs.

**Agents in Settings.** *Agents* and *Agent accounts* are pages under their own heading; the hosting accounts are *Git
accounts*. Their values are the `agents` object of `preferences.json`, the same in every profile except the automations; added agent sign-ins live in `agent-accounts/<id>` in the data
directory, handed to the agent as `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. The account choice of a new conversation shows the masked name
of the person (`Ad*** Lo***`), read from the agent's own sign-in file and never saved. 

**Project settings** (`project_modal.rs`). A dialog: icon and name, category and keeping it at the top of the navigator, the assistants
offered in the project, the editor's indentation, line endings and format on save, reset and removal. Nothing is kept until Save.
The title band's project menu lists the categories between the favorites and the other projects; a category's header folds it, and its
menu renames, orders and deletes it (the projects stay). A category is created by naming it in the dialog.

**All projects.** **Projects: Show Dashboard** in the command palette opens a dialog with every project of the navigator, its branch,
changed files and commits to push or pull. Enter in its field searches all of them (plain text, 50 matches shown per project); choosing
a project or a match opens it. A window still has one repository root at a time, and dev containers are not supported.

**Computer's terminal.** The rail's Terminal button (`toggle_full_terminal`) shows shells that start in the home folder and
belong to no project; they fill the window and leave the project's terminals and their place as they were.

In the Git panel, **History** is one of three views (**Uncommitted**, **Branch**, **History**); while a view with no change chosen is shown, the
main area asks for one. The open files keep their tabs over the main area there, and choosing one goes back to the files. The
Explorer's title names the project; the search is opened with its key or from the menu.

**Project actions** (`workspace/project_actions.rs`, `project_action_form.rs`). Commands saved for a project (in `projects.json`)
are listed on the card beside a conversation, with a row that adds one; each runs in a terminal by a click, and is changed or
deleted from its menu.

**Assistant updates** (`tool_updates.rs`). When a newer version of an assistant program is published (asked of the npm
registry every six hours), an "Agent updates" card stands under the list of sessions (`workspace/tool_update_card.rs`). A click
opens the offers over it: each with its versions and command, an Update button, "Update all" and "Skip these versions" (saved in the
preferences). The programs install with their own `update` command. Closing the card hides those offers until the next start or a
newer version. In views without the list, a round blue badge on the rail above the profile stands for each offer instead.

**Activity statuses.** The list at the right of the Activity page has them in the order of the flow (Draft, Working, Needs approval, Code changed, Merged, Done), counts the conversations of each and shows one alone.

**Chat parity.** The conversation view is a face on the assistant program: its commands come from the program itself, its
questions and plans are answered in the transcript, and messages written while it works are queued. A turn that prints
nothing for five minutes shows a card naming its running step, with *Keep waiting* and *Stop and continue*; a notification
says so too, also as a system notification (macOS) while the window is in the background.

**Surface picker** (`components::surface_picker`). An empty second pane, the pane beside a conversation and the drawer under it
show what can be opened in them as a row of small tiles. The pane beside a conversation is tall, so there they are a column
(`components::surface_column`).

**Terminal drawer** (`workspace/drawer.rs`). Under a conversation, also a new one: a row with a tab for every shell and page in it,
**+** (terminal or browser; no devices here), maximize and close (the right panel's row ends the same way), then the tab on screen or the picker. Opening the drawer starts no shell,
and opening a project starts one only when terminals are on screen. A shell is drawn with the window's background color.

Whether the drawer and the right panel are open (or the panel maximized) is the window's, not a conversation's: every conversation,
also a new one, shows the same. An open drawer follows the conversation on screen into its project, so its shells are that
project's.

**Conversation.** The header is one path: the project and the title. A new conversation is named by its first line until Claude
Code has written a short title (`workspace/chat_titles.rs`). Each turn has a line over its work, "Working for…" and then "Worked
for…", which folds what happened on the way; the last reply stays under it. Tools used one after the other are one group.
While a turn runs, only its latest six steps show; a line over them says how many came before and unfolds them.

**Open issues in the project menu** (`workspace/issue_counts.rs`). A row whose remote belongs to a connected account shows how many
issues are open (`ws-tracker`, so pull requests are not counted), asked when the menu opens and kept for five minutes.

**Usage** (`usage_window.rs`). The gauge icon beside the new-thread button of the thread column opens a window with three pages. *Limits*: the 5-hour
and weekly limits of every account (each asked when the window opens; the ones in use also every five minutes while the update check on launch is on; completed with what conversations on the account reported), with a mark where an even pace would be. *Cost* and *Tokens*:
for 24 hours to 90 days, what the session logs of Claude Code and Codex on this computer say was used, priced at list prices
(`ws-conversation` `history`, `prices.json`); a model without a listed price is left out of the cost and said so. Nothing is sent
anywhere and no message text is kept.
Between the project filter and the gauge, a note (`usage_button.rs`) tells how much of the active agent's 5-hour limit is used: quiet text from
50%, a tinted label with the time until the reset from 75%. The active agent is that of the conversation shown, else of the one being
written, else the default one.

**Project card.** Beside a conversation, also a new one: the project's actions (run in the terminal drawer under the
conversation, or in the panel at the right when the action says so), its branch and the local servers its programs listen on (`workspace/project_card.rs`, `ws-process` `listening`). The actions are the ones the user saved for the project, then the
commands of its `tasks.json` (see [persistence](./persistence.md)); a saved action replaces a command of the same name, and only saved
ones are edited or deleted from the card.

**Browser** (`browser.rs`, `workspace/browser_pane.rs`). In the right panel, the drawer and the second editor group, on macOS: the system's WebKit view as a native child
of the window, so it is hidden whenever a dialog or another page is shown, and it starts a little inside the panel so that the
line that resizes it stays reachable. Its page scripts are in `browser/`, thin scrollbars among them. A screenshot (taken with
`screencapture`, which needs the screen recording permission) offers *Copy path*, *Reveal in Finder* and *Attach to chat*; marking
up a page adds a row that attaches the marked picture with the words written about it. A press on the page is reported back, so
that the window's focus leaves whatever field had it; cut, copy, paste and select all then reach the page through the menu bar's
**Edit** menu.

**Panel tabs.** The right panel has one row of tabs: one for each of its shells and pages, one for the devices, and one each for
**Diff** and **Code** (`workspace/side_views.rs`). Those two are the panel's own, one per project: the working tree's changes, and
a read-only editor with a file search. The main area is not changed by them. **+** opens
another terminal, page, device or view beside them and closes nothing. Its shells belong to the project in view and are not those of the
drawer; a page is a tab of the panel, the drawer or the second editor group,
never of two.

**Menus** (`menu.rs`). Right-click menus and drop-down buttons are written as a `Menu`. The application shows them as the
system's own menus (`enable_native_menus`); tests and other systems draw the same entries with the Kit.

**Permission requests.** "Always allow" lets that tool run without asking for the rest of the conversation; the choice is saved
with the conversation. A conversation's id is a UUID, which "Copy > Thread ID" hands out.

**Roundness.** Cards, fields, buttons, chips and dialogs share the roundness of the rail's buttons (`rounded_md`, and the theme's
`radius` and `radius_lg`); only dots, avatars and progress bars are circles.

**New conversation.** A row under the title band names the project and "New thread". The window has the same terminal drawer and
right panel switches as a conversation. Asking for a new thread also switches the
project to its main branch (`switch_to_main` in `workspace/branches.rs`): uncommitted changes are asked about first, and the branch
stays while another conversation works in the same repository.

**Refresh buttons** (`components::SpinButton`). Every refresh uses `components::REFRESH_ICON`, which turns once when clicked.

**Conversation view** (`chat.rs` and `chat/`): `process`, `turns`, `requests`, `composer`, `header`, `session`.

**Messages and attachments** (`attachment_view.rs`). Everything dropped, chosen or captured (pictures, videos, files and
folders) waits as a numbered tile, and its `[Image #N]`, `[Video #N]`, `[File #N]` or `[Folder #N]` mark is typed at the cursor
(`attachment_marks.rs`). The marks are underlined inline tokens in the box and underlined text in a sent message; resting on one
shows a small preview, in a message box only after a short wait. A click on a picture (a tile, a source, a file named in the summary or in an answer, or a tile of a new
conversation) shows it over the whole window in a box of 80% of the window's width and height (`workspace/image_preview.rs`);
Escape, the cross or a click puts it away. A video's still picture is made by Quick Look on macOS; elsewhere it shows its icon. A sent message lists
what is attached as `@path` mentions in its last paragraph, in the order of the marks. Every message and answer can be replied to. The last message can be taken back (*Undo send*)
until a tool runs for it: the assistant's process is ended and the message returns to the box. A session with earlier messages is
told with the next one that the message was withdrawn.

**Title band.** One control: the project's button and, after a divider, the branch (opens the branch menu under it; left out for a folder outside
Git) and, while there are commits to push, their count (opens the Git tab's **History**); syncing is the Git tab's main button. The path row over a
file ends with the problem counts while there are any (opens the list), the cursor (opens *Go to Line*), indentation, encoding, line
endings and language. There is no bar under the window.

**Side panel** (`render_sidebar`). Right of the rail's buttons; extension
views show here too.
It is *plain workspace content, not a dock panel*, in a Kit `h_resizable` pane. `⌥⌘B` shows or hides it, keeping its view and width. Settings and Zen
mode leave it out.

**Git tab** (`workspace/git_panel.rs`). The branch button (the branch menu) with the sync, list/tree and `…` buttons at its right; then
**Uncommitted**, **Branch** (a comparison with another branch) or **History**. Uncommitted lists the changed files with their added and
removed lines, each with a box, under the message and one main button: **Commit & Push** (**Commit** without a remote)
for the ticked files, with the other ways to commit in the menu beside it. Without a message nothing is committed: the button is disabled. With a clean tree the button is the branch's next step: publish, pull, push or create a pull request (only while the branch has commits the remote's default branch lacks).
**History** lists the
commits on their lanes, two lines each (message and short hash; author, age and the marks), a search field over them and an always visible
scrollbar. Commits not pushed yet come first under their own heading, tinted and marked with an arrow. A commit unfolds into its files;
its actions are in the right-click menu. Lists scroll under the Kit's scrollbar (`components::scrolling_row`). A file or a commit chosen
there fills the editor's place.

**Main column.** Right of the side panel, a column holds the Kit **`DockArea`**. The dock holds the main
`EditorPanel`. A Kit horizontal resizable group can show the editable split beside it. The window routes file operations to the
panel that owns the buffer and editing commands to the focused panel. The two panels share the profile recovery writer. Each
project's open tabs stay in their panel during project switches. Explorer can also open a read-only side preview.
Long text files show a minimap, which samples the buffer in the background and reuses the editor's scroll position. The Kit draws the dock
chrome.

**Debug panel** (`workspace/debug_panel.rs`). While a test is being debugged in the open project, a panel under the editor (below
the Problems panel) has the controls in its header and three columns: the call stack, the variables as a tree and the program's
output. The editor's gutter shows breakpoints, and the line the program stands on has a band. The window has the `Debugging` key
context while the panel exists, so the stepping keys do nothing otherwise. The session, its adapter and the breakpoints are
`ws-debugger`; breakpoints are kept in memory only and shared by all windows.

**Activity log panel** (`activity_panel.rs`, debug builds). *View → Toggle Activity Log* (`ToggleActivityLog`) shows a 280 px panel fixed over
the bottom of the workspace content, to the right of the rail. The workspace content keeps its size. The panel's own close
button does the same, and its top edge is a grip that drags the height. It lists the lines of `ws_activity` oldest first in the Kit's read-only `Editor` (so text can be selected and scrolled), following
the newest line while it is at the bottom; new lines wait while text is selected. Filters, Copy (the selection, else everything) and Clear.

## Takeover areas

The maximized terminals take the full area. The terminals (`TerminalPlace::Right`, the first place) open as a panel
over the right side of the editor (`Workspace::over_editor`, `RIGHT_PANEL_WIDTH` wide at first; its left edge is a grip that drags the width, kept while the window is open): the editor keeps its width and the
panel covers it, so the sidebar and the editor stay in view. `ToggleTerminalDock` (`⌥⌘J`) moves the terminals to the next place: bottom (a Kit vertical resizable group under the editor), then the full area, then the
right again; closed terminals open at the bottom with it. The place is kept in each
project's window state (`Workspace.terminal_place`).

```text
 sidebar_tab: Explorer | Search | Git
 terminal_open && terminal_place == Full  ┐
                                          ├─ full_area_open  →  side panel + dock are NOT drawn (the rail stays)
 app settings open                        ┘
```

- `ToggleTerminal` (`⌘J`) sets `terminal_open`; `render_terminal_area` draws a tab strip when there are several tabs and the shown tab as a
  tree of panes, in the place `terminal_place` names. The **Keyboard Shortcuts** command (`ShowShortcuts`) opens the shortcuts in a dialog.
- The left rail's Terminal button (`ToggleFullTerminal`) toggles the computer's terminal; its tools float over each pane like the project terminals', and the Activity list, a conversation or a new conversation cover it while they are open (the shells go on running).
- `ToggleBottomTerminal` opens or hides the terminal in the bottom dock.
- The app settings view also takes the place of the left rail, and its title band holds nothing but the window buttons.
  Its menu has a fixed width and its page is a centered column under a title bar.
- Showing the editor again keeps every shell running: the entities stay alive in the workspace.

### Terminal panes as data

```rust
// crates/ui/src/terminal_layout.rs — tabs and split panes without any GPUI types
pub(crate) enum Direction { Columns /* side by side */, Rows /* one above the other */ }

pub(crate) enum Node<T> {
  Pane(T),
  Split { id: u64, direction: Direction, first: Box<Node<T>>, second: Box<Node<T>> },
}

pub(crate) struct Arrangement<T> { pub tabs: Vec<Node<T>>, pub active: usize, /* … */ }
```

Splits render as Kit `h_resizable` / `v_resizable` groups; a pane has no row of its own: a small group of tools floats over its top right corner (split either way, new terminal, close after a confirmation, hide the terminals), and *Restart Session* is in the right-click menu. `⌘T`, `⌘D`, `⇧⌘D` and `⌘W` act on
the shell that has the keyboard, and a terminal's right-click menu uses the same actions.

## Sizing rules

- Pixels appear only for terminal geometry, window size/placement, platform boundaries and named constants (`FONT_SIZE`,
  `LEFT_DOCK_WIDTH`, `CHANGE_ROW_HEIGHT`…). Everything else uses Kit size tokens (`gap_2`, `size_5`, `rounded_md`).
- The Kit sizes icons and dock parts in `rem`, so the theme's `font_size` is **never changed**; gCode's own content sets its text size with `FONT_SIZE`.
- Colors come from `cx.theme()` or the palette in `theme.rs` (`colors(cx)`), never from raw `rgb`/`hsla`.

## Theme and custom colors

`theme.rs` holds three palettes, GitHub (default), Carbon and the product's own (`PaletteChoice::Own`, labelled with the product's name),
each with a light and a dark appearance (`theme` and `palette` in the preferences, both on the **Appearance** page of Settings, which
shows the appearance as three small pictures of the window and the palettes as cards with a light and a dark ball; `settings_window/appearance.rs`). Settings hide the activity bar; their menu has a **Back** button. Views read them through `colors(cx)` or `cx.theme()`, and status lines
use `components::feedback`. Carbon follows the Synara theme of <https://github.com/Emanuele-web04/synara> (near-black or white, an orange accent, ink-colored
primary buttons) and also brings its own code colors (`syntax::apply_carbon`) and terminal ANSI colors (`terminal.rs`). **Theme: Edit Custom Colors…** changes twelve of them per appearance (`theme_colors` in the preferences,
`#rrggbb`), warns where text or the focus outline loses contrast, and imports or exports the changes as `theme.json`. A malformed file is refused with the
reason; malformed saved entries are ignored.

## Keyboard and screen readers

Kit controls bring their own names, focus and keys. A plain element that takes clicks (a row, a card, a tab of the app's own) uses
`components::KeyboardStop` (`keyboard_row`, or `keyboard_stop` when it has a border): Tab reaches it, Enter and Space click it, it is
announced as a button and shows the theme's focus color (`ring`). Give it an `aria_label` when its own text does not name it.
`contrast_of` in `theme.rs` lists the color pairs every palette must keep readable, the focus outline included;
`crates/ui/tests/theme_contrast.rs` checks all of them.

## Layout, experiments and Zen Mode

`workspace/layout.rs`. The terminal panel is placed with the **Layout: …** commands (full area, below the editor or right of the editor); the experiment *Drag the terminal to a side* (Settings → Experimental, off by default) adds a grip at the top of the panel that is dragged onto **Full area**, **Below the editor** or **Right of the editor**. **View: Toggle Zen Mode** (`⌥⌘Z`) draws only the editor and
the terminals. Only what is drawn changes, so open files and shells are untouched. The hidden sidebar and the terminal side are saved
(`sidebar_hidden`, `terminal_dock` in the preferences); Zen Mode is not.

Notifications stack at the top right. A successful approval step shows none: the header's button spins while it runs, and only failures and questions are said.
