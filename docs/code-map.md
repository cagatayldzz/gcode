# Code map

A directory-level tour of the repository, then each crate in detail.

```text
repository/
├── product.toml           the ONE place the product's name is written
├── apps/gcode-desktop/    executable entry point (binary ws-desktop), macOS bundle files (Info.plist template, icons)
├── apps/gcode-web/        Docusaurus landing page, user guide, and development docs
├── apps/gcode-ios/        the iPhone and iPad app (SwiftUI; `Core/` is its protocol package, outside the Cargo workspace; `UITests/` drives it in a simulator; see mobile.md)
├── crates/
│   ├── app/               startup, key bindings, menus wiring, windows
│   ├── ui/                all views  ── the biggest crate
│   │   ├── src/
│   │   │   ├── workspace.rs          the Workspace: one per window
│   │   │   └── workspace/            `impl Workspace`, split by topic
│   │   ├── tests/                    headless tests (window render, highlighting, layouts…)
│   │   ├── src/frame_profile.rs      native frame profile, feature `frame-profile` (see frame-delivery.md)
│   │   └── benches/performance.rs    benchmark suite
│   ├── push/              ws-push: what the computer keeps of phones registered for push, and the sender that holds Apple's key (see mobile.md)
│   ├── remote/            ws-remote: TLS server, pairing and protocol of mobile access, and the devices a phone controls (see mobile.md)
│   ├── product/           ws-product: the name, as constants generated from product.toml
│   ├── debugger/          ws-debugger: debugging through the Debug Adapter Protocol (finding lldb-dap or debugpy, building the test, the session and the breakpoints)
│   ├── process/           ws-process: how every external program is run and stopped (one invocation, one stop request, bounded output)
│   ├── devices/           ws-devices: the screen of an iOS simulator or Android emulator as pictures, touches, look, text size and power (the window draws it), how an Android virtual device is started and stopped, and how devices are created and configured and runtimes and system images are managed (`manage.rs`)
│   ├── terminal/          PTY + emulator
│   ├── browser-tools/     ws-browser-tools: the tool servers an assistant drives the built-in browser, the user's Chrome (through `apps/*-chrome`) and opens conversations through, and their socket to the app
│   ├── runtime/           ws-runtime: terminals held by a process of their own, with its protocol, client and the ws-session-host executable shipped in the macOS app bundle (see session-host.md)
│   ├── git/               libgit2 reads, git-program network & merge operations
│   ├── storage/           files gCode owns
│   ├── index/             project file index, fuzzy matching, line highlighters
│   ├── cli/               command line tool (binary ws-cli): `secrets list|set|category|remove|env|run` (logic in `ws_hosting::secrets_cli`) and `issues list|view|create|edit|close|reopen|comment|lock|delete|label|milestone` (logic in `ws_cli::issues`, work done by `ws-tracker`) and `backup create|verify|restore|restore-points|undo|run|status|schedule-password` (arguments and printing in `ws_cli::backup`; the engine shared with the app is `ws_hosting::backup`; the archive, restore points, schedule rules and settings are `ws_storage` (`backup*.rs`, `restore_points.rs`); the secrets are sealed by `ws_hosting::secrets_backup`; the app side is `ui/src/backup_service.rs` (the one owner of automatic backups), `backup_page.rs` (Settings → Backup) and `workspace/backup_restore.rs`, `backup_actions.rs`; see [backup](./backup.md) and persistence.md)
│   ├── hosting/           hosting-service accounts and APIs
│   ├── tracker/           issues of GitHub, GitLab and Azure Boards behind one interface (list, create, edit, close, comment, lock, labels, milestones); used by Issues & PRs and `ws-cli`
│   ├── activity/         activity log (debug button opens its bottom panel)
│   ├── language/          language server adapters and client (errors, warnings) and formatter programs
│   ├── simulations/      debug workflow fixtures and shared update control
│   ├── updater/           self-update; the ws-release-sign executable signs the checksum list of a release (CI only)
│   ├── version/           version comparison
│   ├── capture/           screenshot CLI for the running app (window or screen)
│   └── visual-check/      screenshot pixel inspection and baseline comparison tool
├── extensions/            one Rust crate per extension, with its own tests
│   ├── notes/              notes about the open project
│   ├── simulator/          iOS and Android device tools
│   └── spotify/            the Spotify player: client, player, page and texts
├── docs/                  architecture and subsystem documentation
├── scripts/
│   ├── build/              desktop build, bundle, and checks
│   ├── dev/                local UI simulation and process profiling
│   ├── lib/                shared product metadata helper
│   ├── release/            versioning, packaging, signing, and notarization
│   └── tests/              shell and workflow tests
├── .github/workflows/     ci.yml · security.yml · quality.yml · docs.yml · release*.yml
└── AGENTS.md              rules for contributors and AI agents
```

### Configuration and generated files

| File | Purpose |
| --- | --- |
| `package.json` | Root Bun commands for desktop builds, checks, releases, and the web workspace. |
| `apps/gcode-web/package.json` | Docusaurus development, build, and preview commands with the web app's dependencies. |
| `.gcode/settings.json` | Editor overrides for this repository, including indentation and line endings. |
| `.gcode/tasks.json` | Project commands shown by the desktop task picker. |
| `.gcode/extensions.json` | Extension IDs recommended when this repository is opened. |
| `Cargo.lock` and `bun.lock` | Generated dependency resolutions used by locked builds. |
| `crates/ui/tests/syntax-samples/sample.json` | Strict JSON fixture for checking how keys, values, escapes, and nested objects are colored. |

The package files use strict JSON. Keep their explanations in the docs so parsers receive valid JSON.

### Dependency direction

`apps/*` → `app` → `ui` → `extensions/*` and libraries. A crate depends only on a lower layer; libraries may also use each other, so none
of them can reach `ui`, `app` or an extension. `crates/app/tests/dependency_direction.rs` reads the manifests and enforces this, that the
desktop entry point depends on `app` alone, and that no crate is named after the product. The same test file also enforces:

| Rule | Why |
| --- | --- |
| An extension depends only on `ws-extensions`, `ws-notebook`, `ws-storage`, `ws-tracker`, `ws-devices`, `ws-process` and `ws-product` | an extension reaches the app through the `Host` contract, never through Git, hosting or the interface |
| The foundation crates (`ws-product`, `ws-activity`, `ws-process`, `ws-version`) depend on nothing but each other | everything may use them, so they must not pull anything in |
| Every listed dependency is mentioned in the source of the package that lists it | an unused dependency is removed; a dependency that only switches a feature on is listed in `SILENT` in the test, with the reason (none today) |
| A package is named `ws-<folder>` | one name for one thing; code that cannot be found by its folder is hard to find |

The one intentional exception to the naming rules is the folder of the executable, `apps/gcode-desktop` (its package is `ws-desktop`),
because the product's name may not be a package's name. Unused code is found by `cargo clippy -- -D warnings` in `bun run check`, which
compiles every package of the workspace with its tests and benchmarks on each platform CI runs; that is also the workspace build test.

## `crates/ui` — the interface

### The workspace

| File | Owns |
| --- | --- |
| `workspace.rs` | `Workspace` (one per window): projects, the sidebar, the dock and the terminals of every project |
| `workspace/construct.rs` | building a window: its entities, subscriptions and recurring tasks |
| `workspace/window_render.rs`, `window_parts.rs` | drawing the window; the second group's terminals, the settings window and the tab row |
| `workspace/editor_commands.rs` | the editing commands, passed on to the focused editor |
| `model_card.rs`, `model_catalog.rs`, `model_discovery.rs` | the model picker, the model lists that were read, the background run that asks the assistants |
| `workspace/drawer.rs`, `browser_pane.rs` | the drawer under a conversation and the panel at its right: their tabs, shells and pages |
| `browser.rs`, `browser/` | one page: the system's web view, its toolbar and the scripts run in it |
| `design_view.rs`, `design_view/`, `workspace/design_pane.rs` | the native design canvas: pages, zoom and pan, selecting and changing nodes, its bars, its branches, its versions, saving one or several of its boards and pictures, and its own window |
| `crates/design` | the `.design` file format, the pictures it carries, its documents and drawing a board (scene to SVG to pixels) |
| `browser_tools.rs`, `workspace/browser_agent.rs`, `workspace/browser_window.rs` | listening for an assistant's browser calls, running them on its conversation's tabs, and a tab moved into its own window |
| `workspace/thread_tools.rs` | the conversations an assistant opens: starting, listing and reading them |
| `workspace/side_panel.rs` | what each conversation's and draft's right panel holds, handed on or released with it |
| `workspace/projects.rs` | the project list, background refresh |
| `workspace/lifecycle.rs`, `project_state.rs` | switching projects: what is kept on leaving and restored on entering |
| `workspace/entries.rs` | explorer entries: new file/folder, name prompts (`ask_name`) |
| `workspace/file_actions.rs` | the file menu: cut/copy/paste, rename, delete, reveal, timeline |
| `workspace/changes.rs` | the list of changed files: discard, commit |
| `workspace/commit.rs` | updates, account connection, commit message generation |
| `workspace/git.rs` | Git state: sync button, pull request form, branch menu |
| `workspace/git_history.rs` | the History view: reading commits, tags, undo and comparing with a branch |
| `workspace/branches.rs` | branch actions: switch with changes, stash prompts, rename, delete; commit actions: revert, cherry-pick, branch from commit, amend, co-authors, ignore rules |
| `workspace/search.rs` | project search and replacement |
| `workspace/folders.rs` | the folders added to a window beside the project's: adding, removing and where their repositories stand |
| `projects_overview.rs`, `workspace/overview.rs` | the dashboard of all projects: Git status of each and a search through every one |
| `workspace/terminals.rs` | terminal panes |
| `workspace/project_scripts.rs`, `project_tests.rs` | the scripts and the tests of a project, listed and run in terminals (tests are found by `ws_index::test_explorer`) |
| `workspace/debugging.rs`, `debug_panel.rs`, `debug_marks.rs`, `editor/breakpoints.rs` | debugging a test: the session and its commands, the panel (call stack, variables, output), and the breakpoints and current line in the editor gutter |
| `workspace/accounts.rs` | account menus and checks |
| `workspace/profiles.rs` | adding, renaming, deleting profiles from a window |
| `workspace/quick_open.rs`, `command_palette.rs` | the Go to File and command palette entry points |
| `workspace/render_panels.rs` | Explorer, sidebar, activity row and terminal panes |
| `workspace/projects.rs`, `project_categories.rs`, `project_refresh.rs` | the project list and the window placement; categories, ordering and favorites; background refresh and its gate |
| `workspace/navigator.rs`, `activity.rs`, `composer.rs`, `composer_places.rs` | the column of projects and threads, the list of conversations, the window of a new one |
| `workspace/drafts.rs` | messages for new conversations that were not sent yet: keeping, listing, opening and deleting them |
| `workspace/base_state.rs` | bases behind `origin`, conflicting pull requests and bringing a base forward |
| `workspace/combine_threads.rs` | putting the work of threads onto one branch and joining them: the plan, resolving conflicts, and the handoff |
| `workspace/thread_selection.rs` | threads picked together with ⌘ and ⇧ clicks: merging, archiving and deleting them |
| `workspace/discard_work.rs` | discarding the work of a conversation: the dialog that lists what goes, and the remote branch and pull request when ticked |
| `workspace/work_branches.rs`, `push_work.rs`, `folder_claims.rs` | the branch of a conversation: committing, pushing (also to a branch the user names), its pull request and its merge, finding it merged elsewhere, and which conversation changed what in a shared folder |
| `chat.rs`, `workspace/chats.rs` | the screen of a conversation; opening, starting and deleting conversations |
| `workspace/tool_servers.rs` | the tool servers and instruction files in Project settings, their approval and what an assistant is started with |
| `chat/checkpoint.rs`, `workspace/checkpoints.rs` | the files are saved before each turn; putting what a conversation changed back to before a message |
| `project_modal.rs`, `assistants.rs` | the project settings dialog; the assistants, the user's changes to them and the line that starts one |
| `agent_settings.rs`, `agent_accounts.rs`, `automations_page.rs`, `workspace/automations.rs`, `workspace/automation_groups.rs`, `automation_claims.rs` | Settings → Agents and Agent accounts, the Automations page; the schedule's runs (stored values in `ws_storage::agents`; `remote_automations.rs` for the phone) |
| `remote_terminals.rs`, `workspace/remote_terminals.rs`, `terminal/phone.rs` | a phone's terminals: the switch, listing, opening and closing, following one and typing into it |
| `remote_language.rs` | a phone's language server requests: trust, switched-on servers and unsaved text before `ws_remote::Languages` works |
| `settings_window/`, `workspace/settings_actions.rs` | the pages of Settings (`profile`, `layout`, `models`, `library` for Skills, Connectors, Storage and Archive, `system`) and what they ask of the window |
| `account_names.rs` | the person's name behind an agent sign-in and its masked form, for the account choice of a new conversation |
| `workspace/git_panel.rs` | the Git tab: branch header and actions, changed files, graph, and the commit box under the files |
| `workspace/render_git.rs` | a row of the changes list, its menus and keyboard selection |
| `workspace/render_history.rs` | the commit history list and the compare views |
| `history_rows.rs` | which commits History lists and under which headings, computed when the history or the search changes |
| `workspace/render_projects.rs` | the project rail |
| `editor/preview_types.rs`, `editor/line_highlighter.rs` | the kinds of preview file and the line-based highlighter, split out of `editor.rs` |
| `workspace/render_menus.rs` | the branch menu |
| `workspace/helpers.rs` | free helpers shared by the workspace views |

### Views

| File | Owns |
| --- | --- |
| `strings.rs`, `locales/` | the language layer: `tr`, `trf`, `trn` and one translation file per language ([Localization](./localization.md)) |
| `editor.rs` | `EditorPanel`: its state, tabs and the editor cache |
| `editor/opening.rs`, `editor/editing.rs` | opening files and previews; editing commands and unsaved state |
| `editor/tab_strip.rs`, `editor/view.rs` | the tab strip and breadcrumb; drawing the document and its previews |
| `terminal.rs` | `Terminal`: a `Session` in a view; keys, mouse, selection, scrolling, paste |
| `terminal/view.rs` | drawing the terminal screen and its right-click menu |
| `change_view.rs` | `ChangeView`: the diff of the chosen file in the Changes view |
| `commit_view.rs` | `CommitView`: a commit of History (message, files, diff) |
| `all_changes.rs` | `AllChanges`: one virtualized diff of the whole working tree |
| `side_diff.rs` | `SideDiff`: the Diff view of the panel at the right: staged and unstaged files (beside a conversation, only its own) with stage buttons, and, once a file is clicked (clicking it again closes it), its diff in a compact `DiffTable` (one number column, a colored bar for changed lines, one-line folds) |
| `diff_view.rs` | `ShownDiff`: the Kit `Diff` with theme-colored lines, `parse_patch` (language-aware), and `warm`: hunks are colored in the background when a patch is read (and for files that just got changes) and kept in a cache by language and text, so a diff paints with its colors from the first frame |
| `panel_view.rs` | `PanelView` / `PanelPage`: run an extension's panel off the interface thread and draw the `View` it returns in the sidebar and the main area; `WorkspaceHost` (what a panel may ask the app for) |
| `task_dialog.rs` | `TaskDialog`: runs an extension's `Task` with a log, progress, cancel and a review step |
| `extensions.rs` | `ExtensionsPanel` (the Extensions view: enable, disable, restart), `ExtensionState` (the registry and what is switched on), `use_extensions`, `is_active`, `active_panels` |
| `diff_model.rs` | the lines of one file's patch, the layout of folded runs and expanded lines, and the words that changed within a line; no interface code, tested in `crates/ui/tests/diff_model.rs` |
| `diff_table.rs` | `DiffTable`: the diff of one file in Changes and History, drawn with a virtual list instead of the Kit `Diff` (number columns with rules, a band of folded lines with expand arrows, unified and side by side, wrapped or scrolling lines, text and line selection with Copy) |
| `merge_dialog.rs` | the merge conflict resolver |
| `explorer.rs` | folder tree rows |
| `search_words.rs` | why a search, replacement or file change failed, in words (the engine is `ws_index::search`) |
| `command_catalog.rs` | every command described once: palette title and words, menu place and shipped keys; the palette, the menus (`menus.rs`) and the keymap (`ws_ui::shipped_keys`, bound by `crates/app`) are all built from it. A command with a menu item or a key but no palette entry is marked `hidden()` |
| `quick_open.rs`, `command_palette.rs` | the Go to File and command palette dialogs |
| `mention_picker.rs` | the project list opened by `⇧⌘M` |
| `project_setup.rs` | the Add project dialog (New, Clone, Import) |
| `secrets_list/rows.rs` | the form, rows, groups and import/export panels of the Secrets page |
| `secrets_list.rs` | the Secrets page of Settings: filter, add, import and export (`ws_hosting::secrets_transfer`: `.env` file or JSON bundle in plain text, or a bundle sealed under a password by `ws_hosting::secrets_vault`; every export is written with mode `0600`), rename, replace, bulk move and delete |
| `workspace/project_config.rs` | applies the project's config folder (`ws_storage::ProjectConfig`): editor overrides, recommended extensions, problems; tasks and agent instructions are read where scripts are listed and agents start |
| `settings.rs` | `SettingsModel`, shared by windows of a profile, and the helpers its pages use |
| `settings_window.rs` | the Settings modal: pages grouped in a searchable list, each page cards of rows (name, description, control) |
| `profiles.rs` | the profile list, `open_window`, profile menus |
| `commit_settings.rs` | the commit message dialog |
| `workspace/commit_agent.rs` | picks who writes a commit message and runs an AI agent for it |
| `connections.rs`, `connect_account.rs`, `repository_picker.rs`, `pull_request.rs` | accounts list, the Connect dialog, the repository list of Clone, the Create pull request dialog |
| `updates.rs` | `UpdateState`, `AppUpdate` and the updates block of the General page |
| `menus.rs` | the menu bar and Dock menu (recent files on top, recent projects below, then the profiles) |
| `recent.rs` | the recent files and projects behind the Dock menu, and its commands |

### Plain data (no window needed)

| File | Owns |
| --- | --- |
| `terminal_layout.rs` | `Arrangement`, `Node`, `Direction`: tabs and split panes as data |
| `selection.rs` | terminal selection math (words, extending, arrow keys) |
| `workspace/kept_terminals.rs` | looking for the terminals the session host kept and attaching them off the interface thread, with its retries |
| `session_host.rs` | whether a new shell is the app's own or kept by the session host, and reattaching (see session-host.md) |
| `close_order.rs` | the order `⌘W` closes tabs in |
| `job_board.rs` | the register of background jobs: owner, kind, progress, state (running, succeeded, failed, cancelled, superseded). Its stop request is the `ws_process::CancelToken`, so one request ends the job and the programs it runs. Remote Git work and project search are on it; closing a project cancels its jobs and quitting cancels all |
| `labels.rs` | short texts for numbers: "5m ago", sizes |
| `syntax.rs` | upstream Tree-sitter registrations for resources GPUI Kit does not load |
| `menu.rs` | right-click and drop-down menus, native in the application |
| `theme.rs` | light and dark palettes, fonts, applying them to the Kit theme |
| `filter_panel.rs` | the funnel and its filter panel, shared by the thread column and Issues & PRs |
| `components.rs`, `assets.rs` | shared components (soft inputs, the blue "chosen" button); Kit icons |
| `paged_list.rs` | a dialog's list read a page at a time (reflog, file timeline, recovery preview) |

## Library crates

| Crate | Key items |
| --- | --- |
| **`ws-product`** | `NAME`, `ENV_PREFIX`, `BUNDLE_ID`, `LEGACY_NAME`, `env_name`, `env_var`, `slug` — generated by `build.rs` from `product.toml` |
| **`ws-debugger`** | `prepare` (finds the adapter the user installed and, for Rust, builds the test), `Session` (a worker thread speaking the Debug Adapter Protocol; `Command` in, `Event` out), `Breakpoints`; tested against `tests/fixtures/debug_adapter.rs`. No interface dependency |
| **`ws-process`** | `Invocation` (program, arguments, variables, folder, time limit, output limit, log label) and `run`, which returns `Output` or a `Failure` (`NotStarted`, `TimedOut`, `Cancelled`); `CancelToken` stops the program and everything it started (own process group on Unix, `taskkill /T` on Windows); `CANCELLED`. Git, the updater, the simulator, the terminal's shell probes and the backup service use it; `ws-git` re-exports the token |
| **`ws-terminal`** | `Session` (PTY, `alacritty_terminal`, shell directory lookup), `Snapshot`/`Span`/`Cursor` (styled screen), `Palette`, `encode_key`, `encode_mouse`, `paste_bytes`, `dropped_paths`, scrollback `search` |
| **`ws-git`** | See [Git](./git.md): `summary`, `commit`, `amend_commit`, `branch_entries`, `switch_branch_with`, `revert_commit`, `cherry_pick`, `pull`, `push`, `fetch`, `start_merge`, `compare`… |
| **`ws-storage`** | `data_dir`, `write_atomic`/`write_json`/`read_json`, `Preferences`, `ProjectList`, `ProfileList`, `WindowPlacement` |
| **`ws-index`** | `ProjectIndex` (every file the ignore rules let through), `search` (find and replace across a folder), `fuzzy::{score, rank}`, `highlight::{Language, Role, Highlights}` |
| **`ws-hosting`** | `Account`, `Accounts`, `TokenStore` (`KeychainStore`, `MemoryStore`), `verify`, `repositories`, `pull_requests`, `create_pull_request`, `RepoRef`, `web_repository` |
| **`ws-notebook`** | The notes of a project and their revision checks, for the Notes extension and mobile access |
| **`ws-extensions`** | `Extension`, `Panel`, `Host`, `Event`, `Effect`, `View`/`Node`, `Task`, `Enablement`, `Registry` |
| **`ws-commitgen`** | `Config` (`commit.json`), `generate`, `split_diff`, `parse_message`, `system_prompt` |
| **`ws-conversation`** | `Provider` and `Protocol` (one adapter per assistant in `provider/`, see below), `Process` and `Start` (an assistant that talks in lines), `parse`, `Conversation`, `save` and `load_all`, `history` (`scan` and `report` over the assistants' session logs, priced by `prices.json`) |
| **`ws-language`** | `find_formatter` and `Formatter` (a project formatter, `rustfmt`, `gofmt` or Biome for Format Document), `find_server` (the project's own TypeScript server, else `typescript-language-server`), `Session` (`start`, `sync`, `close`), `Update`, `Problem`, `Severity` |
| **`ws-activity`** | `timed`, `record`, `error`, `entries`, `version`, `clear` (the newest 2000 lines are always kept in memory; `start`/`stop` also write a file): lines marked `INFO`, `SLOW` (over 500 ms) or `ERROR`: Git commands, requests, refresh and history reads, the commit message steps, and every error notification. `redact` (`redact_text`, `scan_diff`, `redact_diff`, `is_sensitive_file`) finds likely credentials by shape and hides their values; every log line goes through it |
| **`ws-updater`** | `check`, `prepare`, `install`, `SWAP_SCRIPT` (the file `src/swap.sh`, built in; macOS), `run_watcher` (Linux and Windows), `verify_signature`, `Release` |
| **`ws-extensions`** | See [Extensions](./extensions.md): `fetch_index`, `install`, `uninstall`, `installed`, `Available`, `Manifest`, and the sandboxed script runtime (`Script`, `Host`, `View`) |
| **`ws-version`** | `is_newer` |
| **`ws-browser-tools`** | `run` (the executable as a tool server: the Model Context Protocol on stdio), `definitions`, `thread_definitions`, `serve` and `call` (one line of JSON each way over `<data dir>/browser.sock`); see [window layout](./window-layout.md#the-browser) |
| **`ws-capture`** | `cargo run -p ws-capture -- window\|screen [--out FILE] [--delay SECONDS]`: saves a PNG (default `<data dir>/captures/`) with macOS `screencapture`; needs Accessibility and Screen Recording access for the terminal |
| **`ws-visual-check`** | `cargo run -p ws-visual-check -- <png> <x> <y> <w> <h>` samples a pixel; `… compare BASELINE ACTUAL` and `… baseline DIR NAME ACTUAL [--update]` compare a screenshot with the baseline of the platform it runs on (see [Testing](../apps/gcode-web/development/testing.md)) |

## Assistant adapters

Everything that differs between assistant programs is behind `ws_conversation::Provider` (`crates/conversation/src/provider/`): the
model list, the reasoning options, the account's limits, the session logs, the sign-in file, the one-off question that names a
conversation and, for an assistant that is shown as a conversation, its `Protocol` (how it is started, reading its lines,
writing messages and permission answers, telling that a session is gone). `stream_json.rs` speaks a JSON line stream,
`app_server.rs` with `app_server_protocol.rs` JSON-RPC. Names, icons, modes and the options that start and resume are data in
`crates/ui/assets/assistants.json`. An assistant is added by writing an adapter, listing it in `PROVIDERS` and adding its entry to
that file. The cost shown in a conversation is only what the program reports.

## Finding things quickly

| I want to change… | Start at |
| --- | --- |
| a key binding | `crates/app/src/lib.rs`, written with the macOS keys; `apps/gcode-desktop/tests/shortcuts.rs` says what Windows and Linux use |
| a menu item | `crates/ui/src/menus.rs` |
| what the branch menu shows | `workspace/render_menus.rs` (rows) and `workspace/branches.rs` (actions) |
| a Git operation | `crates/git/src/` — a module per concern (`status`, `diff`, `worktree_edit`, `command`, `remote`, `inspect`, `history`, …) re-exported by `lib.rs`; add a test in `crates/git/tests/`, then wire it in `workspace/` |
| a Settings page | `crates/ui/src/settings_window.rs`, and `crates/storage/src/preferences.rs` for the stored value |
| colors | `crates/ui/src/theme.rs` |
| a translation | `crates/ui/locales/` and [Localization](./localization.md) |
| the product's name, bundle id or environment prefix | `product.toml` (nowhere else) |
| a language's highlighting | `crates/ui/src/syntax.rs`, and `crates/ui/src/editor.rs` (`language_for`) |
| a file gCode saves | `crates/storage/src/` and [Persistence](./persistence.md) |

## Benchmarks and budgets

The baseline of whole workloads (idle cost, memory, first visible text, streaming frames, queue depth, rows read), with thresholds
from the spread of repeated runs, is in [Performance baseline](./performance-baseline.md).

A conversation draws only what is in sight (`chat.rs`, a `list` with an item for each block of a turn, such as the message, a
group of steps or the answer; `chat_rows.rs`), so a turn of hundreds of steps costs no more per frame than a short one. The
items are kept between frames: the transcript notes where it was changed (`ws-conversation` `items.rs`), only the turns from there
on are built again, and a frame without a change, as while typing, reads nothing of it. `--test chat_rows` prints what that reads,
allocates and takes for 10, 500 and 5,000 turns.
`cargo test --release -p ws-ui --test window chat_frames -- --ignored --nocapture` prints the time of a frame and of one save for a
conversation of `CHAT_TURNS` turns (500 by default), and of a frame in one turn of `CHAT_STEPS` steps (200 by default).
Progress saves made while a reply streams run in the background (`chat/saving.rs`).
Streaming text is taken in as it arrives and drawn at most once a frame, and not while its conversation is out of sight
(`chat/streaming.rs`, `stream_pace.rs`).

`bun run benchmark` prints `case,samples,median_us,p95_us` for the editor and Explorer paths (`crates/ui/benches/performance.rs`;
`<prefix>_BENCH_SAMPLES` sets the sample count). `scripts/ci/benchmark-budgets.csv` holds the largest p95 each case may have: four
times what a developer laptop measured, because shared CI runners are slower and noisier. The weekly **Quality → Benchmarks** job runs
the benchmark and `scripts/ci/check-benchmark-budgets.sh` fails on a case over budget, one without a budget, or a budgeted one that
did not run; `scripts/tests/benchmark_budgets.sh` keeps the budget list equal to the measured cases.
`scripts/ci/calibrate-budgets.sh results.csv [factor]` prints a new budgets file from a measured run, so a case that moved on purpose is
re-calibrated by one command and a reviewed diff. The recorded baselines (every case, and how to record startup, CPU, RSS and battery with
`scripts/dev/record-baseline.sh`) are in [Development → Performance](../apps/gcode-web/development/performance.md).

