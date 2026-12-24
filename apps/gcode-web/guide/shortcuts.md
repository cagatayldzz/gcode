# Keyboard shortcuts

Run **Keyboard Shortcuts** from the command palette to see the active shortcuts. You can also press `⇧⌘P` to find a command and see its key binding beside it.

## Everywhere

| Shortcut | Action |
| --- | --- |
| `⌘P` | Go to File |
| `⇧⌘P` | Command palette |
| `⇧⌘F` | Search in project |
| `⌘S` | Save the open file |
| `⌘W` | Close the open editor tab; pressed again, the remaining tabs from the last to the first (never the window). In a terminal it does nothing, so a running terminal is never closed by accident |
| `⌥⌘B` | Show or hide the panel of files and changes |
| `⌥⌘2` / `⌥⌘3` | Show Files or Changes in the side panel |
| `⌥⌘4` | Review a pull request |
| `⌥⌘5` / `⌥⌘6` | Show the project's terminals or the Simulator |
| `⌘J` | Show or hide the terminals |
| `⌥⌘J` | Move the terminals: right of the editor, below it, the whole area |
| `⇧⌘O` | New thread |
| `⌘\` | Show or hide the split editor |
| `⌥⌘E` | Give the second group the whole main area |
| `⌥⌘Z` | Zen Mode |
| `⇧⌘M` | Mention projects (in terminals) |
| `⇧⌘G` | Open the repository on its hosting service |
| `⌘T` | New terminal tab (shows the terminals) |
| `⌘D` / `⇧⌘D` | Split the terminal pane side by side / one above the other |
| `⌘,` | Settings |
| `⌘Q` | Quit |

## Editor

| Shortcut | Action |
| --- | --- |
| `⌘F` | Find in the file: a widget at the top right of the editor with the selected text as the query, **Aa** (match case), the match count (`3 of 8`), previous / next (`⇧↵` / `↵`) and close (`Esc`). The matches are highlighted in the text |
| `⌥⌘F` | Find and replace: the same widget with the replace row open (`↵` in the replace field replaces one, `⌥⌘↵` or **All** replaces every match; both are off while nothing matches). The arrow at its left opens or closes the row |
| `⇧⌘F` | Search in project, also while the editor has the focus |
| `⌘K` `⌘C` | Add line comment to the selected lines |
| `⌘K` `⌘U` | Remove line comment |
| `⌘D` | Add the next occurrence: selects the word at the cursor, then each press adds the next place the selected text occurs (wraps around the file). In a terminal, `⌘D` still splits the pane |
| `⌘/` | Toggle line comment: off when every line is already a comment, else on |
| `F9` | Set or remove a breakpoint on the cursor's line (Rust and Python) |
| `⇧F9` | Debug the test the cursor is in |
| `F8` / `F10` / `F11` / `⇧F11` / `⇧F5` | While debugging: continue / step over / step into / step out / stop |

The marker follows the language: `//` (Rust, JavaScript, TypeScript, Go, Swift, Kotlin), `#` (Python, shell, YAML, TOML, `.env`, Dockerfile,
`.gitignore`), `<!-- -->` (HTML, Markdown) and `/* */` (CSS). A language without comments, such as JSON, says so in a notification.

## Moving without a pointer

`Tab` and `⇧Tab` move through buttons, rail entries, rows and cards, and an outline shows where the keyboard is; `Enter` or `Space`
activates what has it. In the editor, terminals and text fields that take `Tab` themselves, use the shortcuts above or the command
palette (`⇧⌘P`), which reaches every command.

## Git lists

| Shortcut | Action |
| --- | --- |
| `↑` / `↓` | In the **Changes** list: show the diff of the file above / below the chosen one. In **History**: the commit above / below. Click a row first so the list has the keyboard; with none chosen `↓` takes the first row and `↑` the last. The list scrolls only when the row is out of view |

## Search results

| Shortcut | Action |
| --- | --- |
| `⌘↵` | Open all results as a read-only editor tab |

## Terminal

| Shortcut | Action |
| --- | --- |
| `⌘C` / `⌘V` | Copy / paste |
| `⌘K` | Clear the scrollback |
| `⇧PageUp` / `⇧PageDown` | Scroll the history by a screen |
| `⇧Home` / `⇧End` | Jump to the oldest / latest output |
| `⌥←` / `⌥→` | Move by word |
| `⌘←` / `⌘→` | Move to the start / end of the line |
| `⇧←` `⇧→` `⇧↑` `⇧↓` | Move the end of the selection |

Everything without a shortcut is in the command palette.
