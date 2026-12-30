# Panels and terminals

The second group, the panel beside a conversation, the drawer, the browser and the areas that take over the window. Part of the [window layout](../window-layout.md).

**Second group.** **+** at the end of the tab row (*Open in this pane*) opens the project's **Terminal** or the **Simulator** in the place of the
second editor; the tab sits in the title band left of **+**. With a second group open, **Maximize Panel** (`⌥⌘E`, `ToggleSplitMaximize`)
gives it the whole main area while the sidebar stays, and *Toggle Split Editor* closes it. The buttons dispatch their actions through the
window, so they work while the second group is not drawn.

**Panel beside a conversation.** The line between the conversation and the panel at its right can be dragged.

**Terminal drawer** (`workspace/drawer.rs`). Under a conversation, also a new one: a row with a tab for every shell and page in it,
**+** (terminal or browser; no devices here), maximize and close (the right panel's row ends the same way), then the tab on screen or the picker. Opening the drawer starts no shell,
and opening a project starts one only when terminals are on screen. A shell is drawn with the window's background color.

Whether the drawer is open is the window's: every conversation, also a new one, shows the same. An open drawer follows the
conversation on screen into its project, so its shells are that project's.

The drawer's switch in the title band carries a dot in the theme's primary color while that project's drawer has a shell, open or
closed. While a command runs in a shell of a project, the session cards of its conversations and drafts show a slowly pulsing
terminal icon beside the project's name.

The right panel is each conversation's own (`workspace/side_panel.rs`): whether it is open or maximized, its shells, pages, devices
tab and views, and the one on screen. So is that of each draft; a new thread starts with it closed, and sending the first message
hands it to the conversation. It is kept while the window is open and released with its conversation or draft.

**A second panel** (`workspace/beside.rs`). *Open in New Right Panel* in the right-click menu of a tab of the right panel moves that
tab into a column of its own beside the panel, so that two of them are seen at once, such as the devices beside a shell. It holds one
tab; its cross (or *Move Back to the Panel*) returns the tab, and closing what it shows closes the column.

**Browser** (`browser.rs`, `workspace/browser_pane.rs`). In the right panel, the drawer and the second editor group, on macOS: the system's WebKit view as a native child
of the window, so it is hidden whenever a dialog or another page is shown, and it starts a little inside the panel so that the
line that resizes it stays reachable. Its page scripts are in `browser/`, thin scrollbars among them. A screenshot (taken with
`screencapture`, which needs the screen recording permission) offers *Copy path*, *Reveal in Finder* and *Attach to chat*; marking
up a page adds a row that attaches the marked picture with the words written about it. A press on the page is reported back, so
that the window's focus leaves whatever field had it; cut, copy, paste and select all then reach the page through the menu bar's
**Edit** menu.

**A window of its own.** *Open in New Window* in the page's menu moves the tab into a separate window (`workspace/browser_window.rs`).
The page is loaded again there, as a native view cannot change windows; it stays a tab of its conversation, and closing the window
closes it. An address of this computer where nothing listens shows a message with *Try Again* instead of an empty page.

**Driven by assistants** (macOS). Every conversation's assistant is given the tool server `app_browser`: the app's executable run with
`--browser-tools`, which speaks the Model Context Protocol (`ws-browser-tools`) and passes each call over `<data dir>/browser.sock`
(mode 0600) to the app. `workspace/browser_agent.rs` runs it on the tabs of that conversation, in the panel or in windows of their
own, never those of the drawer or second group; `browser/agent.js` reads the page and acts on its elements. Elements in frames of
another origin are out of reach. Screenshots need the tab on screen in the window in front. The assistant's own permission mode
decides whether each call is asked about.

**The user's own Chrome.** The extension in `apps/gcode-chrome` lets assistants work in the tabs of their own tab group, through a second tool
server (`app_chrome`, `--chrome-tools`) and a native messaging host, both the app's executable (`ws-browser-tools`). The sockets are
in `<data dir>/chrome` (mode 0700). An installed release registers the host at every start (`scripts/dev/chrome-host.sh` does it for
other builds); the server is offered once an extension has connected, which the `connected` file in that folder remembers.

**Panel tabs.** The right panel has one row of tabs: one for each of its shells and pages, one for the devices, and one each for
**Diff** and **Code** (`workspace/side_views.rs`). Those two are the panel's own, one per conversation and project: the working tree's changes, and
the project's folder tree with search, refresh and collapse. A file chosen in either opens in a column at the right of the panel: its diff,
or a read-only editor with its tabs, which goes away with the last tab. A changed picture has no lines, so its column shows the file
on disk small, and a click opens the large picture dialog of the window. The main area is not changed by them. **+** opens
another terminal, page, device or view beside them and closes nothing. Its shells belong to the project in view and are not those of the
drawer; a page is a tab of the panel, the drawer or the second editor group,
never of two.

**Menus** (`menu.rs`). Right-click menus and drop-down buttons are written as a `Menu`. The application shows them as the
system's own menus (`enable_native_menus`); tests and other systems draw the same entries with the Kit.

**Main column.** Right of the side panel, a column holds the Kit **`DockArea`**. The dock holds the main
`EditorPanel`. A Kit horizontal resizable group can show the editable split beside it. The window routes file operations to the
panel that owns the buffer and editing commands to the focused panel. The two panels share the profile recovery writer. Each
project's open tabs stay in their panel during project switches. Explorer can also open a read-only side preview.
The Kit draws the dock chrome.

## Takeover areas

The maximized terminals take the full area. The terminals (`TerminalPlace::Right`, the first place) open as a panel
over the right side of the editor (`Workspace::over_editor`, `RIGHT_PANEL_WIDTH` wide at first; its left edge is a grip that drags the width, kept while the window is open): the editor keeps its width and the
panel covers it, so the sidebar and the editor stay in view. `ToggleTerminalDock` (`⌥⌘J`) moves the terminals to the next place: bottom (a Kit vertical resizable group under the editor), then the full area, then the
right again; closed terminals open at the bottom with it. The place is kept in each
project's window state (`Workspace.terminal_place`).

```text
 sidebar_tab: Explorer | Search | Git
 terminal_open && terminal_place == Full  →  full_area_open  →  side panel + dock are NOT drawn (the rail stays)
```

- `ToggleTerminal` (`⌘J`) sets `terminal_open`; `render_terminal_area` draws a tab strip when there are several tabs and the shown tab as a
  tree of panes, in the place `terminal_place` names. The **Keyboard Shortcuts** command (`ShowShortcuts`) opens the shortcuts in a dialog.
- The left rail's Terminal button (`ShowFullTerminal`) shows the computer's terminal, and a second click keeps it and gives it the keyboard; its tools float over each pane like the project terminals', and a conversation or a new conversation cover it while they are open (the shells go on running).
- `ToggleBottomTerminal` opens or hides the terminal in the bottom dock.
- Settings are a modal over the window (see [settings](./settings.md)); what is under it stays as it was.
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
