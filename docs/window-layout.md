# Window layout

One `Workspace` entity renders one window. This page explains how the pieces are composed and which state decides what is shown.

```text
 ┌──────────────────────────────────────────────────────────────────────────────┐
 │ title band   ● ● ●                                                           │  TOOLBAR_HEIGHT
 ├────┬───────────────┬──────────────────┬───────────────────────────────────────┤
 │ ◎  │ search        │ Explorer or Git  │  DockArea ── EditorPanel              │
 │ ▦  │ PROJECTS      │                  │   or ChangeView / CommitView /        │
 │ ▸  │ THREADS       │  SIDE PANEL      │      AllChanges                       │
 │    │ h_resizable   │  h_resizable     │                                       │
 │ ◉  │               │                  │                                       │
 │ ⚙  │               │                  │                                       │
 └────┴───────────────┴──────────────────┴───────────────────────────────────────┘
```

## The pieces

**Left rail** (`render_project_rail`). A narrow column down the left edge: Activity, Code (the Explorer and the editor), Terminal, then Extensions with the enabled extension
shortcuts, and at the bottom the update badge, and Settings, with a warning badge while an account
needs attention.

**Activity** (`workspace/activity.rs`). A click on a conversation's row opens it in a drawer at the right, with **Open** to go to its own place. The list takes the main area: every conversation with an assistant (a terminal whose program reports its
work in the title) in every project of the window, grouped by status as on a project board: **Draft**, **Backlog**, **Todo**,
**In progress**, **In review** and **Done**, with a search field and filters by project and by program. A row's status mark sets a
conversation's status, saved with it; a new message makes it follow what the conversation does again (in progress while working,
then in review). A terminal keeps no record, so its status only follows. A row also says what is happening now, and shows its project, assistant,
branch, changed lines and age in columns across the page.

**New conversation** (`workspace/composer.rs`, `composer_places.rs`). Takes the main area over a still field of characters
(`backdrop.rs`): a message box with the assistant, its model and mode (`assets/assistants.json`, less the assistants the project
switched off) and attached files as `@` mentions. Under it: the machine (this computer only), the project (or open or clone another),
**Worktree** (the default where the project has a commit) or **Local**, and a searchable list of local branches a worktree can start from. A new worktree goes under `worktrees/` in
the data directory on a new branch named from the message, its steps shown while they run.

**Conversation** (`chat.rs`, `workspace/chats.rs`, the `ws-conversation` crate). An assistant that talks in JSON lines is shown as a
conversation in the main area: messages, the time it worked with the tools it used, requests to allow a tool, a stop button, the
context in use and the account's usage. It starts only in a trusted project, with the same environment as other assistant processes.
Each is saved as `conversations/<id>.json` in the data directory, listed under its project and in Activity, and goes on with the
assistant's own session. An assistant without that protocol runs in a terminal and its command is typed there.

**Summary of a conversation** (`chat/summary.rs`). The button at the right of the header opens a panel beside the transcript: the project
and branch (opens Changes for the folder), the files the assistant wrote and the files attached with `@`.

**Panel label.** At the start of the tab row, a label says what the side panel shows (Files, Changes, …) and **+** (*Open in this pane*) puts Files, Changes, a pull
request, the project's terminals or the Simulator there (`⌥⌘2`–`⌥⌘6`). Under Files a row of icons makes a file or folder, folds the folders
and searches.

**Devices.** With two editors shown, **+** → *Simulator* (or *Device* in the empty second group) opens the device list in the place of the second editor, as the terminals do: its tab sits in the title band left of **+**, and the list has the iOS simulators and the Android emulators, each with *Open* or *Start*. The first time, a dialog sets the devices up in steps (device hub, checks of the iOS and Android tools, done); `devices_ready` in the preferences remembers it. Choosing an iOS simulator boots it and draws its screen in the pane (`ws-devices`: a picture from `simctl` about twice a second), with a strip of buttons for its light or dark look, its text size, a screenshot, *Power off device* and *Close device panel*, and a switch between the bare screen and the screen in the body of the device. Touches and the hardware buttons (Home, Rotate) are not forwarded, since `simctl` cannot send them. An Android emulator still opens in its own window.

**Agents in Settings.** *Agents*, *Accounts* and *Automations* are pages under their own heading; the hosting accounts are *Git
accounts*. Their values are the `agents` object of `preferences.json`; added agent sign-ins live in `agent-accounts/<id>` in the data
directory, handed to the agent as `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Every window looks at the automations once a minute.

**Project settings** (`project_modal.rs`). A dialog: icon and name, reset and removal. Nothing is kept until Save. The assistants switched off
for a project and its worktree commands stay in `projects.json` and are still honored; the dialog no longer edits them, and reset
clears them.

**Title band.** Only the window buttons; dragging it moves the window.

**Tab row.** Under the title band, one row runs over the side panel and the editor: a label for what the panel shows with its **+**, then the
tabs of the open files. The row stays when no file is open. Two editors side by side keep a strip each, and Zen mode has no row.

**Conversation** (`chat.rs`). The title and the usage and context figures over the messages, the box under them. A message of the user
has copy and edit (back into the box); an answer has copy and ask again. While the assistant works, pulsing dots stand beside the
title and the work line. With two or more messages, short lines at the right edge stand for them: hovering shows the message and a
click scrolls to it.

**Computer's terminal.** The rail's Terminal button (`toggle_full_terminal`) shows shells that start in the home folder and
belong to no project; they fill the window and leave the project's terminals and their place as they were.

While the code is in front, a **Changes** button slides open under **Code**, and the two share one group on the rail; the fill slides to the one shown, and the group closes the same way when another page takes over.

In the Git panel, **Graph** folds open from the row at its foot; while Changes is shown with no change chosen, the main area asks
for one. The open files keep their tabs over the main area there, and choosing one goes back to the files. The Explorer's header names the project beside its tools; the search is opened with its key or from the menu.

**Projects column** (`workspace/navigator.rs`). Right of the rail: a search field over the whole column, **PROJECTS** (each with its
conversations under it, which fold away) and **THREADS**, conversations that belong to no project and run in the `threads` folder of
the data directory. Its width is the sidebar's: one width (`sidebar_width` in `preferences.json`) for the left column in every view of the rail, so widening it in one view widens it in the others. It stays beside every page, Activity included; Settings and Zen mode leave it out. No line parts it from the rail.

**Side panel** (`render_sidebar`). Between the rail and the editor; extension
views show here too. `Preferences.activity_bar` stores which tabs are shown and the order of the extension shortcuts. It is *plain
workspace content, not a dock panel*, in a Kit `h_resizable` pane; its width is saved in `preferences.json` (`sidebar_width`) when a drag
ends. `⌥⌘B` shows or hides it, keeping its view and width.

**Git tab** (`workspace/git_panel.rs`). The branch button (the branch menu), the sync button, the list/tree switch and a `…` menu; then
**Uncommitted** or **Branch** (a comparison with another branch). Uncommitted has one message box (first line the summary, `⌘↩` commits),
**Commit** with a menu of the other ways to commit, the changed files with their added and removed lines. **Branch** compares with another branch, and **Graph** fills the panel with the commits, where a commit unfolds into its files. A search field over the list narrows the loaded commits by message, author or hash, and the row under the pointer has a button that copies its hash.
A file or a commit chosen there fills the editor's place.

**Main column.** Right of the side panel, a column holds the Kit **`DockArea`**. The dock holds the main
`EditorPanel`. A Kit horizontal resizable group can show the editable split beside it. The window routes file operations to the
panel that owns the buffer and editing commands to the focused panel. The two panels share the profile recovery writer. Each
project's open tabs stay in their panel during project switches. Explorer can also open a read-only side preview.
Long text files show a minimap, which samples the buffer in the background and reuses the editor's scroll position. The Kit draws the dock
chrome (the title, zoom button and `…` menu).

**Activity log panel** (`activity_panel.rs`, debug builds). The bug button in the title band toggles a 280 px panel fixed over the bottom
of the workspace content, to the right of the rail. The workspace content keeps its size. The panel's own close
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
- The left rail's Terminal button (`ToggleFullTerminal`) toggles the full terminal area and shows a dot while a command runs.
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

`theme.rs` holds two palettes, GitHub (default) and Carbon, each with a light and a dark appearance (`theme` and `palette` in the
preferences, both on the **Appearance** page of Settings). Settings hide the activity bar; their menu has a **Back** button. Views read them through `colors(cx)` or `cx.theme()`, and status lines
use `components::feedback`. **Theme: Edit Custom Colors…** changes twelve of them per appearance (`theme_colors` in the preferences,
`#rrggbb`), warns where text loses contrast, and imports or exports the changes as `theme.json`. A malformed file is refused with the
reason; malformed saved entries are ignored.

## Layout, experiments and Zen Mode

`workspace/layout.rs`. The terminal panel is placed with the **Layout: …** commands (full area, below the editor or right of the editor); the experiment *Drag the terminal to a side* (Settings → Experimental, off by default) adds a grip at the top of the panel that is dragged onto **Full area**, **Below the editor** or **Right of the editor**. **View: Toggle Zen Mode** (`⌥⌘Z`) draws only the editor and
the terminals. Only what is drawn changes, so open files and shells are untouched. The hidden sidebar and the terminal side are saved
(`sidebar_hidden`, `terminal_dock` in the preferences); Zen Mode is not.
