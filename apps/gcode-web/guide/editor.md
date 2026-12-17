# Explorer & editor

Use **Explorer** to browse the open project. Single-click a file for a preview, double-click to keep its tab open, and press `⌘S` to save. Use [Go to File](./search.md) when you know part of the filename.

## Explorer

The **Explorer** is the sidebar's folder tree for the open project. A row at the top shows the project's name and four buttons:

| Button | Does |
| --- | --- |
| New file | Creates a file inside the selected folder, next to the selected file, or in the project folder. Type the name and press Enter; `dir/name.rs` creates the subfolder too. |
| New folder | The same, for a folder. |
| Refresh | Reads the tree again. |
| Collapse folders | Folds every open folder. |

Behavior worth knowing:

- Files Git ignores are dimmed. The tree shows folders and files from the **index** of the project, not a fresh walk on every click.
- **Single click** on a file *previews* it (the tab is replaced by the next preview); **double click** keeps it open.
- Hovering a file for a moment prepares its editor out of sight, so the click that follows opens instantly
  (see [Opening files quickly](../../../docs/editor.md#opening-files-quickly)).
- Indent guides mark the folder you are pointing at.
- Right-click a file or folder for its menu: open as a preview or in a read-only side preview, **Open With** the system's default app, **Reveal in Finder**, a file **Timeline** (the commits that touched it), **Cut / Copy / Paste**, **Copy Path** / **Copy Relative Path**, **Rename** and **Delete** (the file moves to the Trash).
- Text size follows **Settings → Editor → Explorer font size** (14 px by default).

## The editor

- **Open and close files.** Click an existing tab to switch to it. The Explorer follows the active file. Click **×** or press `⌘W` to close the current editor tab.
- **Save your work.** A dot beside the filename marks unsaved edits. Press `⌘S` to save.
- **Handle changes from another process.** Choose **Compare Changes** to inspect the difference, **Reload and Discard Edits** to use the disk version, or **Save As…** to keep your edits in a new file. **Overwrite** and **Recreate File** write to the original path. A later disk change asks for a new decision.
- **Recover a draft.** Closing a tab with unsaved edits asks whether to save them (Save, Don't Save or Cancel); a file you chose not to save is dropped. Restarting restores drafts in the project where you edited them, including drafts for deleted files. After a crash, the latest background checkpoint is restored. `⌘Q` saves pending drafts before quitting.

Text files can be up to 2 MB. [Supported images](#images) open in a preview. The red window button minimizes the window and keeps terminals running. Use `⌘Q` to quit the app.

### Split editor

Choose **Toggle Split Editor** in the Command Palette, or right-click a file in Explorer and choose **Edit in Split**.
Each group has its own tabs, selection and cursor. Opening a file that already has an editable buffer returns to its group.
**Open to the Side** still opens a read-only preview.

Drag the divider to resize the groups. Hiding the split keeps its tabs and unsaved edits. Each project remembers its split
while the window is open. Unsaved drafts are recovered in the main editor after a restart.

### Formatting and Quick Fix

With a project language server enabled, run **Format Document** from the Command Palette. The server must support document
formatting. **Quick Fix** in the Command Palette or **Control-.** offers fixes at the cursor from the language server. The menu
offers fixes that directly edit the current file.

Open **Project Settings → Editor** to set tab width, tabs or spaces, and line endings on save. **Preserve** keeps the buffer's
line endings. **Format on save using the language server** runs formatting before an ordinary save. If the formatter is unavailable
or reports an error, the app shows the error and saves the current text. Edits made while formatting cause the result to be rejected.

### Syntax highlighting

Highlighting comes from tree-sitter grammars through GPUI Kit, plus a few line-based languages gCode colors itself. The dark theme uses GitHub's colors.

| Source | Languages |
| --- | --- |
| Grammars | Rust, TOML, JSON / JSONC, Markdown, TypeScript, TSX, JavaScript, Vue, HTML, CSS, Python, Bash / zsh, YAML, Swift, Go, **Kotlin**. Also by extension: `.mts` / `.cts`, `.scss`, `.mdx`, `.xml` / `.svg` / `.plist`, `.pyi`, `.json5`; and by name: `Cargo.lock`, `bun.lock`, `.zshrc`, `.bashrc`, `.babelrc` |
| Line-based | `.env`, `.gitignore`, Dockerfile |
| Anything else | Plain text |

The status bar shows the language of the open file.

Language servers are off until you turn them on: the first time you open a file of a language whose server is installed, a notice
with a **Turn on** button stays on screen until you close it, and **Settings → Language servers** has a switch for each. Sticky scroll and inline
blame are experiments in **Settings → Experimental**.

To use JavaScript and TypeScript diagnostics, completion, hover and Go to Definition, open the Command Palette with ⇧⌘P and choose
**Enable Language Servers for This Project** (⌘-clicking a name in a project that is not approved yet offers the same with an **Enable** button).
Confirm only for a project whose code you trust. The approval is remembered for that project, so it is asked once.
**Disable Language Servers for This Project** ends it and forgets it. Completion suggestions appear while typing, or with **Control-Space**.
Hover over a symbol to see its type and documentation. Suggestions support plain-text edits. Automatic imports requiring additional edits
or a separate completion-resolution request are outside this workflow.

### Images

PNG, SVG, and macOS ICNS files show an image preview. For an SVG, use **Source** to edit it and **Preview** to see the result.

### Minimap

Files with at least 80 lines show a **minimap** at the right edge. Click anywhere in it to jump there, or drag the highlighted region
to scroll through the file.

### Zoom and font size

The editor has a zoom button in its title bar (also **Zoom In** in the `…` menu). **Settings → Editor → Font size** sets the size of
code in the editor and in a file's changes, from 9 to 24 px (13 by default). The terminal keeps its own size.

## Sidebar and status bar

Drag the sidebar's edge to resize it (200–960 px). It keeps that width when the window is resized; only the main area changes.

The thin **status bar** under the editor appears in the Explorer view only, not in the Git view or under the terminals:

![The status bar shows the branch and changed files, project folder, cursor position, indentation, encoding, line endings and language.](../static/images/editor-status-bar.svg)
