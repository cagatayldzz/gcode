# Settings, projects and usage

Settings, project dialogs, assistant updates and the usage figures. Part of the [window layout](../window-layout.md).

**Settings** (`settings_window.rs`). A large modal over the window, drawn by the workspace so that commands keep reaching it
(`workspace/accounts.rs`); the Kit's dialogs that a setting opens stack above it. Escape, the close button, a click beside it and
the Settings command close it. Pages in a list at the left with a search, the chosen one at the right as headed cards of rows.
Every page has its own line under a heading (`SECTIONS` in `settings_window.rs`). *Accounts*: Profile, Agent accounts, Git
accounts, Profiles. *Application*: General, Appearance, Layout, Conversations, Keyboard shortcuts. *Code*: Editor, Terminal,
Language servers, Commits. *Agents*: Agents, Models, Skills, Usage. *Connections*: Connectors, Computer use, AppSnap, Mobile.
*Projects and data*: Projects folder, Storage, Archive, Backup. *Security*: Secrets, Trust, Privacy.
*General* holds the app's updates,
the language, notifications, keeping the computer awake, the question before quitting, the data folder, the welcome screen and
the project's links; *Editor* saving; *Terminal* shell integration and history; *Commits* the message check and what
follows a turn; *Keyboard shortcuts* every command with its key as the keymap has it. *Backup* shows the last backup and **Back up
now**, then **Open folder** and the schedule; the other options, what is included and Cloudflare R2 open from their own lines.

**The pages about what was done and what is kept.** *Profile* adds up a year of the session logs on this computer (tokens, streaks,
a map of days). *Skills* lists the `SKILL.md` folders of Claude Code, Codex, `~/.agents` and the open project. *Connectors* adds and
removes servers in the profile's `tool_servers.json`; a server still has to be allowed for each project. *Storage* measures the data
folder. *Conversation archive* lists the archived conversations by project, with a search; each project lists 25 at first, with a button under them for the next ones; one or several ticked can be restored or deleted, and a title opens its conversation. *AppSnap* runs `screencapture` for a window the user clicks and attaches
the picture to a new conversation. *Computer use* only says that assistants cannot control the desktop yet. *General* can keep the computer awake (`keep_awake`: `off`,
`agent` or `on`; macOS only): `keep_awake.rs` asks every window every few seconds and runs one `caffeinate -i` while any wants it. *Agent* also holds
while mobile access listens, so phones keep reaching the computer.

General, Appearance, Layout, Conversations, Editor, Terminal and Commits offer **Restore defaults** while something differs.

**Agents in Settings.** The values of the agent pages are the `agents` object of `preferences.json`, the same in every profile except the automations; added agent sign-ins live in `agent-accounts/<id>` in the data
directory, handed to the agent as `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. The account choice of a new conversation shows the masked name
of the person (`Ad*** Lo***`), read from the agent's own sign-in file and never saved. 

**Project settings** (`project_modal.rs`). A dialog: icon and name, category and keeping it at the top of the navigator, the assistants
offered in the project, the editor's indentation, line endings and format on save, reset and removal. Nothing is kept until Save.
The title band's project menu lists the categories between the favorites and the other projects; a category's header folds it, and its
menu renames, orders and deletes it (the projects stay). A category is created by naming it in the dialog.

**All projects.** **Projects: Show Dashboard** in the command palette opens a dialog with every project of the navigator, its branch,
changed files and commits to push or pull. Enter in its field searches all of them (plain text, 50 matches shown per project); choosing
a project or a match opens it. A window still has one repository root at a time, and dev containers are not supported.

**Assistant updates** (`tool_updates.rs`). When a newer version of an assistant program is published (asked of the npm
registry every six hours), an "Agent updates" card stands under the list of sessions (`workspace/tool_update_card.rs`). A click
opens the offers over it: each with its versions and command, an Update button, "Update all" and "Skip these versions" (saved in the
preferences). The programs install with their own `update` command. Closing the card hides those offers until the next start or a
newer version. In views without the list, a round blue badge on the rail above the profile stands for each offer instead.

**Open issues in the project menu** (`workspace/issue_counts.rs`). A row whose remote belongs to a connected account shows how many
issues are open (`ws-tracker`, so pull requests are not counted), asked when the menu opens and kept for five minutes.

**Usage** (`usage_window.rs`). A page of the settings with three tabs. *Limits*: the 5-hour
and weekly limits of every account (each asked when the page is shown; the ones in use also every five minutes, every minute while a conversation works, while **Read account limits** under Privacy is on, apart from the update check; all windows share one question and one answer per account (`UsageBoard`, `ws_conversation::UsageRefresh`), a question that gets no answer is repeated ever more rarely, up to hourly, and a program that answered `/usage` with a model call is not asked again; completed with what conversations on the account reported; each card says when its figures were read), with a mark where an even pace would be. *Cost* and *Tokens*:
for 24 hours to 90 days, what the session logs of Claude Code and Codex on this computer say was used, priced at list prices
(`ws-conversation` `history`, `prices.json`); a model without a listed price is left out of the cost and said so. Nothing is sent
anywhere and no message text is kept.
The footer under a conversation (`workspace/status_footer.rs`) shows the account in use and its limits. It shows the global
choice (the default agent and its selected account), whichever conversation is shown or being written; a conversation's own account
is told under the message box when the next message leaves it. Starting a conversation makes its agent and account that choice. On the Usage page, **Use** on another account's card
changes that choice (and the one being written). A conversation already held moves to it with the next message the user sends
there: its old session is dropped, and what was said goes along with the message (`Conversation::hand_to`). Messages the app
sends by itself, and ones queued behind a running turn, stay where the conversation is
The breakdown below the chart lists the figures by model, by hour or day, or by session (the fifty largest, named by their conversation where the app has it)..