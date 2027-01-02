# Persistence

The desktop app keeps data under `~/Library/Application Support/gCode/`, or the path named in `GCODE_DATA_DIR`.
On Windows a copy with a `data` folder beside the executable is portable and keeps it there (`ws_storage::portable_data_dir`);
the release archive ships that folder. Without it the data is under `%LOCALAPPDATA%\gCode\`.

```text
config/
├── profiles.json                  profile names and last-used profile
├── remote/                        mobile identities, approved folders and push settings
└── *.json                         shared settings, secrets catalog and backup configuration
profiles/<id>/                     includes profiles/default/
├── preferences.json, projects.json, accounts.json, trust.json
├── feed.json, inbox.json, tool_servers.json
└── editor-recovery/, local-history/, extension-data/
state/
├── ui/                            window placement, recent items and terminal layouts
├── activity/                      notifications, usage figures and retired session references
├── recovery/                      JSON backups and corrupt copies, grouped by document path
├── *.json                         model catalog, backup status and registered push devices
└── automations-<profile>.lock     held by the running copy of the app that starts scheduled automations
conversations/, attachments/, drafts/, agent-accounts/, worktrees/
relays/, runtime/, edits/, browser.sock, browser-dev.sock
chrome/                             sockets of the Chrome extension's hosts and the `connected` marker
secret-files/, index/, thumbnails/, logs/, backups/, restore-points/
```

The desktop app moves known files from the flat layout on launch. Quit older desktop builds that share the data folder before opening the updated build.
The move is retryable and never overwrites a destination. A conflict leaves both files in place. Existing backup archives retain their section and document
names. Scratch folders and standalone backup targets without an initialized layout still accept the flat paths. Conversation databases, attachment paths,
working copies and live process paths stay where they are.

## Privacy of the files

The data directory is set to mode 0700 at every start (macOS and Linux), so no other user can reach anything in it, whatever the
mode of a single file or folder. Conversations, drafts, attachments, terminal history, logs, local history and recovery snapshots
can hold sensitive text; secrets themselves are in the system keychain.

### What the files hold

| Content | Files | Protection |
| --- | --- | --- |
| Secrets and tokens | the system keychain; `secret-files/` | copies are mode 0600; no token is written to a JSON file |
| What the user wrote or worked on | conversations, `drafts/`, `attachments/`, `editor-recovery/`, `local-history/`, `restore-points/` | written text is mode 0600; kept as written, since hiding text would change it |
| Diagnostics | `activity.log`, `logs/crash-*.log` | mode 0600, and likely credentials are hidden before writing |
| Trust decisions | `trust.json` | mode 0600 |
| Names, paths and preferences | the other JSON files, `index/`, `thumbnails/` | the owner-only data directory |

Credential hiding (`ws_activity::redact_text`) works on the shape of a value, so it is a safety net and not a guarantee. It covers
the activity log and crash reports, not conversations.

## Crash reports

`ws_app::run` calls `ws_storage::install_panic_hook` first. A panic anywhere (a click handler, a background task) writes a report to
`logs/crash-<UTC date>-<UTC time>-<pid>.log` before the process ends, then reaches the usual error output. A panic inside a GPUI event handler
aborts the app, so the file is the only trace left. A report holds the time, app version, thread, source location, panic message and a
backtrace. The home folder is written as `~`; read a report before sharing it, since a message can still contain project names or file paths.
Only the newest 20 reports are kept (`KEPT_REPORTS`). Open the folder with `open "$HOME/Library/Application Support/gCode/logs"`.

## Safe start

If the app crashes while it starts, it would crash again at every launch, because it restores the same project. `ws_storage::begin_launch`
(called right after the panic hook) writes `launching` for installed builds or `launching-dev` for debug builds in the data directory.
`finish_launch` removes the build’s marker once a window has stayed up for
3 seconds, and when the app quits on purpose. A marker from the same build found at startup means the previous launch never finished, so this launch
is a safe start: the first window opens without the active project (the saved list is not changed), ignores the saved window placement, and
shows a notification. Later windows open normally. Safe mode can also be asked for with `--safe-mode` or the `SAFE_MODE` environment
variable of the product (prefix in `product.toml`). Reports of the crash are in `logs/`; deleting the matching marker resets the guard.

## Safe writing

Files gCode owns are written with `ws_storage::write_json`:

1. the new content goes to a **temporary file beside the target**;
2. it **replaces** the target in one step;
3. the previous file stays as **`<name>.bak`**.

A file that is not valid JSON is set aside as **`<name>.corrupt`** and the backup is read instead. A user's file in the editor is saved with
`write_if_current`, which rechecks the approved disk version after preparing the temporary file.

## Schema versions

Each JSON document holds its version in `schema_version`; a file without it is version 0. `ws_storage::SCHEMAS` is the registry: a name,
the ordered migrations (`migrations[n]` turns version `n` into `n + 1`) and the retired keys of each document.

- A document is migrated in memory when it is read and reaches the disk with the next save, so an interrupted upgrade simply runs again.
- When a migration changes the content, the original is copied to `<name>.v<old>.bak` first, once.
- If a corrupt primary was moved aside, reopening before the next save reads the last backup again. The repair keeps unknown
  top-level keys from that backup.
- A save keeps the keys this build does not know, at the top and inside nested objects, and never lowers the version, so a newer
  build loses nothing. Each `Schema` declares the layout of its nested values (`nested`, `ws_storage::Shape`); a new field of a nested
  object must be added there too, or a value the app removes would come back.
- `secrets.json` (a list at its root) is not versioned, so builds from before versions can still read it. Editor recovery snapshots,
  the index cache and the config folder of a project are not versioned either.

## Profiles

A **profile** (`Profile`, `ProfileList`) is a separate set of projects, settings and connected accounts, like a browser profile. Each window
shows one profile (`Workspace.profile`); windows of the same profile share one `SettingsModel` (`SettingsRegistry`), windows of different
profiles do not.

- `open_window` refuses a second window for the same profile, so no path can open one.
- Connected accounts belong to one profile. **Settings → Git accounts** lists those of the other profiles and copies a chosen one over: its token to
  this profile's Keychain entries (`copy_token`), then its line to `accounts.json`. The other profile keeps its own.
- The **default** profile (`default`) keeps its files directly in the data directory, so nothing moved when profiles were added.
- The **appearance** (theme, palette, colors, fonts, opacity and dimming) and the **agents** (the `agents` object of `preferences.json`: their
  settings and added accounts, but not the automations) are the same in every profile. The default profile's file keeps them for
  profiles that open later (`share_across_profiles`). At start, accounts still listed only in another profile's file are added to
  it if their `agent-accounts/<id>` folder exists.
- A profile with an open window cannot be deleted. Deleting removes its files (`delete_profile_files`) and its Keychain entries.

## Files shared by every profile

| File | Type | Written |
| --- | --- | --- |
| `profiles.json` | `ProfileList` (id and name of each profile, the one used last) | when a profile is added, renamed or deleted, and when a window of another profile comes to the front |
| `recent.json` | `RecentList` (the 20 files saved last and the 20 projects opened last, each with the id of its profile) | when a file is saved or a project is opened, only if the order changed; entries of a removed project or deleted profile are dropped |
| `commit.json` | `ws_commitgen::Config` (source, agent and its model, API key reference, API URL, model, reading large diffs in parts, language, style, push after commit) | when the commit message settings are saved |
| `feed.json` | `Feed` (the newest 100 entries, one for each conversation or item, how many are unread, and the items as they were last logged) | when a conversation's turn ends, at a refresh of Issues & PRs that brings something new, when the list is opened or cleared; only while the notification center is on |
| `inbox.json` | `InboxRead` (the repositories Issues & PRs listed once, and when each item was last changed as the user saw it) | when an item is opened or all are marked as read, and at a refresh that brings something new |
| `remote.json` (`remote-dev.json` for a development build) | `ws_remote::Identity`: whether mobile access is on, whether phones may type in terminals and merge reviewed work, the port, the pairing secret and the TLS certificate and key; mode 0600 | when mobile access is first switched on or off, and when all phones are unpaired |
| `push.json` | the push sender and the access key for it (`ws_push::Config`), written by the user; without it there is no push | never by the app |
| `push-devices.json` | `ws_push::Hub`: registered phones with their delivery tokens and leases, leases still to revoke and the last 200 events; mode 0600 | when a phone registers or is dropped, an event happens or the sender answers |
| `remote-folders.json` | the folders in which paired phones may add projects (`ws_remote::approved_folders`) | when a folder is added or removed under Settings → Mobile |
| `trust.json` | `ws_storage::Trust`: `projects` (canonical folders the user trusts) and `grants` (`{secret, project?, process?}`); a missing or damaged file trusts nothing | when a project is trusted or revoked, or a grant is switched on or off in Settings → Secrets |
| `secrets.json` | list of `{name, category, description?, file?, chunks?, generation?}`, plus `{staged: true, name, generation, chunks}` markers; a text value of up to 1500 bytes is a Keychain item (account `secret:<NAME>`), a file or a longer text is `chunks` items `secret:<NAME>#g<generation>#<n>` of base64 (`#<n>` for generation 0, written by earlier versions). A replacement stores and reads back a new generation, then switches the list and deletes the old items; a marker records items that are not yet in use so a crash or a failed delete can be cleaned up later | when a secret is saved, recategorized, described or deleted in Settings or with the command line tool |
| `recordings/recording-<time>-<n>.mp4` | a video of a simulator or emulator a paired phone recorded | when the phone stops a recording, or after five minutes; never removed by the app |
| `window.json` | `WindowPlacement` (position, size, maximized or full screen) | half a second after the window stops moving or resizing, and at once when the window closes or the app quits |
| `index/<hash>.idx` | `ProjectIndex` of one project | in the background when a project is opened and its saved index is no longer right |

The index is a **cache**: deleting the folder only costs a new walk of each project. It is checked with one `stat` per folder and ignore
file; `ProjectIndex::open` uses the saved one while nothing changed, else walks the tree in parallel and saves it.

## Files of each profile

| File | Type | Written |
| --- | --- | --- |
| `projects.json` | `ProjectList` (project paths with name, icon, color and category; the categories and whether each is folded; whether the other projects are folded in the project menu; favorites and each project's starred and pinned branches; the active project) | when a project is added or selected, or a category changes |
| `accounts.json` | `Accounts` (service, host, organization and user name; **never a token**) | when an account is connected or disconnected, or an issue is set or cleared |
| `preferences.json` | `Preferences` | on each settings change |
| `editor-recovery/<path-hash>.json` | Unsaved text, file path and original disk version | background checkpoints about every 500 ms while changes are pending, and before normal quit |

`preferences.json` also keeps `enabled_language_servers` (the families whose server the user turned on; none by default), `offered_language_servers` (the families offered once) and `language_server_programs` (see editor) and `agent_environment`, the names of inherited credential-like variables that agent sessions may keep (see terminal). Also: `shell_integration`, `command_finished_notice` (announce a long terminal command that ended while the user was elsewhere; on by default), `favorite_commands`, `theme_colors` (changed colors as `light.text: "#rrggbb"`), `sidebar_hidden`, `terminal_dock` (`right`, `bottom` or `full`) and `experiments` (the names of the experimental features turned on in Settings → Experimental; none by default). It no longer keeps approvals of language servers: the `language_projects` list of older versions is moved into the trusted projects of `trust.json` at start, and emptied once that is saved.

Copies of the app that run at the same time, such as a release and a development build, share these files. Each one looks at
`preferences.json` every two seconds and merges what another wrote with what it changed itself (`PreferencesFile`); if both
changed the same setting, the one saving later wins. Only the copy holding `state/automations-<profile>.lock` starts scheduled
automations. The other documents are not merged: the last copy to save one wins.

## The config folder of a project

A project may carry a folder in its own root (a dot and the product's name in lower case, `ws_storage::config_folder`) that is committed
with the project: `settings.json`, `tasks.json`, `extensions.json` and `agents.md`. `ProjectConfig::load` reads them with a size limit,
validates every value and reports what it left out in `problems`; it never fails as a whole. The window reads it when a project opens and in
every refresh round, so a changed file is followed. It is data only: nothing in it starts a program or approves a language server. Tasks
become `Script`s that start only when the user picks one, the agent instructions are passed to the agent as one argument (never as shell
text), and the editor settings are an overlay (`EditorOverrides`) above the settings the user saved for the project.

Recovery snapshots contain the draft text. They are written atomically with file mode 0600 in a directory created with mode 0700.
Saving or explicitly discarding a draft queues its removal. Restarting a profile restores its drafts in the editor, without writing to
their original files. Force quit or a crash restores only changes that reached a checkpoint.

## Sign-ins of the built-in browser

WebKit keeps the website data of the built-in browser, outside the data directory: one store for all profiles, and separate ones for
the release and the development build. It holds a session cookie (one without an expiry date) in memory only, so `browser/sign_ins.rs`
gives each one a date seven days ahead, after a page load and every few seconds while a page is on screen; WebKit then stores it with
the other cookies. The app writes no file of its own for this, and **Clear Cookies** removes these cookies like any other. A sign-in
made without a page load in the last seconds before the app quits, or in a tab closed that quickly, is not kept.

## Notification history

Every failure notification (`crate::failure`) is also written to `notifications.json`: the newest 100, each cut at 2000 characters. **Show
Notifications** in the command palette lists them with a time, dismisses one or clears all. Information notices are not kept.

## Design history

Each state of a `.design` file that the canvas writes, or finds changed in the file, is kept in `design-history/<sha256 of the path>/`,
one JSON file per version named by its time and what made it. The pictures and fonts a design carries are stored once each under
`design-history/blobs/<sha256>`. Changes by hand within a minute are one version, and the newest 200 of a design are kept. A change made
while no canvas shows the design is kept when it is next opened. **Storage** in the settings removes versions older than 1, 7 or 30 days.
Backups leave this folder out.

A branch of a design is not in the data folder: it lies in the project, as `designs/<name>.branches/<branch>.design` with the
state it started from in `<branch>.base`. Merging takes boards and pages one by one by their ids, asks whose version to take
where both sides changed one, and removes the branch.

## Local history

Before a save replaces a file, the old contents are copied to `local-history/<sha256 of the path>/<time in ms>` (mode 0600, folder 0700).
The newest 20 versions of a file and 500 files are kept. Files over 1 MiB and files that usually hold credentials (`.env`, key files; see
`ws_activity::is_sensitive_file`) are never copied. **Local History** in a file's menu lists the versions; restoring puts one into the
editor as an unsaved edit.

### `preferences.json`

```json
{
  "theme": "system",
  "projects_dir": null,
  "code_font_size": 13,
  "explorer_font_size": 14,
  "code_font": "",
  "window_opacity": 100,
  "window_auto_dim": true,
  "auto_save": false,
  "preview_editors": true,
  "commit_instructions": null,
  "branch_after_turn": false,
  "merge_after_turn": false,
  "comment_on_issues": true,
  "check_updates": true,
  "check_usage": true,
  "app_tools": false,
  "cap_turn": 0,
  "cap_thread": 0,
  "cap_workflow": 0,
  "conventional_commits": false,
  "terminal_scrollback": 10000,
  "activity_order": [],
  "activity_hidden": []
}
```

### `projects.json`

Each project's optional `editor` object stores `tab_size`, `hard_tabs`, `line_endings` (`preserve`, `lf` or `crlf`), and
`format_on_save`. Older entries default to two spaces, preserving line endings, and manual formatting.

```json
{
  "projects": [
    { "path": "/path/to/a", "category": null, "color": "#8b7bff", "icon": "rocket", "favorite": true, "favorite_branches": ["develop"], "remote_url": "git@example.com:o/a.git" },
    { "path": "/path/to/b", "category": "category-1", "name": "Billing" }
  ],
  "categories": [{ "id": "category-1", "name": "", "collapsed": false }],
  "others_collapsed": false,
  "active": "/path/to/a"
}
```

A plain list of paths also loads.

`folders` lists the folders shown in the project's window beside its own (see [workspace](./workspace.md)); absent means none.

`remote_url` is the address of the repository as it was last seen (read from the open project's remote). It is what **Clone Again** uses when
the project's folder is deleted outside the app: such a project stays in the list, and opening it shows "Can't find …" with **Locate…** (points the
project at another folder, `ProjectList::relocate`), **Clone Again** (when an address is known) and **Remove**. The folders are checked in the
background on every refresh round (`Workspace::sync_projects`); a project whose folder returns is shown again.

## Not stored yet

Dock layout, open files, running terminals. (Window size and position are stored.)

## The product's name

The name appears in `product.toml`, nowhere else in the code:

```toml
name = "gCode"                       # the app bundle, executable, Application Support folder, Keychain service, user agent
env_prefix = "GCODE"                 # <prefix>_DATA_DIR and friends
bundle_id = "com.cagatayldzz.gcode"  # the development build adds ".dev"
legacy_name = "…"                    # the previous name, read only by the first-start migration
```

- **Rust** reads it through `ws-product` (constants generated by its `build.rs`, so a missing key fails the build).
- **Scripts and workflows** read it with `scripts/lib/product.sh <key>`; `Info.plist` holds `@NAME@` and `@BUNDLE_ID@` placeholders that the bundle step fills in.
- The Cargo executable is called `ws-desktop`; the bundle step copies it to `Contents/MacOS/<name>`.

### Moving data from the previous name

When the product's name changes, the first start moves what the old name saved, so nobody loses projects, settings or accounts:

| What | How it moves |
| --- | --- |
| The data folder | `ws_storage::migrate_legacy_data_dir` renames `Application Support/<old>` to `Application Support/<new>` once: only when the new folder does not exist yet and the old one does, and never when `<prefix>_DATA_DIR` names the folder. Called by `ws_ui::init` before anything reads. |
| Keychain tokens | `KeychainStore::get` looks under the new service name first, then the old one; a token found there is saved under the new name and removed from the old one. |

Delete `legacy_name` and the two fallbacks once nobody has the old version any more. A new name also changes the bundle identifier, so an installed old build cannot update itself into the new one: it is installed again by hand, once.

## Environment variables and config keys

| Variable | Effect |
| --- | --- |
| `GCODE_DATA_DIR` | Use another data directory — handy for scratch runs and for screenshots |
| `WS_GIT_USERNAME` / `WS_GIT_PASSWORD` | Internal: how a token reaches the credential helper |
| `DOCS_BASE` | Base path of the built documentation site |
| `GCODE_BENCH_SAMPLES` | Sample count of the benchmark suite |

The prefix of the `GCODE_*` variables is `env_prefix` in `product.toml`.

## Keyboard shortcuts

`keybindings.json` holds `{ "action": "<action name>", "keys": "cmd-shift-k" }` entries; empty `keys` removes every key of the command. At
startup `ws_app::keymap::apply` drops the shipped keys of each command named there and binds the new keys in the places the command
worked in before. A text that is not a usable key (`normalize_keys`) is skipped when the file is read. **Keyboard Shortcuts: Edit** in the
command palette lists every command with its keys, searches them, and refuses keys that another command already uses where both apply
(`ws_storage::conflicts`, including a key that starts another command's two-key shortcut). Changes apply after a restart. Windows and
Linux keys are written as they are (`ctrl-…`); only the shipped keys are translated from the macOS spelling.

## SSH connections

`ssh_profiles.json` keeps the connections used by **Terminal: New SSH Session**. A profile is a host, an optional user, a port and an
optional path of a key file; no password or key is stored. The session is the user's own `ssh` started in a terminal tab with `--`
before the target, so a host or key text can never be read as an option (`SshProfile::parse` also refuses names that start with `-`).
Authentication, the agent and the host key check against `known_hosts` are `ssh`'s. Secrets granted to shells follow the usual
project grants. If `ssh` is not installed the tab does not open and a notification says so.


## Workspace export

**Workspace: Export Projects** writes the project list and its categories (names, icons, colors, favorites) to a file the user picks;
**Workspace: Import Projects** adds what that file has and the list does not. `ws_storage::export_workspace` writes paths under the home
folder as `~/…`, removes any user name or token from clone addresses and leaves out which project is open, so the file has nothing of
this machine. A file of a newer format is refused. Folders that do not exist on the reading machine are still added, and the
notification says how many, so the project page can clone or relocate them. The window layout, per-project environment profiles, project
templates and favorite commands are not part of it.

## Backup archive

`ws_storage::Archive` (`backup.rs`) is one file that holds everything worth carrying to another machine; `ws_storage::create_backup` and
`restore_backup` (`backup_data.rs`) fill it and put it back, `ws_hosting::secrets_backup` adds the sealed secrets, and `ws-cli backup
create|verify|restore` runs all of it (the app will call the same functions). The file is private to the user (mode 0600).

```json
{
  "manifest": { "format_version": 2, "app_version": "...", "created": 1800000000, "profiles": [{ "id": "default", "name": "Default" }],
                "secrets_included": false, "notes": ["..."], "sections": [{ "name": "projects/default", "size": 123, "sha256": "..." }] },
  "sections": { "projects/default": { "documents": { "projects.json": { ... } } } }
}
```

- **Sections** are independent, so a restore can take some: `profiles`, `settings` (the documents shared by every profile:
  `keybindings`, `environments`, `templates`, `ssh_profiles`, `extensions`, `commit`, `window`, `recent`), and for each profile
  `settings/<id>` (`preferences.json`), `projects/<id>`, `accounts/<id>` and `trust/<id>`, plus the sealed `secrets`. A section that is a JSON
  object or list is written as JSON, any other as a string; the manifest holds the size and SHA-256 of its text (for JSON, the
  two-space pretty form), and `verify` checks both without a password. Format 1, with every section a string, is still read.
- Documents are read through the schema registry, so versions are migrated and retired keys (the plain-text `api_key` of `commit.json`) are
  gone. Keys this build does not know stay in their document, and sections or manifest keys of a newer build are kept when the file is read
  and written again. A format newer than this build is refused; an unknown section is reported and left alone by a restore.
- Paths under the home folder are written as `~/…` (only in the places that hold a path, never in free text), and clone addresses lose any
  user name or token. A restore expands them for the machine it runs on.
- **Left out on purpose** (`BACKUP_EXCLUDED`): `index/`, `logs/`, the launch markers, `update-failed`, `notifications.json`,
  `activity.log`, `secret-files/`, `design-history/`, `restore-points/`, `backup_state.json`, `backup_settings.json` and `backups/`; `editor-recovery/`, `local-history/` and
  `terminal_layouts.json` are carried only when chosen (below). A test lists the data folder and fails
  for a file that no section carries and no exclusion names, so a new file cannot be forgotten.
- **Environment profiles** hold plain variables. A variable whose name or value looks like a credential is left out of the archive and
  reported by name in the warnings; keep credentials in Secrets.
- **Secrets** (text, long text, files and their categories and descriptions) are read from the credential store, sealed with the same
  Argon2id and XChaCha20-Poly1305 bundle as **Export all**, and stored as `secrets`. Without a password the section is absent and the
  manifest says so. A secret with no value in the credential store is left out and reported, never fatal; the file only counts them. A wrong
  password and a changed section are refused alike. Export all on the Secrets page is unchanged.
- **Accounts** keep service, host, organization and user only; a restore lists them so the user signs in again.
- **Trust** and credential grants are exported, but a restore only lists them (with the folders that do not exist here). They are written only
  when the user says so (`--apply-trust`), so a restore never trusts a project or grants a secret by itself.
- A restore verifies the archive first and writes nothing when it is damaged (`--salvage` takes the intact sections of a damaged archive;
  `verify` says which is which). It never removes or renames a local profile, adds the profiles the restored data belongs to, and keeps projects
  whose folder is missing, reporting each with the address to clone it from.
- **Preview.** The report of `--dry-run`, of the app's review dialog and of the real run is the same `RestoreReport`: each section with its item
  count and the files it replaces, conflicts, unknown sections and documents of a newer version, missing folders, accounts to sign in and the trust that
  is only listed. Nothing is written until the person confirms (the app's Restore button; the tool asks on a terminal unless `--yes`).
- **Replace or merge.** A section is replaced by default (the replaced file stays as `<name>.bak`). `--merge NAME` merges it instead: projects and
  accounts by identity, trust by content, other documents by top-level key. An item that exists and differs is a conflict, which `--on-conflict keep`
  (default) or `replace` decides; for secrets `rename` keeps both (`NAME_RESTORED`). The open project of this machine stays open.
- **Another machine.** `~/…` becomes the home folder of the machine that restores, with its own separators; `--remap FROM=TO` moves a folder prefix
  (matched part by part, with either separator) for projects that live elsewhere now. Documents of an older build go through the schema migrations
  before they are written. Where secrets live differs by system (Keychain, Credential Manager, Secret Service), but the archive does not.
- **Restore points.** Before the first write the files that will change are copied to `restore-points/<id>/files/` with a `journal.json` (`applying`,
  `done` or `undone`); the secrets of the machine are sealed beside them when the restore replaces any. Files are replaced one at a time and
  atomically; an error puts every file back, and a point still `applying` at the next start (the app or the tool) is rolled back by
  `recover_restores`. `backup undo` (or **Undo restore**) puts back the newest point; the newest 5 are kept.
- **Optional sections.** `history/<id>` (the files of `local-history/`), `recovery/<id>` (`editor-recovery/`) and `terminals` (`terminal_layouts.json`)
  are added only when asked (`--include-history`, `--include-recovery`, `--include-terminals`, or the switches in Settings → Backup, which show the
  size first). A bundle is `{ "files": { "<hash>/<name>": "<base64>" } }`; the reader accepts only paths of one or two plain parts, so a crafted
  archive cannot write outside the folder it belongs to, and a bundle holds at most 64 MiB (the rest is counted in the warnings).
- **Automatic backups** (`backup_schedule.rs`): `due` decides from the settings, the state and the clock (a parameter, so a test sets it) whether a
  trigger (quit, timer, change) runs a backup; a failure waits an hour and a burst of changes five minutes. `prune_plan` keeps the newest backup
  of each of the latest N days (local calendar) that have one, and only archives named `<name>-auto-<date>-<seconds>.json`. `write_atomically` writes a hidden
  temporary file and renames it. `health` gives the state the Backup page shows and `reminder_due` the quiet reminder. The app-wide owner is
  `BackupService` (`crates/ui/src/backup_service.rs`); the engine call is `ws_hosting::backup::scheduled`.
- The password is read from the terminal without echo, from a file (`--password-file`, which may be `/dev/fd/N`) or from the standard input
  (`--password-stdin`), never from an argument.

## Environment profiles

`environments.json` keeps, per project (by its canonical folder), named profiles of plain `NAME=value` variables and which one is
active. **Environment: Set Variable** and **Environment: Switch Profile** (command palette) edit them; shells, scripts and agent
sessions started afterwards receive the active profile's variables, and open shells keep what they started with. A name that carries
a credential (`is_credential_name`) is refused: secrets stay in the Keychain and reach a program only through the grants of the Secrets
page, and a granted secret wins over a variable of the same name. Names, values and counts are bounded (`MAX_VARIABLES`, `MAX_VALUE`),
a damaged file is cleaned on read, and removing a project forgets its profiles.


## Terminal layouts

Terminal layouts are not restored. On macOS, shells that were running something are kept by the [session host](./session-host.md) and
come back as tabs; otherwise a project opens with one new shell. The host's files are in `runtime/` in the data directory. Earlier versions kept tabs and splits in `terminal_layouts.json`
(`ws_storage::TerminalLayouts`); the file is no longer read or written, and a backup still carries an existing one when the terminals
section is chosen. The live arrangement is bounded (12 tabs, 24 panes, 4 levels of splits): a new tab or split beyond that is refused
with a notification.

## Conversations

The conversations are rows of one Turso database, `conversations/conversations.db`, with its `-wal` and `-tshm` files (all mode 0600):
`conversations` holds the fields of each with its format (`TRANSCRIPT_VERSION`) and the time it was saved, `items` one row per
transcript entry, and `files` which files of earlier versions were taken in. A save writes only the entries that changed, in one
transaction, and a conversation is read in one too, so that its fields and entries are of the same revision even while another app
saves or deletes it. Every running app opens the same database with the multiprocess log, which the engine still calls experimental, and
looks at the saved times once a second to take in what the others wrote. The statements are in `ws-conversation` `src/sql/`.

**Writing without waiting.** Each open conversation has a `SaveQueue` (`ws-conversation` `save_queue.rs`). The interface thread
hands it the fields and the entries from the first changed one on, never waiting for the disk or for a write, and the writes run in
the background. Changes made during a write are merged, so at most one waits. The queue keeps the entries as stored JSON, so an
unchanged one is neither copied nor serialized again. Quitting, closing and handing a running turn to the next version write what
waits before they go on; deleting waits for a write under way and then lets nothing more be written. A failure is shown, and
what it held is written with the next change or barrier.

**History on demand.** A `digests` table keeps, for each conversation, what lists ask without the entries: their number, the
first message, the last entry, the files written and the issues named as solved, with the saved time it was made of. The window
reads the fields and the digest of every conversation (`load_listing`) and the entries only when something first looks at them.
A digest that is missing or behind its conversation is made again by reading that conversation once. A change of a field alone
writes no entry. Conversations off screen keep their history up to 16 MiB together, the most recently opened first
(`ws-ui` `history_budget.rs`); one that is at work, has something waiting or is not saved yet keeps it.

Earlier versions wrote each conversation to `conversations/<id>.json`. Such a file is taken into the database when it is first seen
and whenever it is written again, so that an older app running beside this one is still heard; it stays where it is until its
conversation is deleted. The older app does not see what is saved to the database. A file that is damaged or of a newer format is
left as it is and reported in a notification. Fields a newer build added are kept, and rows of a newer format are never replaced.

**Profile figures.** The Profile page counts what was used through the app: every session log of the added sign-ins, and of the
assistants' own folders only the sessions of conversations (`past_sessions` and `session`) and of deleted ones
(`retired_sessions.json`). The last figures are kept in `profile_usage.json`.

**Usage accounting.** Totals come from the session logs and from `state/activity/helper_calls.jsonl`, the app's record of the model
requests that keep no log: titles, commit messages (agent or chat API) and written automations. A request is written down before
it is sent and again with what it used, so one that never answered stays counted with unknown usage. The record holds ids, names
and token counts, never text, and is cut to the newest 3,000 requests once it passes 2 MB. A request whose session also has a log
is taken from the log only. A Codex record is identified by the session the log names, its time and its running total, so a
copied or renamed log in any account folder is counted once. A count a log leaves out is unknown rather than zero: a partial
Codex total is measured by the next full one, and until then the figures are shown as a lower bound.

**Cleanup.** Settings → Storage removes, after a confirmation, only what nothing is lost with: the run folders of finished relays
(not of a conversation that is attached, busy or handed over), unused attachments older than a day, the downloads of the emulator
setup, thumbnails and crash reports. Worktrees are only measured.

**Session logs.** The same page removes, separately and after its own confirmation, the session logs under `agent-accounts/` that
nothing was written to for 1, 7 or 30 days: Claude's `projects/*/<session>.jsonl` with the session's folder, and Codex's
`sessions/**/rollout-*.jsonl`. Memory, settings and sign-ins stay. The conversations stay in the database; continuing one whose log
is gone starts a new session.

The attachment cleanup cannot search the database files, so the saved text is handed to it (`visit_saved_texts`) one row at a time,
read over one connection in one transaction. A row that cannot be read fails the cleanup, which then removes nothing.

An opened database is kept for the rest of the run, at three file descriptors for each folder. The app only has the one folder of the
conversations, so nothing is evicted.

### Assistants that outlive the app

An assistant is not a pipe child of the app: the executable starts itself as a relay (`--relay`, `ws-conversation` `relay.rs`, in a
process group of its own), which runs the assistant and shares only files with the app, in `relays/<id>/`. The app appends to
`<run>/input.jsonl`; the assistant writes `<run>/output.jsonl`. **Restart to Update** writes `handoff.json` (`handoff-dev.json` for a
development build) for each running turn, with how much of the output is in the transcript and what of the turn is not saved
(the reply being written, waiting permission requests, queued and held-back messages). The next version takes it over and reads on from there.
`bun run dev` does the same for the development app it replaces: it leaves a `restarting` file beside the executable before asking
it to quit, and stops only the app, not the relays.

The relay waits for `input.jsonl`, `stop` and the end of the assistant, the app for `output.jsonl` and `done` (`watch.rs`).
macOS reports these through kqueue (FSEvents says nothing about writes to a file that stays open) and Linux through inotify, so
an idle side wakes about once a second. That timer bounds the delay of what is not reported, above all a relay that was killed.
Windows, and a system that has no watch left, only looks on a timer, at most 200 ms apart.
Any other quit, closing a window or deleting the conversation ends the assistant; a relay that no app is attached to for ten
minutes ends it too. Only turns started by a version with relays survive an update.

### Output that waits to be taken in

A thread reads each assistant and passes the events to the interface through a queue bounded in bytes (`ws-conversation`
`queue.rs`): at most 4 MiB wait (`QUEUE_LIMIT`), and waiting text is joined in pieces of at most 64 KiB. A full queue stops only
the reading. A direct child then waits on its pipe; a relayed assistant goes on writing to `output.jsonl`, and the app reads on
from there, also after a hand over, which records the position of the last line taken in. An event larger than the limit is never
cut or dropped, as a permission request has to be answered with what it carried: it is let in alone, into an empty queue. Outside
the queue the reading thread holds only the line it is passing on. Lines to a direct child are written by a thread of their own,
so that the interface never waits for a program that is itself waiting to be read.

Before a message is written to the assistant, the working tree (every file Git does not ignore) is saved as a commit under
`refs/<name>/checkpoints/<conversation>/<message>` of the project's repository (`ws-git` `checkpoint.rs`), built with a copy of the
index so that neither the index nor HEAD changes. The names of the ignored files and folders, without their content, are kept in a
second commit that is the checkpoint's last parent (`coverage.rs`). The message waits until it is saved. *Restore files* on a message puts back the
files the conversation changed since then, after asking (`ws-git` `restore.rs`). A file is removed only when the checkpoint shows
there was none: ignored paths, Git's own folder, submodules, repositories inside the project, other spellings of a name, files
outside the repository and, in checkpoints without the record, every path the snapshot lacks are left as they are and named. A
checkpoint that cannot be read stops the restore. Before writing, the raw content of each file it is
about to replace, also an ignored one, is saved under a new `…/<message>-recovery-<time>-<n>` reference, which is never written
over; Undo gives it back. A restore that would remove a file it was not asked for is refused. When a step fails, the earlier ones
are rolled back; a file that cannot be is named in a notification that stays, with a button to recover. Recovering saves its own
recovery point and rolls back the same way. The references are removed with the conversation. A folder outside Git has no
checkpoints.

What stands in the message box of a conversation and was not sent is part of the conversation (`unsent`: text, attachments,
long pastes, the reply and the quotes). It is saved 400 ms after typing pauses and when the app quits, so that a restart or another
build shows it again.

A message whose turn has not ended is part of it too (`submission`: an id the app gave it, its text, the turn's name and how far it
got: `pending`, `dispatched` once written to the assistant, `accepted` once the assistant answered it, `uncertain`). Nothing is sent
again by itself. A turn that ends, or a run of the app that stops, without confirmation leaves the choice to the user (*Send again*
or *Dismiss*), and what is queued stays held. An app server is given the id with the turn (`clientUserMessageId`), so *Send again*
first searches the newest turns of the thread and sends nothing when the message is there. Other assistants cannot be asked, and
the card says that it may run twice.

A conversation started from an issue (*Open in new session* in Issues & PRs) names it in its first message, and the pull request
opened from it ends with `Closes #N`. On GitHub the issue follows the work (`workspace/issue_stages.rs`): *In progress* when the
first turn starts and again when new code waits, *In review* once the pull request is open, *Done* once a commit brought the work to
the base, through a merged pull request or a direct push (`delivered` keeps that commit). The issue is then closed, on GitHub and
GitLab, and with `comment_on_issues` a comment names the commit; no tokens are spent. The row under the message box shows the issue
(`#N`). The stage asked for is kept in the conversation (`issue_stage`), and `issue_sync` says whether it still has to be sent and
which stage the service confirmed; only a confirmed request counts. One request per conversation is on its way at a time, and a
newer stage replaces one not sent yet. A request that did not get through is retried after 5 s, 30 s, 2 min and 10 min, then when
the window is come back to; a refusal or a missing account waits until an account is connected or checked, the user presses
**Try again**, or the app starts again. The first failure is told, later ones are quiet. Before the branch is first pushed it is created as a branch linked to the issue. Once a branch the app made is merged it is deleted locally; a branch the user named is kept.

*Commit* in the Git menu also closes the issues the replies name as solved, and the issue the conversation was started from,
without waiting for a push. With nothing left to commit the item stays enabled while there is such an issue, and only closes it.

Work the app did not deliver itself (a push from a terminal, or an issue that needed no change) is verified instead
(`verify_issues`, on by default). `check_bases` notes where `origin`'s default branch stands; once it moves, the assistant of an
idle conversation with nothing left to commit is asked whether the issue is resolved there and answers `Verdict: resolved` or
`Verdict: open`. Only the first closes the issue. At most two are asked at a time, each costs a turn, and after an `open` the same
conversation is asked again only once more was said in it. The state is `issue_check` in the conversation.

Tool servers come from a project's `.mcp.json` and from the profile's `tool_servers.json`. All are off until allowed in Project
settings; `trust.json` keeps each approval as project, name and exact definition. A start of a conversation rejects the project's
unapproved servers (the program would otherwise load them without asking when it runs without a terminal) and adds the approved
profile servers; a program that does not read `.mcp.json` is given the approved servers of both. Servers the user configured in the program itself are not touched, and a terminal session asks on its own.
A conversation over an app server is opened with the project marked as untrusted for that process, because a thread that may
write would otherwise trust the folder and start what the project's own configuration names.

Conversations take turns on files (`ws-conversation` `edits.rs`, `chat/edit_queue.rs`). The app asks the assistant, with a
`PreToolUse` hook in its first request, to wait before `Edit`, `MultiEdit`, `Write` and `NotebookEdit`. The first conversation
to change a file keeps it until its turn ends; the others wait in the order they asked, and are then told to read the file again
and build on what is there. The line is kept in `edits/` with file locks, so it spans windows and apps and a crash frees what
it held. Two conversations that would wait for each other are not held. Files changed by shell commands are not covered, and
neither are the changes of an assistant asked through an app server, which has no such hook.

### Several running apps

The installed app and a development build share the data directory. Each looks at the conversation files every second
(`workspace/chat_sync.rs`) and takes in what the other saved, at most about two seconds behind during a turn. `relays/<id>/busy`,
while another app is attached, shows the conversation as working there; sending to it from here is refused until the turn ends.
Permission requests are answered in the app that runs the turn. Drafts are read at launch only.
`relays/<id>/background.json` lists what that app's assistant left running in the background, so that the other apps show the
same strips on the message box, also between turns.
