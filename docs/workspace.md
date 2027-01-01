# Workspace & state

The `Workspace` is the window's single source of truth. This page covers how it owns projects, how switching works, and how the window
stays in step with the disk.

## Ownership

```text
 Workspace  (one per window; one profile per window)
 ├─ projects: ProjectList            the projects the palette lists; `active` decides everything below
 ├─ git: Option<Summary>             branch, changed files, Sync  (None outside a repository)
 ├─ rows: Vec<explorer::Row>         the Explorer tree
 ├─ editor_panel: Entity<EditorPanel>
 ├─ terminal_tabs: HashMap<PathBuf, Arrangement<Entity<Terminal>>>   every project's terminals, kept alive
 ├─ settings: Entity<SettingsModel>  shared by windows of the same profile
 └─ views: HashMap<PathBuf, ProjectView>   per-project Explorer / Git selections, put away while another project is open
```

- `Workspace.projects` is the `ProjectList`; the active project decides what the sidebar, the editor tree, the Git summary and the
  terminals show.
- **`Workspace::switch_project` is the only way the open project changes.**

## Switching projects

```text
 switch_project(new)
   1. put the old project's Explorer and Git selections away      (Workspace.views)
   2. put its editor tabs away                                    (EditorPanel::switch_project, `saved`)
   3. apply the change
   4. restore the new project's views
   5. ensure_terminal(new)  – a project with no shell gets one
```

The view of the left panel (Explorer, Git, Activity…), the extension view and the Git view are kept per project: each project opens on the page it was left on, and a project opened for the first time starts on the files.

Editors other projects have open are **never evicted** from the cache, and each project's terminal entities stay alive in
`terminal_tabs`, so their shells keep running.

A shell that exits sends `TerminalExited`, and closing a pane does the same job (`close_pane`): the workspace takes the pane out (its
sibling takes its place, an empty tab goes) and, if the project has no shell left, shows the editor again.

## Assistant processes

A conversation keeps its assistant process after a turn, so that the next message starts at once. It is ended 30 minutes after the
last turn (`IDLE_LIMIT`), never during a turn or while a request waits for an answer. The list of `/` commands is kept, and the next
message resumes the saved session. Ending the process also ends background work the assistant left running in it.

Idle assistants are also limited across all windows (`warm_sessions.rs`): the 3 most recently used conversations keep theirs
(`WARM_LIMIT`), and fewer while they and what they started hold more than 1 GiB (`WARM_BUDGET`), though the last one always stays.
Opening a conversation counts as using it. An assistant at work, with a message or question that waits, or with background work is
neither counted nor ended. Sizes are resident memory from `ps`, read when an assistant comes to rest; they count shared pages once
per process and leave out compressed ones, so the count is the firm bound. A run taken over from an earlier version of the app, and
any system without `ps`, is bounded by the count only.

The tradeoff, measured with Claude Code on an Apple silicon Mac by starting fresh assistants and waiting for the answer to
`initialize` (no saved session, no model request):

| Idle assistants | Resident memory | Start, p95 |
| --- | --- | --- |
| 1 | 209 MB | 0.14 s |
| 5 | 674 MB | 0.14 s |
| 20 | 2981 MB | 0.16 s |

A conversation whose assistant was ended therefore waits about 0.15 s longer for its next turn, plus the time the program takes to
load the saved session. With the limit, 20 visited conversations hold what 3 hold, about 0.5 GB.

While such work runs (`Event::Background`, the whole list each time it changes), a strip on the message box names each task and
how long it has run (`chat/background.rs`), and the process is not ended for resting; the 30 minutes start again when the list
empties. A turn the assistant then begins by itself counts as a turn like any other: it can be stopped, messages wait for it and its
changes are tracked. The list is not saved, and quitting or updating the app between turns still ends the work.

## The refresh loop

`ws_git::summary` reads the branch and changed files with libgit2. `Workspace::refresh_in_background` runs it — together with reading
the folder tree — on a background thread:

```text
 window activated ─┐
                   ├─► refresh_in_background()
 file events ──────┤     │
 every 2 s ────────┘     │  (REFRESH_INTERVAL; every 30 s while the project is watched)
                         ▼
                background thread: summary(root) + explorer::rows(root, expanded)
                         │
                         ▼
        apply ONLY IF  the project is unchanged
                  AND  the expanded folders are unchanged
                  AND  the data differs              ← no needless redraws
```

The project's watcher reports changes of its files and of `.git`, so the timer is only a fallback while it runs. What lies outside the
project's folder is watched as well (`watch_plan` in `refresh_gate.rs`): the whole working tree of a project that is a subfolder of a
repository, the Git folder of a linked worktree or submodule (`ws_index::GitWatcher`), and added folders. The 2 s interval is kept
where that is not possible: a watcher that fails to start, or a repository that takes in the home folder. The counts on a conversation's
card and on the rows of the sessions list follow the same rule: in a watched project they are read again only after a new read of
the repository, or when the conversation changed.

A status walk grows with the repository, so only what a change can affect is read:

| What happened | What is read |
| --- | --- |
| A listed file, or Git's own state (`index`, `HEAD`, refs, merge state), changed; events were lost; ignore rules changed | Everything: status, tree, refs, config, then line counts and open diffs |
| Only folders or ignored entries changed (`Touched::Tree`) | Tree, ref stamp, config |
| Timer or return to the window in a watched project with a recent full read | Tree, ref stamp, config; a moved ref leads to the full read |
| Timer, last full read older than 2 min (`FALLBACK_AGE`) | Everything |
| Return to the window, last full read older than 30 s (`RETURN_AGE`) | Everything |
| Not watched, an unreadable state, or an action in the app | Everything |

The age limits exist for what events leave out: a tracked file that an ignore rule also matches, the user's global ignore rules
and lost events. The decision is `full_read_due` in `refresh_gate.rs`.

The badges of the other open projects are read at most every 10 s. The open project is not walked a second time for its badge (it
shows what the window shows), and a project whose read took more than 0.5 s is left alone for twenty times that long, at most 2 min.

The editor looks at the open file's repository every 700 ms, but computes its change markers and line attribution again only when
the text, the cursor line, `HEAD` or the index file changed (`ws_git::editor_diff::diff_stamp`), and at least every 30 s for changed
ignore rules. The index of a large repository is slow to load, so an idle editor must not load it.

The idle work of a window is measured by the ignored headless test `window_render/idle_profile.rs`:

```sh
WS_PERF_PROJECT=/path/to/repository cargo test -p ws-ui --test window_render measure_idle -- --ignored --nocapture
```

The repository needs a file `idle.txt` at its root; the test does not change it.

So edits made in another app show up by themselves, and an old answer never overwrites a newer state. After an action that changes the
repository (commit, switch, merge…) the workspace calls `refresh_project()` directly.

## Background work, concretely

| Work | Where it runs |
| --- | --- |
| Git reads and writes, network commands | `cx.background_executor().spawn(..)` |
| Project search & replace | background executor; a new query cancels the old |
| Go to File ranking | background; the 50 best per keystroke |
| Project index (open, rebuild) | background |
| Verifying a token, listing repositories, pull requests | background |
| Keychain access | background |
| Update check, download, verification | background threads; progress arrives through a channel |
| Terminal output | a thread feeding `alacritty_terminal`; events arrive through a channel |

A view keeps the `Task` of recurring work on its **owner** (never detached), subscriptions stay on their owner, and retained interface text
is a `SharedString`. Code never stores `&mut Window` or `App`; it stores handles (`Entity`, `WeakEntity`).

## Shared settings across windows

Windows of the same profile share one `SettingsModel` (via `SettingsRegistry` in `settings.rs`); windows of different profiles do not.
Changing a setting in one window updates the others at once.

## Notifications

Anything that can fail for the user shows an **actionable message in the interface** (a notification), not only in a log: Git errors, a
refused token, a failed save, a failed update. Where no window is at hand, such as a save inside a model, `ws-ui`'s `failures` module
does it: `save_failed` and `report` log the failure, add it to the notification history and show it in the window in front (or in the
first window, for one that happens while the app starts). What the user cannot act on, such as the window's size not being remembered,
goes to the activity log only.

## Refresh and memory

- One repository read (Git status, folder tree, history stamp) runs at a time. Requests that arrive during it, from the two-second timer or
  from an action, are folded into a single follow-up (`RefreshGate`), which reads the project that is open by then. A read that
  finished for another project is not shown.
- Inactive editors are kept up to 24 files and 64 MiB of text (`editor_budget`); the least recently used go first. The open file, files in
  tabs and files with unsaved changes are never dropped.

## Terminal commands

A command that holds a shell's foreground for ten seconds or more is announced when it ends, unless that terminal has the keyboard in an
active window. **Terminal: Stop Running Command** (command palette) sends Control+C to the focused terminal; it does nothing when no
command is running.

## Packages of a monorepo

`ws_index::packages::discover` reads `Cargo.toml`, `package.json`, `pyproject.toml` and `go.mod` up to five folders deep, skipping
what the Git ignore rules skip, and never runs anything. **Go to Package** (command palette) lists them and shows the chosen folder in
the Explorer. Packages with the same name stay apart because they are told apart by folder.

## Background jobs

`ws_ui::job_board::JobBoard` is the contract for background work: a job has an owner (a project path, a panel id) and a kind, a
progress that only moves forward, and ends as succeeded, failed with a reason, cancelled or superseded. Starting a job supersedes a
running one of the same owner and kind and raises its `StopFlag`, so a slow answer to an old request is not shown (`finish` says
whether to show it); `cancel_owner` stops a closed project's jobs and `shutdown` stops everything. The board holds facts only: the
owner keeps the task. The workspace owns one board (`Workspace::jobs`) and the project search runs on it (a new search
supersedes the old one and stops its file reading; quitting shuts the board down). Refresh, clone, formatting and workflow runs still use
the refresh gate and per-request epochs.

## Welcome and language

A window with no project that has never shown it draws a full-window **welcome** screen once, instead of the workspace: the app
icon, a greeting and **Get started**, which leads into the workspace. **Add Project** and **Settings** also leave the screen. `welcome_shown` in
`preferences.json` remembers it; **Show Welcome** in the command palette opens it again. Interface texts are looked up by key in
`ws_ui::strings` (English, Turkish) with a fallback to English for a missing language or key, and a test checks that no language
misses a key. The language is chosen in Settings → General (`locale`). Only the welcome screen uses the table so far: extracting the
remaining texts, and locale-aware dates and numbers, are not done. Provider connections stay optional and are made in Settings →
Accounts.


## Status text

`components::feedback(kind, text, cx)` draws the one-line status of a view: `Loading` (an ellipsis is added), `Error` (danger color),
`Empty`, `Success` and `Info`, all from the theme, so the workflow runs, pull request review and shortcut editor look alike. Older views
still draw their own; they move over as they are touched. Palette text contrast is tested for both appearances (`palette_contrast`).

## Translated command titles

The command palette shows its commands in the interface language (`strings::command_title`, Turkish table `TURKISH_COMMANDS`); the English
title stays a search keyword, so typing either finds the command. A command without a translation keeps its English title, and a test checks
that every translated title still names a palette command. Menus, settings pages and dialogs other than the welcome screen are still English.

## Package dependencies

`ws_index::packages::discover` also reads, as text, which other packages of the same kind in the repository each package lists as a
dependency (`Package::dependencies`); external packages and ones of another kind with the same name are not edges. **Go to Package** shows
them next to each package. Nothing is run, and a malformed manifest only loses its edges.

## Several folders in one window

A window can show more folders beside its project's (**Add Folder to Window** in the command palette, or the menu of the Explorer's
title and empty space). The project stays what the window is about: its terminals, conversations, settings, trust, language servers
and Git tab are those of its own folder. The added folders are kept per project (`folders` of a project in `projects.json`), and a
folder that overlaps one already shown is refused, so a file belongs to one root.

| With added folders | Behaviour |
| --- | --- |
| Explorer | every folder under a heading with its branch and number of changes; changed files are colored as in the project |
| Go to File, project search and replace | cover every folder; a result is named `folder/path`. Include and exclude patterns apply below each folder |
| Git | the headings and file colors follow each repository. **Open as Project** in a heading's menu gives a folder its own Git tab |
| Removing | **Remove Folder from Window** in the heading's menu; the folder stays on disk and its tabs stay open |

Added folders are watched beside the project's folder, and adding or removing one starts the watching again
(`workspace/folders.rs`, `explorer::window_rows`). The Go to File of a conversation's side panel covers its own project only.

## Templates and favorite commands

**Save Project as Template** remembers the open project's folder (`templates.json`); **New Project from Template…** copies it into a
new or empty folder and opens it. The copy leaves out Git history, dependencies, build output, links, `.env` files (example files are
kept) and private keys, and nothing in the template is run. A template is limited to 5,000 files and 200 MB.

A star in the command palette puts a command under **Favorites** (`favorite_commands` in the preferences).

## Keeping up with the files

`ws_index::ProjectWatcher` watches the open project. Events are collected for 300 ms; only the touched folders are read again, the
index is saved, and the window reads what the events touched (`workspace/project_refresh.rs`). Lost events and changed ignore rules
walk the whole tree, ignored output such as `target/` reports nothing, and switching projects drops the watcher. Refreshes that arrive while one runs are
folded into one (`refresh_gate.rs`), and the periodic refresh stays as the fallback.
