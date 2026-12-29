# Settings

Press `⌘,`, or click your profile's mark at the bottom of the rail and choose **Settings**. Choose a page or use the search field to find an option. Changes save and apply immediately. Settings take everything right of the rail; `⌘,` again, or any button of the rail, returns, and `⌘F` puts the keyboard in the search.

| Group | Menu | Page | Contains |
| --- | --- | --- | --- |
| (top) | **Profile** | Profile | A year of activity from the session logs on this computer: tokens, streaks and a map of days. |
| (top) | **Accounts** | Agent accounts | The sign-ins of your agents and the account new conversations use. |
| (top) | **Accounts** | Git accounts | [GitHub, GitLab and Azure DevOps](./accounts.md). |
| The app | **General** | General | Language, the command finished notice and, on macOS, keeping the computer awake: always, while an assistant works or mobile access is on, or never. |
| The app | **General** | Privacy | What leaves the computer and which variables assistants keep. |
| The app | **General** | Advanced | Asking before quitting while an assistant works, the data folder and the welcome tour. |
| The app | **General** | About | The version and data folder, [updates](#updates), [feedback](#feedback) and links to the project. |
| The app | **Appearance** | Appearance | **Color scheme**: System (follows macOS), Light or Dark. **Themes**: GitHub (the default), Carbon, Vercel, Azure DevOps, GitLab or the app's own, each with a light and a dark look. **Customize colors**, **Window opacity**, **Font** (GitHub, Geist or Inter) and the font sizes of code (9–24 px, 13 by default) and of the Explorer (14 px by default). The terminal keeps its own size. |
| The app | **Appearance** | Layout | The sidebar, the terminal's position, preview tabs and the band with the usage limits under a conversation. |
| The app | **Conversations** | Conversations | Whether finished steps stay unfolded. |
| The app | **Keyboard shortcuts** | Keyboard shortcuts | Every command with its key, as the keymap has it. |
| The app | **Code** | Editor | Auto Save. |
| The app | **Code** | Terminal | Shell integration, keeping commands running over app restarts (macOS), and history. |
| The app | **Code** | Language servers | A switch for each server, and which are found. Each is off until you turn it on. |
| The app | **Code** | Commits | The message check (Conventional Commits) and what happens to an assistant's work after each turn. |
| Agents | **Agents** | Agents | Each coding agent with a switch, its model, effort, name and command, and how a new conversation starts ([details](#agents)). |
| Agents | **Agents** | Models | Each agent's model and effort, a model typed by hand and the commit message model. |
| Agents | **Agents** | Skills | The skills found on this computer and in the open project. |
| Agents | **Usage** | Usage | Limits, cost and tokens of each account. |
| Agents | **Connections** | Connectors | Tool servers (MCP): add one and allow it in a project. |
| Agents | **Connections** | Computer use | Not available yet; the page links to the macOS permissions it will need. |
| Agents | **Connections** | AppSnap | Click a window of any app to attach its picture to a new conversation. |
| Workspace | **Storage** | Storage | What the data folder takes on disk. |
| Workspace | **Archive** | Archive | Restore or delete archived conversations. |
| System | **Projects** | Projects folder | Where new and cloned projects are created, adding every repository in it, and what the projects take on disk. |
| System | **Security** | Secrets | Passwords and keys, handed to programs only in trusted projects and only where you allow it. |
| System | **Security** | Trust | The trusted projects and the secrets each may receive; take either back here. |
| System | **Data and profiles** | Profiles | Create, rename and delete [profiles](./projects.md#profiles). |
| System | **Data and profiles** | Backup | The last backup, **Back up now**, open folder, schedule and restore. |

General, Appearance, Layout, Conversations, Editor, Terminal, Commits and Advanced offer **Restore defaults** while something differs.

## Agents

**Agents** lists the agents found on your `PATH`; the others are folded under *not installed*, where **Set command…** points to the program.
The **⋯** menu makes an agent the default or switches it off, and the chevron opens its page: label, model, effort, command and the
arguments for the first message and for resuming.

**New sessions** sets the default agent, the permission mode, plan mode, and whether an agent that can talk is shown as a chat. **Full** skips every approval and the sandbox: the agent can run any command without
asking.

**Agent accounts** (Claude Code and Codex) keeps each added account in its own folder under `agent-accounts/` in the data folder. **Add
account…** and **Sign in** run the agent's own login in the computer's terminal. With a second account, the box of a new thread has a
choice of account beside the model, each shown by the first letters of the person's name (`Ad*** Lo***`); a conversation stays on the account it started with and names it in its header. An added account takes
the email it signed in with as its name. It has its own settings, skills and history, apart from the built-in one.
Added accounts are not part of backups.

## Automations

Automations is an [extension](./extensions.md): open **Extensions**, choose **Automations** and **Enable**, and it gets its own button on the rail. **Quick automations** are ready-made tasks, such as triaging the open issues and solving
a group of similar ones in one conversation, or planning them into ordered milestones: **Run now** starts one in the chosen project, **Schedule…** saves it. **New** writes your
own: instructions, project, agent, and whether it repeats (every 1, 5, 10, 15 or 30 minutes, hourly, daily, weekly) or runs once, at which time. Under **Advanced** are
the model, the reasoning level and *Keep one conversation*, which lets later runs go on where the last one ended.

Automations run while the app is open, only in trusted projects. Each run is a conversation you can follow in Activity. A time missed
while the app was closed, or while the extension was off, runs once when it runs again.

## Commit messages

The sparkle button in the commit box uses these settings; the settings button next to it opens them. They live in `commit.json` in the data folder (an earlier `~/.opencommit` file is imported once), and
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
| **Restart to Update** | Asks first when a running command would end with the app; on macOS commands in kept shells go on, and running conversations continue. Swaps the app in and reopens gCode. If the swap fails, the old version is restored. |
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
| **File** | Add Project…, Go to File…, Save, Close Tab, Back Up Now, Restore from a Backup… |
| **Edit** | Cut, Copy, Paste, Select All |
| **View** | Command Palette…, Toggle Side Panel, Toggle Bottom Terminal, Toggle Terminal, Toggle Activity Log |
| **Repository** | **View on GitHub / GitLab / Azure DevOps** (the host's name for any other; disabled while the project has no remote) |
| **Profiles** | Every profile (checked: the one this window shows), Edit…, Add Profile… |

## Where things are stored

`~/Library/Application Support/gCode` — override with the `GCODE_DATA_DIR` environment variable. The files and when they are written are
listed in [Persistence](../../../docs/persistence.md).
