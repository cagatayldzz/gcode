# Search & navigation

Use `⌘P` to find a file by name, `⇧⌘P` to find a command or switch projects, and `⇧⌘F` to find text in the open project.

## Go to File — `⌘P`

Type a few letters of a file name or path and press Enter to open it.

![Go to File matches wsr against file paths with letters in order, even when separated.](../static/images/file-search.svg)

- The project's file list comes from its saved **index** (every file the ignore rules let through), read in the background.
- Each keystroke is ranked off the interface thread, so typing never stalls; the 50 best matches are shown.
- Also in **File → Go to File…**.

## Command palette — `⇧⌘P`

A searchable list of everything gCode can do. It has two groups:

- **Commands** — the actions of the menus, each with its shortcut read from the live keymap.
- **Projects** — choose one to switch to it.

Choosing a command runs it exactly as the menu item or shortcut would; the palette adds no commands of its own. Find it under
**View → Command Palette…**.

## Search in project — `⇧⌘F`

1. Press `⇧⌘F` or select the magnifier at the top of the Explorer. Enter the text you want to find.
2. Add an **Include** or **Exclude** glob such as `crates/**/*.rs` to narrow the search. Use **Case sensitive**, **Whole word**, or **Regex** to control what matches.
3. Click a match to open its file at that line. Press `⌘↵` to open all results in a read-only editor tab.
4. To update matches, enter replacement text and choose **Replace**. Regex replacements can use capture groups. **Preserve case** keeps the case pattern of the original, such as `foo` → `bar` and `FOO` → `BAR`.

The app plans the replacement before writing files. If it reports that the replacement is too large, narrow the search to fewer files and try again.

:::tip[Ignored files]

Search respects `.gitignore` and `.git/info/exclude`, so `target/` and `node_modules/` stay out of results. Hidden files such as `.github/` are searched.

:::
