# Editor & performance

> **Opening a file must feel instant.** This page explains how gCode keeps that promise, and how highlighting and previews fit in.

## Opening files quickly

Measured in a development build, reading a file and building its editor take a few milliseconds. The real cost is **the first time the
highlighter draws a text** — up to ~0.1 s for a few tens of KB. So the work is moved out of the click:

```text
 pointer rests on a file in Explorer (120 ms)        click
        │  HOVER_PREPARE_DELAY                          │
        ▼                                               ▼
 EditorPanel::prefetch                            editor already built & highlighted
   reads the file, draws its editor
   out of sight for ½ s  ──────────────────────►  opens instantly
```

| Mechanism | Detail |
| --- | --- |
| **Editor cache** | `EditorPanel` keeps the editor of every file it has opened (`files`, up to 24). Files with unsaved changes are never dropped, and files in a tab of any project stay. Reopening is instant and keeps unsaved text, even after its tab was closed. |
| **Hover prefetch** | After 120 ms on a file (`HOVER_PREPARE_DELAY`), `prefetch` reads it and draws its editor out of sight for half a second. Files over **100 KB are skipped**: drawing them would stall the window, so they open on click and finish highlighting in the background. |
| **Language warm-up** | Shortly after launch the panel draws a few lines of each common language out of sight, one every 250 ms (`WARMUP_SAMPLES`), so the Kit's syntax definitions are loaded before the first real file. |
| **Optimized dependencies** | `Cargo.toml` sets `opt-level = 3` for dependencies in the dev profile; without it the highlighter is about ten times slower. |
| **Light debug information** | The dev profile keeps line tables only and 16 code units for the workspace crates. With full debug information and 256 units the `ws-ui` library was 430 MB and every rebuild left about 256 object files in `target` (hundreds of GB over weeks). Development launches run `scripts/build/prune-target.sh` in the background at most once an hour. Cleanup keeps the newest two copies per build kind and retains extra copies for up to 14 days while the profile's build cache stays below its 40 GiB budget. Above that budget it removes eligible copies oldest first. It preserves outputs touched in the last hour and skips profiles Cargo has locked. |
| **`ActiveTab`** | The panel sends `ActiveTab` whenever the shown tab changes; the workspace selects the same file or change in the sidebar. |

## Highlighting

Two systems cover all languages:

```text
 language_for(path)  (editor.rs)
   │
   ├─ "rust" "toml" "json" "markdown" "typescript" "tsx" "javascript" "html" "css"
   │  "python" "bash" "yaml" "swift" "go" "kotlin"
   │      └─► tree-sitter grammar via GPUI Kit's LanguageRegistry
   │
   └─ "dotenv" "gitignore" "dockerfile"
          └─► ws_index::highlight::Highlights::compute(language, text)
              the colors of the whole text are worked out ONCE as runs that cover it
              (newlines included); drawing only slices the runs
```

- **Grammars** cover the upstream [Tree-sitter parser list](https://tree-sitter.github.io/tree-sitter/#parsers). The workspace enables the
  GPUI Kit features it provides. The other parsers and published queries are registered in `crates/ui/src/syntax.rs` and shared by the editor and Git diffs.
  The Julia crate packages its query without a Rust constant, so the app bundles the query from its release commit
  [a8e1262](https://github.com/tree-sitter/tree-sitter-julia/tree/a8e1262997d5a45520a06cbe1b86c0737d507054) under its MIT license.
  The upstream Verilog crate supplies syntax trees without highlight captures.
- **Line-based languages** are classified by `ws-index` with no interface dependency, which is why they are unit-tested alone.
- A **language label** comes from `language_label` (for example `"kotlin" → "Kotlin"`).

### Adding a language

1. Add the file extension to `language_for` in `crates/ui/src/syntax.rs` and a label in `language_label` (`crates/ui/src/editor/view.rs`).
2. If the Kit has the grammar, enable its feature in the workspace `Cargo.toml`. Otherwise add the grammar crate to `crates/ui` and register it
   in `syntax.rs` with its upstream highlight query when available.
3. Add a sample to `WARMUP_SAMPLES` (and update the array length).
4. Add a test in `crates/ui/tests/syntax_highlighting.rs` that checks the grammar parses a representative example.

## Files and saving

- Only text files up to 2 MB open (images are previewed). A refused file shows a notification.
- Edits stay in the buffer until you save with ⌘S. Enable **Auto Save** in **Settings → Editor** to save after a 500 ms pause in typing.
- A background save compares the current file's resolved path and content hash with the editor's base version, or with the disk version
  approved in a conflict dialog. Storage stages the write atomically and rechecks the approved version before replacing the target.
  Deleted files can be recreated only after confirmation and only while the path is vacant.
- Closing a tab keeps its editor in memory. The owning panel checkpoints changed drafts in the profile's private recovery directory
  and reopens them as dirty tabs with the original base version. A successful save or explicit discard removes its draft.
  A checkpoint only clones each changed buffer's rope on the interface thread; `editor/recovery_writer.rs` encodes and writes it in the
  background and skips a state that a newer one replaced. Quitting and closing a window flush the queue and wait for it.

## Problems

`EditorPanel` tells a language server about JavaScript and TypeScript files (`ws-language`) after the user trusts the active project's
canonical root. Language servers and formatters have no approval of their own: they run code from the project, so they follow the
workspace trust of the project (`trust.json`, see persistence), which is asked once with *Enable Language Servers for This Project* or
*Trust Project*. A project switch drops the sessions of the project left and starts those of the one entered when it is trusted.
Revoking trust (*Revoke Project Trust*) drops the sessions, pending sync tasks and diagnostics and stops the formatters. Approvals that
older versions kept in `language_projects` of `preferences.json` are moved into the trusted projects at start. A ⌘-click or hover that finds no server tells the
user once why (`LanguageHint`): the project is not approved yet (with an Enable button), or no TypeScript server was found. `find_server` requires the file to resolve inside the approved root and looks up to that root for the
project's own TypeScript (`node_modules/@typescript/typescript-<platform>/lib/tsc --lsp --stdio`, then `node_modules/.bin/typescript-language-server`),
then for the bundled native TypeScript server in macOS app resources, then for a `typescript-language-server` on the path. A packaged macOS app includes the server and its standard library declarations. An approved project can use them without installing Node or a separate language server. One server runs per discovered project folder
(`languages`), with a FIFO writer, a framed reader and a watchdog. The transport limits incoming frame size, queued writes,
pending requests and diagnostic updates. The watchdog closes stalled initialization and expires unanswered requests. An unexpected
disconnect clears that server's diagnostics and triggers one delayed restart while the approval remains active:

- while initializing, the client coalesces edits into the latest document snapshot. It enqueues `initialized` and `didOpen` under the
  same lock before accepting changes or position requests;
- a file is sent when its editor is built, and again 300 ms after typing pauses (`SYNC_DELAY`); completions, hover and definition
  synchronize the current text before issuing their request;
- the wire uses UTF-16 columns. Provider responses and diagnostics are translated to the editor's character columns; versioned
  diagnostics for older text are dropped;
- the server answers a `textDocument/diagnostic` request (or pushes `publishDiagnostics`) and the result arrives through a channel;
- servers that advertise full semantic tokens supply symbol colors after opening a file and after the edit debounce. The editor layers these colors over Tree-sitter and discards stale replies, keeping syntax coloring available when the server has no semantic-token support;
- errors and warnings become the editor's own diagnostics (underlines and hover text) and fill the
  Problems panel, which the **Problems** command opens. A row in the panel opens the file at the problem.

## Formatting and Quick Fix

A project's entry in `projects.json` selects indentation, line endings on save, and optional format on save. **Format Document** (⇧⌥F) picks the
formatter by the file (`ws_language::find_formatter`, `crates/language/src/formatter.rs`):

1. The project's own formatter, when it configures one and has it installed: Biome (`biome.json`) or Prettier (a `.prettierrc*`,
   `prettier.config.*` or a `prettier` key in `package.json`), run from `node_modules/.bin`, or Bun's built-in formatter for supported
   files when `bunfig.toml` has a `[fmt]` section. Project formatters run in approved folders. Bun reads the current buffer
   through standard input and uses the project's formatting options.
2. The language server's formatting, when the file has a session that supports it.
3. The defaults: `rustfmt` (with the edition from `Cargo.toml`), `gofmt`, and Biome through `bun x` for JavaScript, TypeScript, JSON
   and CSS (approved folders only).

The programs are found on `PATH` and in the usual install folders (Homebrew, `~/.cargo/bin`, `~/.bun/bin`, `~/go/bin`). They run off the
interface thread with a 30 second limit; a failure (a syntax error, say) shows as a notification. **Format Selection** needs a
language server. A document-format request through a session uses the approved session. The edit list is validated against the original document using UTF-16 positions, then applied in one undoable
replacement. An edited or replaced buffer and a revoked language session invalidate the formatting result. Quick Fix supports
direct edits to the current file and verifies that the document has not changed since the action was offered.

## Go to definition

⌘-click on a name underlines it and opens its definition, in the same file or another (imports, and the declaration files of libraries in
`node_modules`). Each JavaScript and TypeScript editor gets a `DefinitionProvider` (`editor/definitions.rs`) that sends
`textDocument/definition` to the project's language server. The same file is handled by the editor itself; another file is sent as an
`OpenLocation` event, which the workspace opens (`allow_large` lifts the 2 MB limit to 16 MB for declaration files) and selects the name in.

## Path above the text

Under the tabs a line shows the open file's path from the project's folder, one step per folder, with the file's icon at the end
(`EditorPanel::render_breadcrumb`). A click on a step shows that folder or file in the Explorer. The breadcrumb, Explorer, and editor tabs share embedded SVGs for 50 extension types and common project files.

Each editor group has a scrollable tab strip with fixed split and menu buttons. **Show Opened Editors** searches that group's open
tabs in recently used order. The menu also closes all or saved tabs and controls the profile's preview-tab preference.

## Explorer marks

The Explorer colors what the uncommitted changes touch: a changed file takes the color of its kind (new, modified, deleted, renamed,
conflicted) and shows its one-letter mark; a folder that holds a changed file is colored and has a dot at its right. The file tabs
share the Explorer's status snapshot.

## Image previews

PNG, JPEG, WebP, ICO, SVG, and ICNS previews are decoded **off the interface thread**. For an SVG in Changes, Preview renders the last-commit and working-tree
versions side by side on demand (`ws_git::file_versions`, capped at 16 MB per image).

## Lists that stay smooth

Long lists use **virtualization**: only the rows in view are built, laid out and drawn.

| List | Mechanism |
| --- | --- |
| Explorer rows | `uniform_list` |
| Project search results | `uniform_list` |
| Changes list | Kit `v_virtual_list` with a fixed row height (`CHANGE_ROW_HEIGHT`) |
| Files of a commit | Kit `v_virtual_list` (`FILE_ROW_HEIGHT`) |
| All changes diff | the Kit `Diff` virtualizes itself |

A `v_virtual_list` needs every row's height before it draws and lays rows out at their content width, so these rows have a **fixed height
and an explicit width** taken from the list's last measured bounds. Row sizes are cached and rebuilt only when the row count changes.

## Measuring

Do not guess; measure the step, then the frames after it. See [Development → Performance](../apps/gcode-web/development/performance.md) for the benchmark
suite and the profiling recipes.

## Markdown preview

The **Preview** button above a `.md` or `.markdown` file shows the formatted text beside the source; it follows the unsaved buffer.
Documents over 512 KB are not formatted. Only `http`, `https` and `mailto` links open, and images load only from the document's own
folder (`ws_ui::markdown_safety`), so showing a document contacts no server.

Each editor group keeps one copy of the text its preview draws (`ws_ui::preview_text`), at most 512 KB, and makes it again only
when the buffer changes, so a redraw or a scroll hands the renderer the same string. A frame that draws no preview text (closed,
another tab, too large) releases the copy; `ResourceCensus::markdown_preview_bytes` counts it.

## Structured viewers

A `.json` file has a **Tree** button and a `.csv` or `.tsv` file a **Table** button, which show the view beside the source; it follows
the unsaved text. A file that is not text (a zero byte or invalid UTF-8 at its start) opens as read-only hexadecimal. The readers are
`ws_index::structured`, all bounded: documents up to 1 MB, 10 000 tree entries, 5 000 rows by 100 columns, the first 256 KB of a binary
file. `ws_ui::structured_view` draws them with virtual lists.

## Language servers

A server is chosen per file and kept per `(root, family)`, so a TypeScript and a Rust server can share a folder. The adapters are the
table `ws_language::ADAPTERS`; `ws_language::find_server_with` picks the program and the project folder:

| Family | Programs tried | Project folder |
| --- | --- | --- |
| TypeScript and JavaScript | the project's own, the bundled one, `typescript-language-server` | `tsconfig.json`, `jsconfig.json`, `package.json`, `.git` |
| Rust | `rust-analyzer` | the outermost `Cargo.toml` (without one there is no server) |
| Python | `pyright-langserver`, `basedpyright-langserver`, `pylsp` (the project's `.venv`/`venv` first) | `pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt`, `.git` |
| Go | `gopls` | the outermost `go.work`, else the nearest `go.mod` or `.git` |
| Swift | `sourcekit-lsp` | `Package.swift`, `.git` |
| C, C++, Objective-C | `clangd` | `compile_commands.json`, `compile_flags.txt`, `CMakeLists.txt`, `.clangd`, `Makefile`, `.git` |

Project folders are searched only inside the trusted root. **Settings → Language servers** shows for each family whether its program was
found or is running, copies the install command, installs a missing server after the user agrees in a dialog (`language_server_install`, which runs that command through the login shell and can be cancelled), turns a family off, chooses another program and
restarts the running servers. The choices are `enabled_language_servers`, `offered_language_servers` and `language_server_programs` in `preferences.json`; a
change restarts the servers of the open files.

Every server is off until the user turns it on. The first time a file of a language is opened in a trusted project whose server is installed, a notice that stays until it is closed offers it, with a **Turn on** button (`offer_language_server`; each family is offered once, remembered in `offered_language_servers`). Settings → Language servers has the same switches.
Servers start only for a folder the user trusted (the **Trust Project** command), because a server runs project code: Cargo build
scripts and procedural macros for rust-analyzer, the project's environment for Python. A server that stops is restarted after 0.75 s,
then 1.5 s, 3 s… (at most 30 s), and after five stops within five minutes it is left stopped with a notification (`ws_language::Backoff`).
A server that stops before it answers the initialization (`Session::started` is false: a rustup shim whose component is not installed, a program of the wrong
kind) is never restarted, since it would stop the same way each time. One notification gives the first line it wrote to its error output
(`Session::exit_detail`, the beginning of which is kept while the rest is drained) and the install command of its family.

## Rename Symbol

**Rename Symbol** (command palette) asks for the new name, sends `textDocument/rename` to the file's server and reads the returned
workspace edit (`ws_language::parse_workspace_edit`). Only text edits inside the trusted folder are accepted; a server that asks to
create, rename or delete a file, or to write elsewhere, is refused whole. The edits are applied to the current text of each file
(`preview`, UTF-16 columns) and listed with their counts. **Apply** writes only if every file still has the text the preview was made
from (`ws_language::stale_file`); open files change through the editor so undo works, the others are written to disk. **Find All
References** lists every use of the symbol under the cursor.

## Project search

Search and replace across a project (`ws_index::search`, `workspace/search.rs`) takes include and exclude globs and has case-sensitive,
whole-word, regular-expression and preserve-case switches. It skips what the Git ignore rules skip. A replacement is planned before any
file is written, and one that is too large is refused. The iPhone app uses the same engine. See the
[user guide](../apps/gcode-web/guide/search.md).

Memory does not grow with the number of matches. Up to 10,000 matches are shown, the first in path order, while all are counted:
workers hand their previews over in batches and the surplus is dropped while the search runs (`PREVIEW_BATCH`). A replacement
plan holds at most 64 MiB of old and new text across all folders of a window; going over it stops the reading and gives no plan,
and so does changing or closing the search. Both searches and plans check for a stop between lines and matches.

## Large files

A file opens up to 2 MiB (16 MiB when a definition leads to it). From 1 MiB (`ws_ui::large_file`) the file is not sent to a language server; everything else keeps working.

## Snippets

**Insert Snippet** (command palette) lists the snippets of the file's language: the built-in ones of `crates/index/src/snippets.json`
and those in `snippets.json` next to the profile's `preferences.json`, which come first and replace built-in ones of the same name:

```json
{ "snippets": [{ "language": "rust", "name": "Main", "body": "fn main() {\n\t$0\n}" }] }
```

`${1:text}` is a placeholder (the first is selected), `$0` is where the cursor ends up, and a tab becomes the file's indentation.

A language server whose last open file was closed is shut down; opening a file of the project starts it again (`release_problems`). Exited servers are
restarted with the backoff above or left stopped with a notification. Terminal event queues and redraw coalescing were not changed.

## Go to symbol in project

**Go to Symbol in Project** asks for part of a name and sends `workspace/symbol` to the active file's language server. The answer is read by
`ws_language::parse_workspace_symbols`: only files inside the trusted project folder with a position are kept, at most 200, and choosing
one opens it at its line.

## Memory budget

At most `MAX_READY_FILES` files and `MAX_READY_BYTES` of text keep an editor (`editor_budget.rs`). Beyond that the least recently used
one is dropped, never a tab of the project on screen or a file with unsaved text. A dropped tab of another project is read from disk
again, at the same cursor, when it is shown. Diffs are drawn from a virtual list, and files too large to preview are refused. Measure
with `bun run benchmark` (`project/switch`, `git/large_file_diff`).
