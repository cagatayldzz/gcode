# Settings

Press `⌘,` or click the gear in the activity bar to open Settings. Choose a page or use the search field to find an option. Changes save and apply immediately. Settings take the place of the activity bar; The title bar keeps only the window buttons. **Back** at the top of the menu (or `⌘,`) returns, and `⌘F` puts the keyboard in the search.

| Page | Contains |
| --- | --- |
| **General** | Language, shell integration, the command finished notice and terminal history. |
| **Appearance** | **Color scheme**: System (follows macOS), Light or Dark, each shown as a small picture of the window. **Themes**: the app's own (near-black and white with a blue accent), GitHub (the default) or Carbon (neutral grays), each with a light and a dark look. **Customize colors**. **Window opacity**. **Font**: GitHub (the system font and Menlo), Geist (the default) or Inter (with Geist Mono for code); it applies to the interface, the editor and the terminals. **Code → Font size** (9–24 px, 13 by default) for the editor and file changes; **Explorer → Font size** (14 px by default). The terminal keeps its own size. |
| **Editor** | Auto Save and Conventional Commits. |
| **Projects** | **Folder**: where new and cloned projects are created (the *Local Path* of the Add project dialog starts here). **Change…** chooses it; **Reset** returns to the default — the folder containing the open project, else your home folder. **Add all** adds every Git repository directly inside it. |
| **Profiles** | Create, rename and delete [profiles](./projects.md#profiles). |
| **Git accounts** | [GitHub, GitLab and Azure DevOps](./accounts.md). |
| **Agents** | Each coding agent with a switch, its model, effort, name and command, and how a new conversation starts ([details](#agents)). |
| **Accounts** | The sign-ins of your agents and the account new conversations use. |
| **About** | The version and data folder, [updates](#updates) and links to the project: repository, releases and issues. |

## Agents

**Agents** lists the agents found on your `PATH`; the others are folded under *not installed*, where **Set command…** points to the program.
The **⋯** menu makes an agent the default or switches it off, and the chevron opens its page: label, model, effort, command and the
arguments for the first message and for resuming.

**New sessions** sets the default agent, the permission mode, plan mode, and whether an agent that can talk is shown as a chat. **Full** skips every approval and the sandbox: the agent can run any command without
asking.

**Accounts** (Claude Code and Codex) keeps each added account in its own folder under `agent-accounts/` in the data folder. **Add
account…** and **Sign in** run the agent's own login in the computer's terminal. With a second account, the box of a new thread has a
choice of account beside the model, each shown by the first letters of the person's name (`Ad*** Lo***`); a conversation stays on the account it started with and names it in its header. An added account takes
the email it signed in with as its name. It has its own settings, skills and history, apart from the built-in one.
Added accounts are not part of backups.

## Automations

Automations is an extension: open **Extensions → Automations** and choose **Enable**, and **Automations** gets its own button in the rail. **Quick automations** are ready-made tasks, such as triaging the open issues and solving
a group of similar ones in one conversation: **Run now** starts one in the chosen project, **Schedule…** saves it. **New** writes your
own: instructions, project, agent, and whether it repeats (hourly, daily, weekly) or runs once, at which time. Under **Advanced** are
the model, the reasoning level and *Keep one conversation*, which lets later runs go on where the last one ended.

Automations run while the app is open, only in trusted projects. Each run is a conversation you can follow in Activity. A time missed
while the app was closed, or while the extension was off, runs once when it runs again.

## Commit messages

The sparkle button in the commit box uses these settings; the settings button next to it opens them, they are no longer a page of Settings. They live in `commit.json` in the data folder (an earlier `~/.opencommit` file is imported once), and
the commit instructions are kept in `preferences.json`.

- **Provider and model** — any OpenAI-compatible chat API, or the optional **Apple Intelligence** provider (on-device, macOS 26+, Apple
  Silicon). Apple Intelligence uses a smaller diff budget.
- **Message style** — Conventional Commits by default, in the language you choose.
- **Instructions** — extra rules appended to the built-in ones. Empty text means none at all; *reset* returns to the built-in text.
- **Push after commit** — the commit button also pushes.

Details: [Commit messages](../../../docs/commit-messages.md).

## Updates

When a newer release is published on GitHub, gCode tells you **once** with a notification.

| Control | Does |
| --- | --- |
| **Check for updates** | Looks again. |
| **Download & Install** | Downloads the new version and verifies it: checksum, code signature, macOS Gatekeeper, the same developer as the installed app. On Linux and Windows it verifies the publisher's signature and the checksum. |
| **Restart to Update** | Swaps the app in and reopens gCode. If the swap fails, the old version is restored. |
| **Check for updates on launch** | Off disables the check at startup. |

gCode only asks GitHub for the latest release and sends nothing about you. Updates work in release builds that run from `gCode.app`,
not in development builds, and only on Apple Silicon.

## Feedback

**Send Feedback…** (in the application menu, the command palette and Settings → About) opens a new GitHub issue in your browser,
filled in with the app's version and your operating system. Nothing is sent until you submit it, and the issue is public. gCode
collects no usage data.

## Menu bar

Only what is needed:

| Menu | Items |
| --- | --- |
| **gCode** | Settings…, Check for Updates…, Send Feedback…, Quit gCode |
| **File** | Add Project…, Go to File…, Save, Close Tab |
| **View** | Command Palette…, Toggle Terminal |
| **Repository** | **View on GitHub / GitLab / Azure DevOps** (the host's name for any other; disabled while the project has no remote) |
| **Profiles** | Every profile (checked: the one this window shows), Edit…, Add Profile… |

## Where things are stored

`~/Library/Application Support/gCode` — override with the `GCODE_DATA_DIR` environment variable. The files and when they are written are
listed in [Persistence](../../../docs/persistence.md).
