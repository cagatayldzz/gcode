# Session host

Terminals that survive the interface: a process of the user's own that owns them, and the protocol to reach it. It lives in
`crates/runtime` (`ws-runtime`: host, protocol and client; `src/bin/ws-session-host.rs` is the executable).

**Status.** On macOS the app's login shells run in the host, so their commands go on while the app is closed, restarted or
updated. Scripts, SSH connections, debuggers and assistant sessions started by the app are still its own and end with it. What is
missing is listed at the end.

## In the app

`ws_terminal::Session` has two backends. `spawn_hosted` and `reattach` (`crates/terminal/src/hosted.rs`) build the same emulator a
local session has and feed it the snapshot and then the output; keys and sizes are sent from a thread of their own, so typing never
waits for the host. `crates/ui/src/session_host.rs` decides which backend a new terminal gets.

| Moment | What happens |
| --- | --- |
| New shell, host available | It is created in the host, which is started first if none answers (at most two seconds) |
| Host cannot take it | The shell runs in the app, and a notification says it will end with the app |
| A pane, tab or window is closed | The program is ended |
| The app quits or restarts | Shells with a program in the foreground stay; idle shells end; a host left with nothing running is stopped |
| A project's terminals are next needed | Each kept shell of the project comes back in a tab of its own, behind the tab in use; one that ended meanwhile is forgotten |
| Safe mode | Nothing is brought back |
| The host is gone | The pane says so. Nothing is started again |

The host is available when its executable lies next to the app's (the macOS bundle) and **Keep commands running** is on in the
terminal settings. A terminal is stored with its project folder and the key of its shell integration marks; the values that an
export redacts are read again from the project's grants. After reattaching, commands run before are no longer marked as blocks,
and splits are not restored.

Looking for kept terminals and attaching them happens on the background executor (`crates/ui/src/workspace/kept_terminals.rs`), so
a slow host does not hold up the window. A shell that would be started for an empty terminal area waits until the answer is known.

| Answer | What the window does |
| --- | --- |
| No host runs | Starts the shell that was waited for, and looks again on the next visit |
| The host lists its terminals, also none | Attaches the project's free ones and does not ask again |
| The host does not answer, or an attach fails | Asks twice more (after 0.5 and 2 seconds), then says so and starts no shell in its place; the next visit asks again |

A terminal opened by hand does not wait. A terminal attached for a project that has left the window meanwhile is detached, not
ended.

## Ownership

| Owned by the host | Owned by the app |
| --- | --- |
| The pseudo-terminals and the programs on them | Windows, tabs and panes, and which hosted terminal each pane shows |
| An emulator of each terminal: screen, history, title, modes | An emulator per shown pane, built from a snapshot and fed the output |
| Exit statuses, until the terminal is closed | Which project a terminal belongs to, and trust and credential decisions |

The host starts a program only for a `create` request. It never starts one again by itself: a terminal that ended stays listed with
its last screen until a client closes it, and a terminal that is gone (the host was restarted) is reported as gone.

## Files and authentication

The host serves one folder, `runtime/` in the data directory, given as its only argument.

| File | Purpose |
| --- | --- |
| `host.sock` | The Unix socket |
| `token` | A new random key per host start; a client has to present it |
| `host.lock` | Locked while a host runs, so there is only one; a socket left by a crash is removed by the next host |

The folder is `0700` and must belong to the user; the socket and the token are `0600`. Another user cannot reach the socket. A
program running **as the same user** can read the token and control the terminals, as it could control them through the system's own
means; the host is not a boundary against it. Nothing is reachable over the network.

The socket's path has to fit the system's limit (104 bytes on macOS), so a very deep data directory cannot hold a host.

## Trust and credentials

The host decides nothing about trust. The app does, as for its own terminals, and sends each program exactly the variables it may
have, granted secrets included. Variables travel over the socket only, are never written to disk or logged, and stay in the memory of
the program they were given to. `Client::connect_or_launch` starts the host with an empty environment, so tokens in the app's own
environment do not stay behind in a process that outlives it. A revoked grant does not take a secret back from a program that is
already running.

## Protocol

A frame is two little-endian lengths, a JSON header and a byte body (`ws_runtime::protocol`). Terminal bytes travel in the body. A
header is at most 1 MiB and a body 32 MiB.

The client first sends `hello` with the token and the oldest and newest version it speaks. The host answers with the newest version
both speak, or refuses with its own range. Within a version, fields may be added and unknown ones are ignored; anything else needs a
new version, and a host keeps running across app updates, so a newer app has to keep speaking the older version for as long as it
wants to reach an older host.

| Request | Effect |
| --- | --- |
| `list` | The terminals with program, title, exit status, the creator's note and whether someone controls them |
| `create` | Start a program or the login shell, with folder, variables, size, history length and a note of the client's own |
| `attach` | The screen as it is (body), its size and output number; then `output` events. Optionally take control if free |
| `detach` | Stop receiving; the program goes on |
| `control` | Take control from whoever has it |
| `input`, `resize` | Keys and size; only the client in control may |
| `close` | End the program and forget the terminal |
| `shutdown` | Stop the host; refused while programs run unless forced |

Events: `output` (numbered per terminal), `exited`, `foreground` (another process group took the terminal), `control` (taken by
someone else).

### Attach and ordering

Output is taken into the host's emulator and queued for followers under one lock, and so is the answer to `attach`. A client
therefore gets the screen and then every piece of output after it, in order, with consecutive numbers. The screen is sent as the
escape sequences that draw it again, followed by the start of a sequence that the program had not finished.

The snapshot holds text, colors, attributes, wrapped lines, history, cursor and the input modes. It does not hold the screen behind
the alternate screen, the scroll region, tab stops, hyperlinks, underline colors or the working directory.

The host answers the questions programs ask a terminal (cursor position and the like), so a client's emulator must not answer them.
Color questions are not answered.

### One owner for input and size

A terminal has at most one client in control. Attaching takes it only when it is free; `control` takes it over and tells the
previous owner. The other clients see the output and cannot type or resize. Leaving frees it.

A refusal carries `refusal`: `control` (not in control) or `busy` (the program is not reading). Nothing of a refused request was
done.

### Input that does not arrive

The app never lets a refusal pass unseen (`ws_terminal::InputState`, shown over the pane):

| Case | What the app does |
| --- | --- |
| `busy` | The same piece is offered again for up to a second, in order; then input pauses |
| Any other refusal | Input pauses |
| No answer, or the socket failed | Input pauses; the piece is not sent again, as it may have arrived |
| Another client took control | The pane is read-only until **Take control**, which also gives the program the pane's size |
| A size could not be set | A notice; typing goes on |

While input is paused or the pane is read-only, what is typed is discarded, never kept for later. **Resume typing** ends a pause.

### Bounds

History is at most 100 000 lines per terminal and there are at most 64 terminals. The host never waits for a client: one that has
more than 64 MiB unread is disconnected, and attaches again to get the screen afresh. Up to 256 pieces of input wait for a program
that is not reading; more is refused.

## Lifetime

The host runs until `shutdown`, or until it is killed or the user logs out; then its programs get the terminal's hang-up as they
would from any terminal. It does not survive a restart of the computer and does not restart anything afterwards.

## Not built yet

- Splits and the order of tabs are not restored; background jobs of a shell whose prompt is idle end at quit, as before.
- Scripts, SSH connections, debuggers and assistant sessions do not use the host.
- Only macOS uses it. The Linux build compiles the same code and has not been run, and its updater replaces only the app's
  executable. Windows has no implementation. Both keep shells inside the app.
