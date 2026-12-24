# Terminals

The terminal stack has two halves with a clean seam between them: **`ws-terminal`** (no interface) runs the shell and models the
screen; **`Terminal`** in `crates/ui/src/terminal.rs` draws it and turns input into bytes.

```text
 ┌──────────── crates/ui ───────────┐      ┌────────── crates/terminal ──────────┐
 │ Terminal (a GPUI view)           │      │ Session                              │
 │   keys ──► encode_key ───────────┼─────►│   PTY  ◄──►  login shell             │
 │   mouse ─► encode_mouse ─────────┼─────►│   alacritty_terminal  (the screen)   │
 │   paste ─► paste_bytes           │      │                                      │
 │                                  │◄─────┼── SessionEvent ◄── reader thread     │
 │   render ─► Session::snapshot() ◄┼──────│   Snapshot { spans, cursor, … }      │
 └──────────────────────────────────┘      └──────────────────────────────────────┘
```

## Data flow

1. `Terminal::start` opens a PTY and the login shell through `Session::spawn`; a thread feeds the shell's output to `alacritty_terminal`.
2. The thread reports `SessionEvent` — `Wakeup`, `Title`, `Directory`, `ClipboardStore`, `Exit` — by callback into a channel. `Terminal`
   receives them in a task (`_events_task`), **coalescing bursts of wakeups**, and calls `cx.notify()`.
3. Each render fits the PTY to the panel (`Session::resize`) and takes a `Snapshot`: styled spans, resolved RGB colors and the cursor.
   `Session::modes` tells the view whether a program wants mouse, alternate-screen or focus reports.
4. Keys go through `encode_key` to the PTY. `⌘C`, `⌘V` and `⌘K` are handled by the view itself.
5. On Unix, each login shell's activity task checks the PTY's **foreground process group** off the interface thread. The workspace updates
   the project tab and the Terminal button when a foreground job takes or returns control of the PTY.

Queued events are bounded where a program controls their rate: one redraw and one title wait at a time, the title being the newest one.

Each session keeps `Preferences::terminal_scrollback` lines of history (10 000 unless chosen, never more than 100 000). The choice applies
to terminals started afterwards.

## Why it is split this way

| Choice | Reason |
| --- | --- |
| Emulation in a library with no GPUI | The tests run **real programs** (`/bin/sh -c …`) through a PTY without opening a window. |
| `Snapshot` instead of sharing the grid | The view reads a small immutable value per frame; the reader thread never waits on drawing. |
| Coalesced wakeups | A program printing thousands of lines produces one redraw per frame, not one per chunk. |
| Key/mouse encoding as pure functions | `encode_key(key, text, mods, app_cursor)` and `encode_mouse(event, sgr)` are table-testable. |

## Selection and mouse

Selection math (words, paths, lines, extending with the arrow keys) is plain data in `crates/ui/src/selection.rs`, tested without a
window. Programs that follow the mouse receive clicks, drags and the wheel; holding `⇧` selects text instead. Copying joins lines that only
wrapped at the screen edge.

## Project scripts

`ws_terminal::project_scripts` reads root manifests and builds literal argument lists. The workspace starts these commands only
on an explicit script action and puts each run in its own tab of the existing project terminal arrangement. The PTY forwards
the exit status after draining output, so exited script tabs can retain their last screen. Run state belongs to the project
in the current window. A restart waits for the previous child to exit before launching a replacement.

## Node debugger

**Debug Current File with Node** (F5) opens a separate terminal with Node's inspector for a saved JavaScript or supported TypeScript entry point. Use `setBreakpoint(line)` to set a breakpoint, `next` to step over a line, and `repl` to inspect variables in the paused process. The project must have a compatible Node executable available on the application's PATH.

## Inherited environment

A shell and a project script keep the environment the app was started with, because the user's own tools (a cloud CLI, a package registry) rely on it. An **agent
session** does not: it starts through `/usr/bin/env -u NAME …`, which removes the inherited variables that hold or give access to credentials (`ws_terminal::is_credential_name`: names
with TOKEN, SECRET, PASSWORD, API_KEY and similar, the `AWS_`/`AZURE_`/`GCP_` families, the SSH agent socket, `KUBECONFIG`). The app's own environment is not changed, so Git operations of the app keep working.
Two things stay: secrets the user granted to agents (see hosting), and the names the user listed in `agent_environment` of `preferences.json` (an array of variable names, for example
the API key an agent tool reads from the environment). Without the list, an agent tool that reads a key from the environment starts without it.

## Event queue

Output is read by the PTY thread and drawn by the interface, so the events between them are bounded: redraws are coalesced (one queued
wakeup covers any number that follow), only the newest title waits, a bell is dropped (it does nothing here), and at most 256 other
events (clipboard stores, directory changes) wait at once; further ones are dropped. The exit is never dropped, so the tab always closes.
Output itself is never dropped: it goes straight into the terminal grid, which a redraw reads.
Redraws for new output are at least 33 ms apart, and a terminal that was not drawn since the last request (it is not on screen) asks for
no further ones, so a build in a hidden tab does not redraw the window.

The file watcher has the same concern: `ProjectWatcher` remembers the ignored folders it met and skips what is written below them, and
`ChangeThrottle` (`crates/ui/src/refresh_gate.rs`) reads the repository at most every two seconds while changes keep arriving.

## Running commands

**Terminal: Show Running Commands** lists the terminals of every project that have foreground work, with the command line (the
program's name without shell integration), how long it has run and the last line it printed; the list is read again every second.
**Stop** sends Ctrl+C, like the key does.
**Force quit** ends the whole shell and what it started (`Session::terminate`, a kill of the process group), for a program that ignores
Ctrl+C; the tab then closes. Nothing is stopped without a click.

## Layout presets

**Terminal Layout: One per Tab / Two Columns / Two Rows / Grid** (command palette) rearranges the panes of the shown tab and starts
the shells it lacks. No running shell is closed: panes beyond the preset move to tabs of their own (`Arrangement::arrange`).

## Account in use

A terminal signs agents in as the account marked **In use** under **Settings → Accounts**. A new shell gets the account's folder in
the agent's variable (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`). The choice is also written to `shell-integration/accounts` in the data
directory, which zsh and bash read before every command, so open terminals follow a change. With shell integration off, and in other
shells, only terminals opened after the change follow it. A program that is already running keeps its account.

## Shell integration

New zsh and bash shells load a small script (`crates/terminal/shell`, written to `shell-integration/` in the data directory) that
marks where a command starts and how it ends; **Settings → Shell integration** turns it off. zsh is pointed at it through `ZDOTDIR`,
which the script restores before reading anything of the user's; bash loads it from `PROMPT_COMMAND`. The marks are title sequences
carrying a key made for that session and removed from the environment, so printed text cannot add commands. Other shells are
untouched.

**Terminal: Command History…** searches the commands with their exit status, shows and copies what each one printed, types one at
the prompt without running it, copies it or scrolls to it. **Terminal: Export Output…** previews the history with secrets replaced (values the app gave the shell, common token
formats, credential assignments, authorization headers, URL passwords, private keys) before saving. This cannot find every secret.

## Command blocks

With shell integration the scripts also wrap the prompt and the command line in an OSC 8 hyperlink that carries the session's key and
the command's number. Terminal cells keep it through scrolling and reflow, so `Session::command_blocks` finds where each command and
its output are without guessing from the text, and printed text cannot forge a boundary. The mark is not a link: it is left out of
the snapshot's hyperlinks.

The view draws a line above each command and a bar beside its first row (green succeeded, red failed, yellow running). `⌘↑` and `⌘↓`
(`Ctrl+Shift+↑/↓` elsewhere) jump between commands. A block's output is gone once its lines leave the scrollback or are cleared.
With a prompt of several lines, all of them belong to the command they introduce.

## SSH connections

**Terminal: New SSH Session** runs the user's own `ssh`. It exits with status 255 for its own failures, so in that case the pane stays
with its last lines and a notice (`ws_terminal::ssh_failure`) that names the reason it printed and what to do, with **Reconnect** and
**Close**. **Restart** on such a pane reconnects too. Any other exit closes the pane. A restored layout starts local shells in place of
SSH panes.
