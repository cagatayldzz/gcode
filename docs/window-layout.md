# Window layout

One `Workspace` entity renders one window. This page explains how the pieces are composed and which state decides what is shown.

```text
 ┌─────────────────────────────────────────────────────────────────────────┐
 │ title band   ● ● ●                                              │ Update │  TOOLBAR_HEIGHT
 ├─────────────────────┬───────────────────────────────────────────────────┤
 │ ACTIVITY ROW        │ (Git view only) branch ▾ │ sync button │            │  render_git_toolbar
 │ ▣  ⌕  ⑂  ◎  ⚙        ├───────────────────────────────────────────────────┤
 ├─────────────────────┤                                                   │
 │      SIDEBAR        │   DockArea  ── EditorPanel (tabs)                 │
 │  Explorer / Search  │        or ChangeView / CommitView /               │
 │  / Git              │        AllChanges in the Git view                 │
 │  h_resizable        ├───────────────────────────────────────────────────┤
 │ ◉ Profile           │ status bar (Explorer view only)                   │
 └─────────────────────┴───────────────────────────────────────────────────┘
```

## The pieces

**Left rail** (`render_project_rail`). A narrow column down the left edge, under the title band: the activity column on top (ending with Terminal, project settings and
Extensions), with the profile avatar at the bottom and the activity log toggle above it in debug builds. The avatar opens the profile
list, profile management, Settings, and Log out.
Log out closes the current profile window after preserving unsaved editor changes for recovery.

**Title band.** Right of the traffic lights: the **repository switcher** (a folder button with a filterable, category-grouped menu of every
project and an Add button), then the favorite projects as tabs without gaps (icon and name, status marks after the name, drag to reorder), then the Add button.

**Title band, right end.** The **Update** button appears when a newer version is available. The three panel buttons toggle the left
sidebar, the bottom terminal, and the right AI agents panel. The agents panel offers extension setup when AI agents are unavailable.

**Activity row** (`render_activity_row`). A column at the top of the left rail, so it stays in every view: one square button for each view and tool — Explorer, Search, Git,
Issues (only while the Issues extension is installed), Terminal, project settings, and Extensions. The open view is marked.
The Git button carries the count of changed files. Which buttons show, and in what order, follows `Preferences.activity_bar`
(`ActivityBarLayout`: order and hidden ids, in `preferences.json`). The project settings button carries a small warning badge while an account needs attention or the repository was renamed on its
service (`project_settings_badge`).

**Sidebar.** The selected view, in a Kit `h_resizable` pane. It is *plain workspace content, not a dock panel*, so it has no tab bar, and
it runs down to the bottom of the window, below the title band. Its width is saved in `preferences.json` (`sidebar_width`) when a drag ends and restored at the
next start. Hiding the sidebar keeps its selected view and saved width. Choosing a view from the activity rail reveals it again.

**Main column.** Right of the sidebar, a column holds the Kit **`DockArea`** and the status bar below it. The dock holds the main
`EditorPanel`. A Kit horizontal resizable group can show the editable split beside it. The window routes file operations to the
panel that owns the buffer and editing commands to the focused panel. The two panels share the profile recovery writer. Each
project's open tabs stay in their panel during project switches. Explorer can also open a read-only side preview.
Long text files show a minimap, which samples the buffer in the background and reuses the editor's scroll position. The Kit draws the dock
chrome (the title, zoom button and `…` menu).

**Activity log panel** (`activity_panel.rs`, debug builds). The bug button in the left rail toggles a 280 px panel fixed over the bottom
of the workspace content, to the right of the rail. The workspace content keeps its size. The panel's own close
button does the same, and its top edge is a grip that drags the height. It lists the lines of `ws_activity` oldest first in the Kit's read-only `Editor` (so text can be selected and scrolled), following
the newest line while it is at the bottom; new lines wait while text is selected. Filters, Copy (the selection, else everything) and Clear.

## Takeover areas

The maximized terminals take the full area. The terminals (`TerminalPlace::Right`, the first place) and the AI view open as a panel
over the right side of the editor (`Workspace::over_editor`, `RIGHT_PANEL_WIDTH` wide at first; its left edge is a grip that drags the width, kept while the window is open): the editor keeps its width and the
panel covers it, so the sidebar, the editor and the status bar stay in view. `ToggleTerminalDock` (`⌥⌘J`) moves the terminals to the next place: bottom (a Kit vertical resizable group under the editor), then the full area, then the
right again; closed terminals open at the bottom with it. The place is kept in each
project's window state (`Workspace.terminal_place`).

```text
 sidebar_tab: Explorer | Search | Git
 terminal_open && terminal_place == Full  ┐
 project settings open                    ├─ full_area_open  →  sidebar + dock are NOT drawn (the activity column stays in the left rail, the status bar under the terminals)
 app settings open                        ┘
```

- `ToggleTerminal` (`⌘J`) sets `terminal_open`; `render_terminal_area` draws a tab strip when there are several tabs and the shown tab as a
  tree of panes, in the place `terminal_place` names. The status bar's keyboard button (`ShowShortcuts`) opens the shortcuts in a dialog.
- The left rail's Terminal button (`ToggleFullTerminal`) toggles the full terminal area and shows a dot while a command runs.
- `ToggleBottomTerminal` opens or hides the terminal in the bottom dock without closing the AI panel.
- `ToggleAgents` (`⇧⌘A`) toggles the right AI panel. It can share the editor area with the bottom terminal. Opening it replaces a
  right-docked or maximized terminal.
- The project settings view (`Workspace.project_settings`) fills the same area, and `full_area_open` counts it.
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

Splits render as Kit `h_resizable` / `v_resizable` groups; a pane has a header when its tab has several. `⌘T`, `⌘D`, `⇧⌘D` and `⌘W` act on
the shell that has the keyboard, and a terminal's right-click menu uses the same actions.

## The AI view

Same area as the terminals, but organized by session. The header holds one tab per session (agent icon and name), a menu to start another
agent, and the project name — no splits. A session is a `Terminal` that runs `$SHELL -l -i -c "exec codex"` (or `claude`) in the project
folder. `NewCodex` and `NewClaude` start one there. Worktree variants start the terminal in a linked checkout.
**Agent Changes** displays the persisted sessions and reuses the All Changes diff in a review dialog, with a button to open the
checkout's Git view. With no session the view shows the choice of agents (`render_agent_empty`). When the last
session ends it stays open and shows it again. Sessions live in `Workspace.agent_tabs` per project and keep running while another project
or view is shown.

The terminals and the AI view end in an info bar (`shortcut_bar`) that lists their shortcuts, read from the keymap with `Kbd`.

## Sizing rules

- Pixels appear only for terminal geometry, window size/placement, platform boundaries and named constants (`FONT_SIZE`,
  `LEFT_DOCK_WIDTH`, `CHANGE_ROW_HEIGHT`…). Everything else uses Kit size tokens (`gap_2`, `size_5`, `rounded_md`).
- The Kit sizes icons and dock parts in `rem`, so the theme's `font_size` is **never changed**; gCode's own content sets its text size with `FONT_SIZE`.
- Colors come from `cx.theme()` or the palette in `theme.rs` (`colors(cx)`), never from raw `rgb`/`hsla`.
