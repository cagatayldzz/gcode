# Platform support

Choose the archive for your system from the [latest release](https://github.com/cagatayldzz/gcode/releases/latest). The archive name ends with one of the suffixes below. Each release includes a SHA256 checksum manifest.

| Platform | OS baseline and architecture | Release archive suffix | Validation | Updates |
| --- | --- | --- | --- | --- |
| macOS | macOS 15 or later, Apple Silicon | `macos-arm64.zip` | Full Rust workspace tests on macOS 15 before each release, including headless window rendering. The bundle is signed and notarized. | [In-app download and installation](./settings.md#updates) |
| Linux | x86-64 and AArch64, built on Ubuntu 24.04 runners | `linux-x86_64.tar.gz`, `linux-aarch64.tar.gz` | Core Rust tests on Ubuntu 24.04 x86-64. Both architectures build and package in release automation. Desktop features and other distributions have no validated support baseline. | In-app, in releases signed with the publisher's update key; otherwise download and extract a new archive |
| Windows | x86-64, built on Windows Server 2025 runners | `windows-x86_64.zip` | The executable builds and packages in release automation. Desktop features and minimum client Windows versions have no validated support baseline. | In-app, in releases signed with the publisher's update key; otherwise download and extract a new archive |

The macOS workspace suite covers editor, Git, terminal, hosting, and AI commit generation behavior. Linux desktop builds use native graphics
and window-system libraries. Each desktop release runs these tests on Windows and Linux:

| Checked | Windows | Linux |
| --- | --- | --- |
| Terminal: output, exit code, typed input, Control+C, stopping a program | ConPTY | Unix pseudo-terminal |
| Folders with spaces and non-ASCII names, and dropped file paths in the default shell | PowerShell | `sh` |
| Keys and mouse reports sent to programs, key bindings, project script command lines | yes | yes |
| Clipboard of the system | yes | X11 |
| Credential store, and the refusal to save without one | Credential Manager (saving) | GNOME Keyring (both) |
| The app starts | yes | X11 and Wayland |

It does not drive the interface itself, and does not test keyboard layouts, IME, the Wayland clipboard or other distributions.

## Keys on Linux and Windows

Where this guide writes ⌘, use Ctrl. In the terminal, Ctrl with a letter belongs to the running program, so these differ there:

| Action | Keys |
| --- | --- |
| Copy, paste, clear | Ctrl+Shift+C, Ctrl+Shift+V, Ctrl+Shift+K |
| Split right | Ctrl+Shift+5 |
| Show or hide the terminal | Ctrl+` |

Ctrl-click follows links and names, and selects several items. Other shortcuts with only Ctrl (Ctrl+S, Ctrl+P, Ctrl+W…) work outside the
terminal; those with Shift or Alt work everywhere.

## Not available on Linux and Windows

- The menu bar. Commands are in the command palette (Ctrl+Shift+P), context menus and toolbar buttons.
- Choosing the application in **Open With**: the file opens in the default application.
- The bundled TypeScript language server; install `typescript-language-server` and have it on `PATH`.
- Previews of `.icns` icons.
- The iOS simulator and the screenshot tool, which need macOS.
- On Windows, following the shell's current folder and telling whether a command is still running in a terminal.

## Known limits on Linux and Windows

On Windows a console window opens beside the app.

The last lines a program prints immediately before it exits may not appear in the terminal. On Linux the terminal library drops what it
read when the screen is being drawn at the moment the program ends; on Windows the pseudo-console can deliver it after the exit.

## Portable Windows copy

The Windows archive is portable: extract it anywhere you can write, and run it. Settings, conversations and history stay in the
`data` folder beside the program, so moving the whole folder takes them along. Delete `data` before the first start to keep them
in `%LOCALAPPDATA%` instead. To update by hand, copy the new files over the old ones, which keeps `data`.

Tokens and secrets in the Windows Credential Manager, and the sign-ins of the assistants' own programs, stay on the computer.

## Credentials

Tokens and secrets are kept in the macOS Keychain, the Windows Credential Manager, or a Linux Secret Service (GNOME Keyring, KWallet).
On Linux one has to be running and unlocked: without it saving fails with a message, and nothing is written to a file instead.
