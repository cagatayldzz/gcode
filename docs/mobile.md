# Mobile access

The mobile app (`apps/gcode-ios`, iOS 17 or later) follows and continues the conversations of the desktop app: it lists them as the
desktop's thread list does (pinned, recent, working, then finished by day), shows a transcript as it is written, sends messages, answers permission requests, questions and plans, stops a
turn and starts a conversation in a listed project. The assistants, the files and the credentials stay on the computer.

## Moving around

The app has the desktop's areas as tabs: **Activity** (the conversations), **Code**, **Git** and **Terminal**. A narrow screen gathers the other areas (Preview,
Browser, Notes, Devices, Automations) under **More**, one at a time. A conversation is laid out as on the computer (`Transcript.swift`
in `RemoteCore`): each turn is the message, a line with the model and how long it worked, its tool calls grouped on one line
each, and the answer; a finished turn's work is folded. Files are edited in Code and Git
([Editing files](#editing-files)) and staged, committed and published from Git ([Staging and publishing](#staging-and-publishing)). What can be done on the hosting
service is under [Pull requests and workflow runs](#pull-requests-and-workflow-runs). An area is left out when the computer does
not list the methods it needs. Each tab is a split view, so a wide window shows the list beside what is picked. A changed file of a
conversation opens in Code, read from the folder the conversation works in; going back to Activity leads to the same conversation,
draft and place.

The round button at the bottom left of every list picks the **profile**: the conversations and projects shown are those of
its window on the computer (conversations without a project are in every profile), and a project added from the phone is listed
there. Only a profile with a window open can be picked; the choice changes nothing on the computer. Its menu also leads to the
profiles and the settings. `overview` names the profiles and marks each project and conversation with them.

The project is picked from the folder button. The app keeps, for each [saved computer](./mobile-connections.md) and on the phone only, the open tab and conversation,
drafts, the line each file was left at and, per project, the folder, file and terminal. Removing the computer removes it. ⌘ and a number change the
tab, ⌘N starts a conversation, ⌘R reads again and ⌘↩ sends.

A link leads to a place; it never sends or answers anything:

| Link after `<name in lower case>://open/` | Shows |
| --- | --- |
| `activity`, `thread?id=…` | the list, one conversation |
| `code?project=…&file=…` | a project's files; `file` is optional and relative to the project |
| `git?project=…` | a project's branch and changes |
| `terminal?project=…&id=…` | a project's [terminals](#terminals); `id` is optional and lasts as long as the computer's app runs |

## Trusted phones

**Settings → Mobile → Trust paired phones with everything** (`trusted` in the identity file, off until used) stands for every
switch of that page and also lets a phone trust a listed project and confirm full access for it (`trust_project`) and reset a
branch hard. Whoever holds an unlocked paired phone can then do on the computer what its user can.

## Looking at files, Git and terminals

`folder`, `file` and `git` name a listed `project` or a `thread`, whose working folder is then meant; the phone never names a folder of
its own. Paths are relative and may not leave that folder, by `..` or through a link, and `.git` is neither listed nor read
(`browse.rs`). A file is sent up to 200,000 bytes and only as text, a folder up to 2,000 entries, and both say when they are cut. These
three run off the interface thread. `terminals` and `screen`, which an older phone uses, show the open terminals of a listed project or of the home folder (an
empty name): the last 500 lines, with what looks like a secret replaced, which cannot promise to find every one. Files are sent as
they are, so a paired phone can read every file of a listed project.

## History, branches and conflicts

The button beside the pull requests on the **Git** tab opens the repository of the selected project. **History** is the commit
graph of every branch, 200 commits a page, with search by message or by changed text, a commit's message and files, and the
desktop's bookmarks (read and set). **Branches** creates and switches branches, leaving or bringing uncommitted changes, and
compares a branch with the current one: the commits of each side and the files a merge would conflict in, before merging or
rebasing. A merge, rebase, cherry-pick or revert that stopped is shown with its conflicted files; each shows base, both sides and
the working copy, which is edited and marked resolved, or resolved by taking a side. It is then continued, skipped or aborted.

All of it is one method, `repository`, with an `action` (`ws-remote`, `repository.rs`), for listed projects only. What changes the
repository names what was on screen: the current branch, the compared commits, the operation's `token` and the file's `revision`;
anything that moved meanwhile is refused. A resolution with conflict markers is refused, as is one for a file with unsaved text in
a desktop editor. Only a path with a conflict can be written, and not through a link that leads out of the repository. Text over
200,000 bytes and binary files are resolved by taking a side.

A commit's menu reverts it, copies it onto another branch, resets the current branch to it (soft, mixed or hard) and, for the
last one no remote has, undoes it; a local branch is renamed or deleted from its own menu. These are `history_edit`, and each
names the branch and commit the phone showed. A hard reset needs a [trusted phone](#trusted-phones). Amending and force-pushing
stay on the computer.

The last commit's message is rewritten from the same menu (`amend`), while no remote has the commit.

## Small tools

A project's **Packages** (`packages`) show what depends on what. **Settings** on the phone lists the computer's **Running
commands** (`running_commands`; `stop_command` sends Ctrl+C or, after a confirmation, ends the shell), its **Notification
history** (`notices`, `dismiss_notice`) and **Send feedback** (`feedback`, the address only; the phone opens it). The editor
inserts the computer's **snippets** (`snippets`) and shows the file's **Outline** (the `outline` action of `language`).

## Debugger

**Debugger**, under a project's tests, shows the session of the computer's own debugger panel (`debug`, with an `action`): a test
of a trusted project is started from either, and continued, paused, stepped and stopped from either. The call stack, the variables
and the last 8 KB of output are shown with what looks like a secret replaced, and breakpoints are the editors'.

## Managing the computer

**Settings** on the phone has the computer's pages: **Profiles** (`profiles`), **Trusted projects** (`trust_list`, `distrust`),
**Secrets** (`secrets`), **Skills** (`skills`), **Storage** (`storage`) and the **Workspace file** (`workspace_export`,
`workspace_import`); a project has **Environments** (`environment`). The **Backup** section sets when backups are made (through
`change_setting`) and checks, previews, restores and undoes the newest one (`backup`). Values of secrets and variables only travel
to the computer. Anything that removes or replaces needs a [trusted phone](#trusted-phones), except taking trust back. A restore
leaves the secrets out and is loaded when the app on the computer next starts.

**Git accounts** (`hosting_accounts`) connects GitHub, GitLab or Azure DevOps with a token the computer checks and keeps, and
**Assistant accounts** (`agent_accounts`) adds, signs in and out and removes sign-ins. Those ask their questions in the computer's
terminal, which a trusted phone reads and types into (`computer_terminal`). **Set up devices** (`device_setup`) makes simulators
and emulators and starts downloads in that terminal. A project's **Designs** (`design`) are shown board by board as pictures, and
**Spotify** (`spotify`) has the buttons of the computer's player. **Search commands** on the phone finds any of these pages.

## Maintenance and recovery

**Maintenance and recovery** (the wrench on that screen) is the `maintenance` action of `repository`, with a `tool`
(`ws-remote`, `maintenance.rs`, on the operations the desktop's tools use). A computer that serves it lists `maintenance` beside
its methods; an earlier one is not offered it.

| Tool | Does |
| --- | --- |
| `stashes`, `stash`, `apply_stash`, `drop_stash` | lists and shows stashes, restores one while keeping it, removes one |
| `tags`, `create_tag`, `delete_tag` | local tags; nothing is pushed |
| `export_patch`, `preview_patch`, `apply_patch` | the changes of tracked files or one commit as a file (at most 2 MB); a patch of the phone is [uploaded](#attaching-files), previewed with `git apply --check` and applied without committing |
| `reflog`, `recovery`, `recover` | where HEAD has been, the commits a branch there would bring back, and making that branch without switching to it |
| `bisect`, `bisect_start`, `bisect_mark`, `bisect_reset` | the search is Git's own, so one left unfinished goes on at the computer or on the phone |
| `status`, `health` | submodules, LFS, signing and hooks with what is unavailable and why; the desktop's health checks |
| `update_submodules`, `lfs_pull` | run as tasks, asked about with `git_task` |

- The phone confirms every change. A change names what was shown (`state`, a name of HEAD, the index, the tracked changes, the
  untracked names and the bisect record; a tag's object; a patch's `revision`; the stash's commit) and is refused when it moved.
- What rewrites files is refused while a desktop editor holds unsaved text in the repository.
- Git runs on the computer with the user's own credentials; addresses are sent without logins and the signing key is not sent.
  Trust applies as on the computer: hooks of an untrusted project do not run and its submodules are not updated.
- Changing signing, switching hooks, tracking files with LFS and repairing the object database stay on the computer.

## Staging and publishing

**Commit and publish** on the **Git** tab works without an AI turn: the staged and unstaged files apart, their diffs, staging and
unstaging a whole file or single hunks, the commit message, and fetch, pull and push. The Git work and its checks are
`ws_git`'s reviewed operations (`reviewed.rs`), which know nothing about who asks; `ws-remote` (`staging.rs`) encodes them.

| Request | Answers |
| --- | --- |
| `git_status` | branch, staged, unstaged and conflicted files, a name of what is staged (`index`), and the push and pull previews: remote, branch, address without its login, and the commits, as of the last fetch. `remote` previews a push elsewhere |
| `git_diff` with `path`, `side` | the hunks of one side and the `revision` of what was read |
| `git_stage` with that `revision` and `hunks` | stages or unstages; refused as `stale` when the diff is no longer that one |
| `git_run` with a `task` id and a `kind` | `commit`, `fetch`, `pull`, `push` or `message`; sending it again starts nothing more |
| `git_task` | how that task stands: `running`, `done`, `review` or `unknown` |

- Paths stay inside the place's folder. A commit is refused while changes outside it are staged.
- `commit` names the branch, HEAD and `index`, compared while Git's index is locked. `pull` and `push` name the branch, HEAD and
  remote branch. What moved meanwhile is refused and has to be looked at and confirmed again.
- `push` sends exactly the previewed commit and never by force; a remote that moved on answers `fetch_first`. A branch without an
  upstream is pushed under its own name and then follows it. `fetch` asks one remote and removes no local branch; `pull` is the
  desktop's, so a conflict leaves the merge for [History, branches and conflicts](#history-branches-and-conflicts). Codes are
  `stale`, `fetch_first`, `local_changes`, `conflicts`, `login`, `busy` and `failed`.
- Tasks go on without the phone, one for each repository, and are remembered while the app runs. A task the computer no longer
  knows is said so, for the user to look before trying again.
- A message is written by whoever writes them on the computer (its API or agent), from the staged changes only. What looks like a
  credential there is shown by kind and place, and sent only when the user agrees. It never replaces words typed meanwhile.
- The computer's trust and accounts apply as to its own Git panel: an untrusted project's hooks do not run and it is given no
  stored login.

## Terminals

The phone works on the terminals the computer's windows hold, hosted ones included ([session host](./session-host.md)). It never
has a shell of its own, so putting the app in the background, or losing the network, and coming back shows the same program.
`shells` lists a folder's terminals with their tabs and panes, the project's tasks with how their last run stands, and the names
of the saved SSH connections; it also brings back what the session host kept.

Looking is always allowed. **Opening, typing, resizing and closing** need the switch under Settings → Mobile → **Let paired phones
type in terminals**, which is off until used (`terminals` in the identity file). With it off those requests are refused.

| Request | Effect |
| --- | --- |
| `open_shell` | a login shell in a new tab or split off a pane, one of the project's tasks, or a saved SSH connection by name. The phone names an id for the request, so sending it again opens nothing more. Tasks need a trusted project. Trust, limits and credential grants are those of the same action on the computer, which shows the new tab behind the one in use |
| `shell_input` | text (pasted, with paste markers when the program asks) and a key with Ctrl, Alt or Shift; Ctrl+C is the interrupt |
| `close_shell` | ends the terminal and what runs in it, after the phone asked |
| `console` | follows a terminal on a connection of its own, as `watch` does a conversation |

`console` sends styled rows: up to `history` rows above the screen (200 unless more is asked for, at most 2,000), the screen, the
cursor, the last 50 commands the shell marked and whether the phone may type. After that only differences are sent, rows as "drop
this many from the top, keep the next, add these" (`change.rs`). The cursor of the subscription is the revision: a phone that
returns names it and is told `unchanged` or sent the terminal once. A slow phone gets fewer, larger changes, at most one every
100 ms. Secrets are replaced as on `screen`, over wrapped lines too. The phone types one request after the other and drops what
is queued when one fails, rather than sending it late.

While the phone follows a terminal and **Fit to this screen** is on, the program has the phone's size and the pane on the computer
leaves it alone. Typing in the pane takes the size back; so does the pane's next drawing after the connection has ended, which the
computer notices within 15 seconds.

## Continuing a conversation in a terminal

A conversation can go on in a terminal with its program's own resume (`claude --resume`, `codex resume`), and come back. Only the
provider's session moves: no transcript is replayed and nothing is asked of a model. There is **one writer**. While the terminal
runs, the chat takes no message, from the phone or the computer, and no second process is started for the session.

| `continuation` with `action` | Does |
| --- | --- |
| `look` with `thread` | `holder` (`chat` or `terminal`), the terminal, why it cannot change hands (`reason`) and the `revision` |
| `to_terminal` with `revision` | ends the chat's process and starts a terminal that runs only the program, in the conversation's folder with its account, model, mode and allowed tool servers |
| `to_chat` with `revision` | ends that program and closes its terminal |
| `find` with `project`, `terminal` | the conversation the computer handed to this terminal |

- Both moves need **Let paired phones type in terminals**. They carry an operation id, and asking again where it already is
  changes nothing.
- To a terminal: refused for a program without resume (only Claude Code and Codex have it) or without a session yet, for which
  the phone offers a new conversation that refers to this one; while anything of it runs or waits; for an unlisted or untrusted
  project; and when another conversation or process has the same session. The process check reads command lines and cannot find
  a program that rewrites its own.
- Back to the chat: only while the program says in its title that it rests. One that works, asks or says nothing (quit it there
  instead) is left alone. Quitting the program ends its terminal, and the chat has the conversation again. No other terminal is
  ever ended.
- Only a conversation that started in the chat can be followed into a terminal and back. A terminal where someone started an
  assistant by hand is not identified, and is said so.
- The chat's transcript does not receive what is said in the terminal; a notice says so. The session the chat resumes is the one
  it handed over, so a `/clear` or another resume typed in the terminal is not followed.
- What is held is the app's memory: the terminal is the app's own process and ends with it. A second running app on the same
  data folder does not see it.

The rules are in `ws-remote` (`continuation.rs`); `ws_ui` (`remote_continuation.rs`) applies them to the windows.

## Editing files

A file opens in a tab with line numbers, colors, automatic indentation, folding by indentation, undo, find and replace, a row of
keys above the keyboard and Tab, ⇧Tab and ⌘S on a hardware one. Markdown, JSON, comma and tab separated tables and SVG also show
rendered (SVG as a picture, so its scripts do not run), pictures can be zoomed and other binary files are shown as bytes. Files
over 1 MB are read only, a page of whole lines at a time (`buffer`, `ws-remote`, `edit.rs`).

**Saving** is a button press; nothing is saved on its own. `save` names the SHA-256 revision the text was made from and, when the
desktop's editor held unsaved text the user has seen, that text's revision. The computer writes only while both still match, and
otherwise answers with what is there now and changes nothing. A save of what the file already holds succeeds, so a request sent
again after a lost answer is harmless. UTF-8, UTF-8 and UTF-16 with a byte order mark and the file's line endings are kept; a
project's line ending setting applies as it does to a save on the computer. The replaced version goes into the desktop's local
history (`history`, `version`), and the desktop's editor reloads the file when it has no changes of its own. The place rules of
[looking](#looking-at-files-git-and-terminals) apply to writing.

**Drafts** are the phone's: every change is kept in the app's Application Support folder (`drafts/`, one file per file, apart per
paired computer) until the computer has it, so it survives the app closing and the computer being away. Code lists them. Removing
the computer removes them; pairing the same computer again keeps them. When the computer's file or its unsaved text moved on meanwhile, the
phone shows a conflict and the user merges the two line by line (places both changed are marked), keeps either side or discards
their own. The editor's logic is in `RemoteCore` (`FileEditor.swift`, `Drafts.swift`, `Merge.swift`).

## Language features

With a file open, the **Code** menu of the editor asks the computer's language server about the place of the cursor: its
information, definition, references, completions, a rename and the Quick Fixes of the line. It also finds a symbol of the project by
name and lists the file's problems. Completions are shown, not inserted. The menu waits while the phone has unsaved changes, since
the server reads what is on disk.

- `language` names a place, a file, the `version` the phone was sent (the hash that is also the file's `revision`) and an `action`.
  Lines and columns start at 0 and columns count UTF-16 units, as on the computer. A version the file no longer has is refused,
  problems are answered only when they were reported for exactly that text, and the phone drops an answer about another version.
- **Format document** previews the server's formatting, applied like a rename. It is served for a project the computer trusts, with the servers its profile switched on. Taking trust back stops them.
- The servers are the phone's own (`ws-remote`, `language.rs`, on `ws-language`), so unsaved text in the desktop's editors is
  neither read nor touched. At most four run, each stops after five minutes without a request, and switching mobile access off
  stops them all.
- Each request uses a connection of its own. Leaving the answer closes it, and the computer then stops waiting and sends the
  server `$/cancelRequest`.
- A rename or Quick Fix only previews: every changed line of every file, before and after. A fix that runs a command, creates or
  removes files or leaves the project is not offered, and a change too large to read on the phone is refused.
- `apply_edit` writes a preview once, all files or none. It is refused when any of them changed since the preview, a desktop
  editor holds unsaved changes to one, trust was taken back or the preview is over ten minutes old.

## Changing and searching a project

**Go to file** finds a file by a few letters of its path (`find_files`, ranked as on the computer), and a file's menu jumps
to a line. The **Code** tab makes files and folders, renames, moves and deletes them, and searches and replaces across the project. All of
it stays below a listed project or a conversation's folder, and `.git` is neither searched nor changed.

- A change is planned first (`plan_change`): what is in its way, a free name when the one asked for is taken, and how many
  entries a folder holds. `change_file` names the plan's revision and is refused when the entry changed since. Nothing is ever
  replaced, a deletion goes to the computer's Trash, and an entry with unsaved text in the desktop's editor is left alone
  (`manage.rs`).
- A `search` takes a connection of its own. The computer sends `matches` as it finds them, a `ping` while it finds none, and ends
  with `done` or `error`; at most 2,000 matches are sent. Closing the connection cancels it.
- `replace_preview` changes nothing and lists up to 200 files with their revisions and first changed lines. `replace` names the
  files the user kept, and writes each only while it has that revision and the desktop holds no unsaved text of it (`find.rs`).
- The search and replacement engine is `ws_index::search`, which the desktop's Search panel uses too, so both take the same
  case, word, regular expression and path filters. Files over 2 MB and files that are not text are skipped.

## Projects and actions

The phone lists the computer's projects with the favorites and the recently opened ones first (`projects`), stars them (`favorite`)
and switches between them. Switching is the phone's own: `open_project` only puts the project among the recent ones, and the
computer's windows stay as they are. What was written for a new conversation is kept per project, drafts and open conversations by
conversation, so going to another project and back loses neither.

A phone adds projects only inside the folders approved under Settings → Mobile → **Folders for projects from the phone**
(`remote-folders.json`); with none approved it can add nothing.

- `clone_project` clones an HTTPS, SSH or `git://` address into an approved folder, with the connected account's login for HTTPS
  only. A repository on the computer can be cloned only from an approved folder or a listed project. Remote helpers (`ext::`),
  `file://` and anything read as an option are refused.
- `create_project` makes an empty project or copies one of the computer's templates; `import_project` lists a repository that lies
  directly inside an approved folder.
- Cloning and creating go on without the phone. `projects` tells their state and Git's progress, `cancel_task` stops a clone, and
  switching mobile access off stops the clones too. The phone names the task, so a request sent again starts nothing twice.

`actions` lists a project's saved and shared actions with their last run and the end of its output, with what looks like a secret
replaced. `run_action` names the command that was on screen, so that one that changed since is not run; it runs in a terminal behind
the one in view, and `stop_action` stops it.

**Tests** lists the tests a project's files declare (`project_tests`, found as the desktop's list finds them, 500 at most) and
runs one (`run_test`) in a terminal of a trusted project; it is stopped with `stop_action` by its id.

None of this trusts a project by itself. A new one is not trusted, and until it is on the computer or by a
[trusted phone](#trusted-phones), actions and conversations are refused
(`ws_ui`, `remote_projects.rs`; the rules for folders and addresses are `ws-remote`, `projects.rs`).

## Tool servers

A project on the **Code** tab's list has **Tool servers**: those of its `.mcp.json` (and of the folders above it) and of the
profile's `tool_servers.json`, with the approvals of `trust.json`, the same files and trust the desktop uses. Both methods are
for listed projects (`ws-remote`, `tool_servers.rs`; `ws_ui`, `remote_tool_servers.rs`).

- `tool_servers` answers with each server's name, file, address or command, whether it is allowed for the project, and whether
  its program is installed. Nothing is started or contacted to find out, and it is read only when the screen is shown.
- A definition is never sent as written. A word is shown only when it is of a kind that holds no credential or folder (an
  option, a package name, a number, a `${NAME}` reference); everything else is `•••`, and so are logins, queries and token-like
  parts of an address. This is an allow list, but it judges words by their shape, so it cannot promise that no secret looks
  like one.
- `change_tool_server` (`add`, `edit`, `remove`, `enable`, `disable`) needs Settings → Mobile → **Let paired phones manage tool
  servers**, which is off until used (`tool_servers` in the identity file), and a trusted project. It names the revision of the
  list, and is refused when a definition, an approval or the trust changed since.
- A server with a masked part can be removed or switched off, but not switched on or edited: it is reviewed on the computer.
- A phone writes only what can be shown back in full: an `https` address (or `http` to the computer itself), or a program by
  name with options and package names; no shells, paths, variables or headers. It writes the profile's file or the project's
  own, not one above it or behind a link.
- A server a phone adds or edits is off until it is switched on in a second step. Nothing starts until an assistant next does.
- Signing in (OAuth), keys and the servers set up inside an assistant's own configuration stay on the computer; the phone has
  no method for them.

## Automations

The **Automations** tab lists the computer's scheduled tasks while its Automations extension is on. A new one is written blank or from
a ready-made task; its words, project, agent and schedule can be changed; it can be paused, resumed, run now and deleted (after a confirmation; the conversations of its runs stay). Its runs are listed
with their try, duration and failure, and each leads to its conversation, which is the run's log. Models and reasoning are chosen on
the computer.

The computer keeps the schedule and starts every run (`ws_ui`, `remote_automations.rs`, with `workspace/automations.rs`), so nothing
depends on the phone being connected; the phone reads what happened when it next asks, every five seconds while the tab is open. The
usual rules of a run hold: a project that is not trusted, or full access that was never confirmed, is refused and written into the
history. A phone names only listed projects and agents that can talk. With the extension switched off the computer still lists the
automations (`automations` says `"on": false`) and refuses to change or start them.

A schedule's time of day is meant in its **time zone**: an IANA name, or empty for the computer's own clock, whatever zone the phone
is in. Daily and weekly runs keep that time across clock changes; shorter ones (from every minute to every hour) count real time from when they were saved. Changing the
zone moves the next run to the written time there.

## Pull requests and workflow runs

The pull request button on the **Git** tab shows what the hosting service has for the selected project: its open pull requests, and on
GitHub its workflow runs. A pull request can be opened for a branch that is already on the service ([push it first](#staging-and-publishing)). On
GitHub a pull request shows its merge check, reviews, checks, changes and comments, and takes a review with comments on lines. A pull request the service can merge is merged after a confirmation, if **Let paired phones merge reviewed work** is on (`merge_pull`, at the commit that was read). A run
shows its jobs and each ended job's log, loaded from the end, and a finished run or a failed job can be started again. GitLab and Azure DevOps pull requests are listed and opened here and read in the browser.

The computer asks the service with its own account for the project's remote, off the interface thread, so no token reaches the phone
(`ws-remote`, `hosting.rs`; the account is picked in `ws_ui`, `remote_views.rs`). What the phone changes is confirmed there first and
names what was seen:

- `pull_review` names the commit that was read. A pull request with new commits since then is refused before anything is sent, and the
  phone drops the line comments written on the older changes.
- `rerun_run` names the attempt that was confirmed. A run that was started again meanwhile, or has not ended, is left alone.

A check, run or job is `pending`, `passed`, `failed` or `incomplete` (cancelled, stale or without a result), decided by the computer
as it is for the desktop app (`Outcome`). A comment the changes moved past is marked outdated. Lists and patches that are cut say so.
Both sides test these answers against `crates/remote/tests/fixtures/hosting.json`.

## Repositories and issues

The issues button on the **Git** tab lists the projects whose repository a connected account serves, with the connected services, and
then a repository's issues (work items on Azure DevOps): searched on the computer, loaded 50 at a time (`pages`, at most 20), and
opened with their comments. The phone can open an issue, change its title, text and labels, comment, close (with a reason on GitHub)
and reopen. The computer asks with its own account (`ws-remote`, `issues.rs`, on `ws-tracker`), so no token or login reaches the
phone. There is nothing to switch on: the Inbox of the desktop app has no extension switch either.

| Request | Effect |
| --- | --- |
| `repositories` | listed projects with their service and repository, and the connected services with their hosts |
| `issues` with `project`, `state`, `search`, `pages` | the list, `more`, and `incomplete` when the search stopped before the service ran out |
| `issue` with `number` | the issue, its newest 200 comments (the first 200 on Azure DevOps), a `revision` and the `task` text |
| `create_issue`, `comment_issue` | done once under the request's `operation`, so that a lost answer never posts twice |
| `edit_issue` with `seen` | only the parts that are named; refused when the title, text or labels changed since `seen` |
| `set_issue_state` with `open`, `reason` | nothing is sent when the issue already is as asked |

- `write` is `false` when the service is sure to refuse changes (the probe of `ws_hosting::write_access`, which changes nothing);
  the phone then only reads, and the computer refuses a change before sending it.
- Text of over 60,000 characters is cut and cannot be edited from the phone. Changing a work item's text replaces its HTML with
  plain text.
- **Start a task** fills a new conversation's draft with the text the desktop's Inbox starts one with (`item_task`), so the
  conversation is linked to the issue. The user sends it; the usual trust rules apply.
- Both sides test these answers against `crates/remote/tests/fixtures/issues.json`.

## Usage and settings of the computer

The app's own settings hold what is this device's: its appearance and a list of its keyboard shortcuts. Under **On your computer** are
two screens, for one profile at a time.

- **Usage and limits** (`usage`): the limit windows of each account with the time they start again, and the tokens and estimated cost
  of the last 24 hours or 7, 30 or 90 days, in all, per assistant and per account. The computer adds them up with the function its own
  Usage page uses (`period_report`), from the same session logs, so both show the same figures for a period. Costs are estimates at
  list prices. A figure the computer does not have (no session logs, no price, no reset time) is said to be missing, not zero. The
  logs are the computer's, so the tokens of a period are not those of one profile; the limits follow what its conversations were told.
- **Settings** (`settings`): what new conversations start with, how the computer behaves and whether each language server is on,
  installed and running, and the spending limits. Only the fields of `host_summary.rs` are sent: no token, path, command line or environment variable.

- **Changing** (`change_setting`) needs Settings → Mobile → **Let paired phones change settings**, which is off until used
  (`settings` in the identity file). It takes the behaviour switches, keeping awake, the three spending limits, which account new conversations of an
  assistant use (from **Usage and limits**) and which language servers are on; merging after
  a turn also needs the merge switch. Permission modes, the assistant, adding or signing in accounts and the programs of language servers stay on the computer.

The settings screen also says how the computer's backups stand (`backup_status`) and makes one there (`back_up_now`). The
file stays on the computer; restoring and backup settings are done there.

The profile is picked on the phone and changes nothing on the computer. Only a profile with a window open there can be read, and
picking another drops what was read at once. Opening the usage screen asks the assistants for their limits, at most once a minute.

## Simulators and emulators

The **Devices** area shows and controls the iOS simulators and Android emulators of the computer while the Simulator extension is
on there. A device is started (without a window of its own), connected to and turned off; its screen takes touches, and there are
Home, Android's Back and Recents, rotation, screenshots, recording, deep links, the last lines of the log and installing an app.
What the computer lacks (Xcode, the Android SDK, AXe for touching a simulator) is listed under the devices.

- The methods are `devices`, `device` (with an `action`), `frame` and `touch`. `ws-remote` holds the connected devices in its
  `Hub` (`devices.rs`), which uses `ws-devices`; the interface only checks that the extension is on and that a named project is
  listed.
- Every request names its device, and the phone's viewer of a screen (`DeviceViewer`) belongs to one device, so switching cannot
  send input to another. Touches are ten-thousandths of the picture together with the size of the screen it shows, which follows a
  rotation. A simulator's rotation and its Home without AXe use Apple's menu, which acts on the window in front, so they are refused
  while several simulators run.
- Pictures and touches each have a connection of their own, apart from conversations. The phone asks for one picture at a time, so
  a slow network gets fewer pictures instead of a queue, and asks for smaller ones when they arrive late.
- Leaving the screen or the app gives the connection to the screen up. The computer also does so after 15 seconds without a request
  and lifts a finger that stayed down for 10. The device goes on running.
- A build to install is an `.apk`, or an `.app` below a folder named for `iphonesimulator`, found in a listed project; the phone
  cannot name another file. A recording is kept in `recordings/` of the data directory, is finished after five minutes at the
  latest, and is sent to the phone when it is at most 10 MB.

## Extensions and notes

Settings → Extensions on the phone lists the computer's extensions (`extensions`), marks the ones the selected project recommends and
says what one needs: that it is not available yet, needs a newer app, or applies after a restart. `toggle` switches one as the
Extensions view does; a paired phone is the authorization. `overview` names the extensions that run, so an extension's tab comes and
goes with it.

The Notes tab shows the notes of the selected project while Notes is on; switched off, every note request is refused. Each request
names the project and the note, and the computer serves only a listed project. Search runs on the computer. What is written stays on
the phone, by project and note, until it is saved.

No side overwrites the other:

- The document is changed under one lock (`Host::update_data`), by the desktop view and the phone's requests alike.
- `editnote` and `deletenote` name the revision of the words that were on screen. A note that changed since is answered with a
  conflict and the current note; the phone offers to keep its own text, save it as a new note or discard it.
- The desktop view does the same: typing over a note that changed elsewhere goes into a "(conflicted copy)".
- `createnote` carries an id the phone chose, so a request sent again makes no second note.

The rules are in `crates/notebook`. When windows of several profiles list one project, the phone always gets the same profile's notes.

## Previewing a development server

The **Preview** tab shows a development server that runs on the computer, such as the one the desktop's browser pane opens.

A server is reachable from the phone only while it is switched on under Settings → Mobile → **Shared development servers**, which
lists the servers started from the app in the listed projects. Shares are kept in memory: they end when the switch is turned off,
when mobile access is switched off or renewed, and when the app quits.

- The phone asks for the list with `previews` and opens `tunnel` with a port on a connection of its own. From the answer on, that
  connection carries the bytes of one connection to the server (`preview.rs`), so HTTP, server-sent events and WebSockets, and with
  them hot reload, work unchanged. An unlisted port is refused, and ending a share closes its tunnels. At most 32 are open; the
  oldest gives way.
- On the phone, `PreviewForwarder` listens on its own loopback address, at the same port when that is free, and the web view loads
  `http://localhost:<port>/`. Other apps on the phone can reach that port too, so a connection is passed on only when its first
  request carries a cookie made for this web view. The listener is closed when the page is left, the app goes to the back or the
  share ends.
- The page itself stays on the shared server; a link elsewhere opens in the phone's browser. A page that calls a server on another
  port of the computer does not reach it: the cookie is not sent there, so the development server has to proxy such calls.
- The page reports its console, errors and requests (`diagnostics.js`): addresses, statuses and console text, never headers or
  bodies. What looks like a secret is replaced before it is kept, which cannot promise to find every one.
- A screenshot, marked up with a finger, is sent with `attach` to the picked conversation as a JPEG of at most 1,600 pixels on its
  longer side. The computer takes a JPEG or PNG of up to 2 MB and names the file itself (`picture.rs`).

## Browser tabs of the computer

The **Browser** tab of the phone shows and drives a tab of the desktop's built-in browser: the same page, never a second browser
session. That browser is signed in to the user's accounts, so nothing is reachable until a tab is switched on under Settings →
Mobile → **Shared browser tabs**, one tab at a time. Shares are kept in memory and end like those of development servers; a tab
that is closed, or moved to or from a window of its own, is no longer shared. A share follows its tab to whatever page it goes.

| Request | Effect |
| --- | --- |
| `browser_tabs` | the shared tabs: title, address without login, query or fragment, whether it is loading and on screen |
| `browser` with `tab`, `action` | `select` puts it on the computer's screen; `back`, `forward`, `reload`, `close`, `open` (an `http` or `https` address without a login) |
| `browser_frame` with `tab`, `max`, `quality` | a JPEG of the page with its `view` name, or `blocked` |
| `browser_input` with `tab`, `view` | a `tap`, `scroll`, `text` or `key` (`enter`, `backspace`, `escape`) on that picture |

- **Pictures** come from the system's picture of the app's own window, cut to the page (`ws-remote`, `browser.rs`; `ws-ui`,
  `remote_browser.rs`), so nothing of another app is in them. Only a tab that is on screen can be pictured (`blocked` is `hidden`
  otherwise), and a minimized window or a sleeping display has none. A picture is at most 1,600 pixels and 512 KB.
- The phone asks for one picture at a time, only while the screen is shown and the app in front, asks for smaller ones when they
  arrive late and less often while the page stands still. An unchanged picture costs a few bytes. The computer takes one picture
  of a tab at a time and keeps none.
- **Touches** name their picture. One is refused (`stale`) when a newer page was sent, the picture is over 5 seconds old, or the
  document, address, viewport or (for a tap) scroll position changed. The phone drops what waits after a refusal or a lost
  connection, and nothing is sent twice.
- **Sensitive pages**: while a visible password, one-time code or payment card field is on the page, no picture is sent and nothing
  is done (`sensitive`). Frames of other origins cannot be looked into: a card or sign-in form in one is in the picture, though the
  phone cannot touch or type in it.
- The page is driven by a fixed script (`browser/phone.js`), never one of the phone's, with events a page can tell from real ones.
  JavaScript dialogs are not shown (the web view dismisses them), and file uploads and downloads stay on the computer. Cookies,
  stored data and saved sign-ins are never sent.
- A picture can be marked up and sent with `attach` to a conversation the user picks, as for a previewed server.

## Attaching files

A message and a new conversation can carry pictures from the camera or the photo library, files from the Files app and files of
the conversation's or project's folder on the computer, at most ten in all. The assistant gets them as the desktop's message box
sends attachments: as mentions of files after the words, which every assistant that can talk reads from disk.

- A file of the computer is only named (`references`). The computer takes it when it is a file below that folder, under the
  place rules of [looking](#looking-at-files-git-and-terminals).
- A file of the phone is sent in pieces of at most 128 KiB, up to 20 MB (`upload_begin`, `upload_chunk`; `upload.rs`). Each piece
  names its offset, so a piece sent twice is written once and `upload_begin` tells where to go on after a lost connection. Only
  pictures (JPEG, PNG, GIF, WebP), PDF and UTF-8 text are taken, judged by their bytes; the phone converts other pictures, such as
  HEIC, to JPEG.
- `submit` carries the words, the finished uploads and the references. The uploads move to `attachments/` of the data directory;
  when the message is refused, they wait again, so that nothing is sent twice. The words stay in the phone's field until the
  computer has taken the message.
- Removing a file sends `upload_cancel`. What a phone leaves behind (`phone-uploads/` of the data directory) is removed an hour
  after its last piece, at the next upload, and whenever the service starts or stops. The list of added files is kept while the
  app runs, not across its restarts.

A sent message is shown as on the computer: its mentions of attached files are taken out of the words, and `attachment` reads
each picture, named by the conversation and the path of the mention. The computer answers only pictures inside that
conversation's folder or `attachments/`, scaled to at most 2,048 pixels, as base64 under `image`. A computer without the method
leaves the phone with the files' names.

## Pairing

Settings → Mobile switches access on and shows a QR code. The phone's camera (or the app's scanner, or the pasted link) reads
`<name in lower case>://pair?host=…&port=…&token=…&pin=…`:

| Part | Meaning |
| --- | --- |
| `host` | the computer's `.local` name, its address on the local network and, when Tailscale is up, its Tailscale address |
| `port` | 47821 (47822 for a development build) |
| `token` | the pairing secret, 256 random bits |
| `pin` | SHA-256 of the computer's certificate |

The phone keeps the pairing, with those of its [other computers](./mobile-connections.md), in its Keychain, for that device only, readable while the phone is unlocked (from the first unlock on
with notifications on, see below). **Unpair all phones** makes a new secret and closes every
connection.

In the app, everything known through a pairing belongs to its `Session` (`apps/gcode-ios/Core`). Pairing, switching to another
computer or removing the one in use closes
that session and its connection and rebuilds the screens, so a late answer of the old computer changes nothing.

## The connection

TCP with TLS. The certificate is self-signed and made on first use; the phone accepts exactly the pinned one. One JSON object per
line; a subscription (below) has a connection of its own:

```text
→ {"id":1,"method":"hello","token":"…","version":1}
← {"id":1,"ok":{"version":1,"name":"…","capabilities":["overview","thread","send",…]}}
→ {"id":2,"method":"thread","thread":"…","known":"<revision>"}
← {"id":2,"unchanged":true}            or {"id":2,"ok":{…},"revision":"…"}   or {"id":2,"error":"…"}
```

Methods: `automations`, `save_automation`, `switch_automation`, `run_automation`, `delete_automation`, `overview`, `thread`, `watch`, `send`, `start`, `start_options`, `composer`, `choose`, `input`, `answer`, `reply`, `stop`, `folder`, `file`, `git`, `terminals`, `screen`, `previews`, `tunnel`, `attach`, `attachment`, `devices`, `device`, `frame`, `touch`, `browser_tabs`, `browser`, `browser_frame`, `browser_input`, `language`, `apply_edit`, `search`, `replace_preview`, `replace`, `plan_change`, `change_file`, `threads`, `entries`, `tool_output`, `organize`, `find_threads`, `lineage`, `edit_queued`, `cancel_queued`, `regenerate`, `branch`, `repository`, `git_status`, `git_diff`, `git_stage`, `git_run`, `git_task`, `shells`, `open_shell`, `close_shell`, `shell_input`, `console`, `upload_begin`, `upload_chunk`, `upload_cancel`, `submit`, `repositories`, `issues`, `issue`, `create_issue`, `edit_issue`, `comment_issue`, `set_issue_state`, `push_register`, `push_revoke`, `push_event`, `usage`, `change_setting`, `backup_status`, `back_up_now`, `trust_project`, `find_files`, `project_tests`, `run_test`, `packages`, `running_commands`, `stop_command`, `notices`, `dismiss_notice`, `snippets`,
`feedback`, `debug`, `trust_list`, `distrust`, `environment`, `secrets`, `profiles`, `skills`, `storage`, `backup`,
`workspace_export`, `workspace_import`, `hosting_accounts`, `agent_accounts`, `computer_terminal`, `device_setup`, `design`,
`spotify`,
`tasks`, `worktrees`, `task_review`, `task_merge`, `work`, `tool_servers`, `change_tool_server`, `continuation`, `settings` (`crates/remote/src/protocol.rs`, and `apps/gcode-ios/Core` for the other end). The list of conversations is asked for
again every three seconds while the app is in front; an
unchanged answer costs a few bytes. Connections, line length, waiting times and requests in flight are limited (`server.rs`).

### Requests in flight

A computer that lists `multiplex` answers each request when it is done, not in the order sent, and the phone tells the answers
apart by their ids. A slow read therefore holds up nothing else on the connection.

| | |
| --- | --- |
| places | 4 reads, 3 changes and 2 for stop and decisions (`answer`, `reply`), so that reads never keep a stop waiting; the computer takes at most 12 |
| order | changes of one conversation, file, note, terminal, device or project go one after another, as they were asked (`Effects.swift`); reads do not wait for each other |
| deadline | 25 seconds for each request; the computer gives up after 20. A connection that brought nothing meanwhile is closed |
| cancelling | a read whose screen was left is given up and `{"method":"cancel","request":<id>}` sent; the computer still answers, which frees the place. A change is always seen through |

A computer without `multiplex` is sent one request at a time.

### Changes and lost answers

A change carries an `operation` id of the phone's own (keys and touches do not: they are sent once, as they happen). A computer
that lists `operations` carries it out once and answers every further sending of it with the first outcome (`operations.rs`); it
remembers 256 of them in memory, under the `ledger` name that `hello` tells. The oldest finished one gives way, so that one
still under way is not done a second time.

- When the answer is lost, the phone reconnects and sends the same request under the same id.
- When that fails too, or the computer is still at work (`"code":"uncertain"`), the user is told that it is not confirmed. For what
  would do harm twice (messages, pictures, new conversations, runs, saves, pull requests and the like) the phone keeps the id for
  ten minutes, so that sending the same again settles the first one. It is written to `operations/<pin>.json` before the request is
  sent (a digest of what was asked, not its text), so that it is still known after iOS ended the app; removing the computer
  removes it.
- The same such change asked again while the first is under way takes the first one's outcome.
- When the computer's app restarted meanwhile (another `ledger`), the ten minutes are over, or the computer has no `operations`,
  nothing is sent again by itself: the phone says that it cannot tell whether it happened, for the user to look first.

## Starting a conversation

`start_options` names a listed project and answers with the assistants, each with its accounts, models, reasoning levels and
permission modes, what the computer's settings would start it with and why something cannot be picked: conversations or the
assistant switched off (in the settings or for the project), a program that only runs in a terminal or is not installed, full
access that was not confirmed, and, for the whole project, missing trust (`ws_ui`, `workspace/remote_start.rs`; `ws-remote`,
`start.rs`).

`start` takes the pick as `choice`: `assistant`, `account` (empty for the assistant's own sign-in) and, when named, `model`,
`effort` and `mode`; a part left out is the assistant's own default, not the app's. It is checked against the options of that
moment and refused, saying which part, when the computer no longer offers it. Without `choice` the settings decide. A computer
that does not list `start_options` is sent none, since it would ignore it.

A start changes none of the computer's defaults. A conversation started on another assistant or account than the app's keeps it
(`kept_from`) until the user chooses something else on the computer: an assistant in that conversation, or another assistant or
account for the app.

## The message box

The box of a conversation has the computer's controls: the model with its reasoning level, the permission mode, and under it the
branch and the limits of the account. `composer` answers with what the computer's own card of the model offers for the assistant
the next message goes to, what is picked and the account's limit windows as the computer knows them. `choose` names `model`,
`effort` and `mode` (a part left out is the assistant's default); it is checked against the same offer, so full access has to be
confirmed on the computer first, and while a turn runs it applies to the next message, as on the computer. The assistant and
account are changed on the computer.

## Following a conversation

While a conversation is on screen the phone opens a second connection and sends `watch`. From then on only the computer writes:

```text
→ {"id":2,"method":"watch","thread":"…","known":"<cursor>"}
← {"id":2,"ok":{…},"revision":"c1"}                     or {"id":2,"unchanged":true}
← {"id":2,"change":{"from":"c1","cursor":"c2","writing":{"append":"…"}}}
← {"id":2,"ping":true}
```

- A `change` holds only what differs: text added to the reply (`append`, or `set` when it is replaced), the entries that are new or
  different (`items`, with `earlier` and `total`, so that entries taken back go too) and each other field, `queued` and `requests`
  included, as a whole (`change.rs`).
- The cursor is the conversation's revision. A phone that reconnects names it and is sent the conversation only when it changed
  meanwhile, once and whole. It reconnects 200 ms after losing a subscription that had held for five seconds, and after two
  seconds otherwise. A change whose `from` is not the phone's cursor, or whose entries do not add up, is a gap: the phone
  drops its cursor and subscribes again. Nothing is kept on the computer for a phone that is away.
- The application raises a `Signal` when the conversation changes, or reply text arrives for one that is not being drawn; the signal holds one mark, not events. The connection
  then asks for the conversation and sends the difference, at most every 100 ms. A slow phone therefore gets fewer, larger changes
  instead of a queue.
- A quiet subscription sends a `ping` every 15 seconds and reads nothing on either side. The phone gives it up after 40 seconds of
  silence, and closes it when the screen is left or the app goes to the back. At most four are kept; the oldest gives way.
- A computer that does not list `watch` is asked with `thread` every second while a turn runs and every three seconds otherwise.

Measured on one Mac with the phone's `Client` against the server over loopback, for a conversation of 150 entries and a reply of
200 words written over ten seconds. Bytes are what crossed the network, TLS included; the delay is from a word being written to it
being in the phone's model, without drawing it.

| | `watch` | asking every second |
| --- | --- | --- |
| delay, median / 95th percentile | 61 / 108 ms | 531 / 964 ms |
| bytes for the reply | 16 kB | 1.1 MB |
| bytes for the reply, network cut in the middle | 106 kB | 978 kB |
| bytes in a quiet minute | under 200, four pings | about 260 for each request |
| reads of the conversation: during the reply / quiet | about 10 a second / none | 1 a second / 1 for each request |

What the app costs under load, and how that is measured again, is in [mobile-performance.md](mobile-performance.md).

## Older conversations and entries

A look carries the newest only: the list the 200 newest conversations (and every older one that waits for the user), a
conversation its last 150 entries. A computer that lists `threads`, `entries` and `tool_output` sends the rest when the user asks
(`pages.rs`; on the phone `Paging.swift`).

| Request | Answers |
| --- | --- |
| `threads` with `before`, the `older` of the overview or of the page before | the next 100 lines and the next `older`. A cursor is the time and id of the last line, which new conversations do not move |
| `entries` with `thread`, `before`, `limit`, `at` and `mark` | up to 150 entries that end before the position `before`. `at` and `mark` (a hash of an entry's kind and words, call or duration) name an entry the phone holds; when it is not there any more the answer is `reset` |
| `tool_output` with `thread`, `position`, `mark` and `offset` | 20,000 characters of the whole summary and output of a step that was sent `cut`, with the `next` offset |

- The phone lists each conversation once, by id. Those that new ones push out of the overview stay below it; when so much is new
  that some could be missed, the older pages are dropped. It keeps at most 2,000 older lines. An older line is as it was when it
  was loaded until it moves up into the overview; pulling the list down drops the older pages.
- Entries that leave the last 150 stay on screen. The phone keeps at most 1,200 earlier ones, in one unbroken run: reading far
  back gives up the newer ones, which can be loaded again where they are missing. A rewritten transcript drops them all.
- The list's search filters what is loaded at once and asks the computer for the rest, archived conversations included
  ([Organizing conversations](#organizing-conversations)).

## Organizing conversations

A row of the list and a conversation's menu pin, unpin, archive and restore it; **Archived** lists what was set aside. The
computer's conversations are changed, so both sides show the same. As on the computer, archiving takes the pin off.

| Request | Effect |
| --- | --- |
| `organize` with `thread`, `pinned`, `archived` | sets the marks that are named |
| `find_threads` with `query`, `archived` | searches titles, projects and what was said, newest first, at most 50 (`more` says so); without words it lists the archived ones |
| `lineage` with `thread` | the conversation it came from, the ones branched off it, its worktree's name and the assistant's session |
| `edit_queued`, `cancel_queued` with `message` | changes or removes a waiting message by the name in the detail's `queue`. One that was sent or removed meanwhile is refused, and the phone keeps the words |
| `regenerate` with `position`, `at` | asks a message again, only between turns and only while that message is still there |
| `branch` with `text` | a new conversation that refers to this one, as *Branch in new thread* does |

A branch is not a fork of the assistant's session: none of the assistants is asked to fork one. The new conversation is handed
what was said as a reference, the original stays as it is, and the parent is read from the reference on the first line (or from
`started_by`). Which entry a branch was made at is not recorded. **Edit and send again** sends a new message, and **Quote in
reply** puts the whole reply (its first 2,000 characters) above what is written.

The message being written for a conversation is kept on the phone, apart per paired computer (`drafts/messages/`,
`MessageDrafts.swift`), shortly after typing pauses. A send takes out only what the computer accepted; what was typed meanwhile
stays. Unpairing removes the drafts.

## Voice dictation

Off until **Voice dictation** is switched on in the app's settings, which also picks the language. It adds a microphone beside the
message field of a conversation and of a new one; the keyboard's own dictation works without it. iOS asks for the microphone and
speech recognition at the first recording.

Speech is recognised by the system on the phone only (`requiresOnDeviceRecognition`). A language the phone cannot recognise by
itself is refused, and the user types instead; there is no route through the computer or a speech service. No audio is written to
disk, sent or logged, no transcript is logged, and nothing about it uses the protocol, an assistant or tokens.

The words collect in a sheet, where they can be paused, resumed, corrected or cancelled. **Insert** puts them over what was
selected when the sheet opened (before iOS 18, at the end) and sends nothing. A draft that changed meanwhile loses nothing: the
words go to the same place if the text before it is unchanged, and to the end otherwise. The microphone is turned off on pause,
on leaving the sheet, in the background, at a call or another interruption, when the audio hardware changes, when the pairing
changes and after five minutes. A result that arrives late is dropped (`Dictation` in `apps/gcode-ios/Core`; the microphone and
recogniser are in `DictationRecorder.swift`).

## Parallel work

**Parallel work** (the two figures above the list of conversations) shows the conversations that are at work, wait, are held for a
limit or have work that is not merged, each under the one whose assistant opened it. A line says which assistant and model it runs
on, what the assistants reported it cost, where it works (the project's folder, a linked worktree, another folder or one that is
gone), how many others are at work in the same folder, and its branch and pull request. The computer keeps no task graph of its
own: the lines are its conversations.

| Request | Answers |
| --- | --- |
| `tasks` with `before` | the newest 200 lines (and every one that waits), then 100 a page; the workers one assistant may have at once and whether this phone may merge |
| `worktrees` with `project` | up to 50 linked worktrees with branch, number of changed files, locked and missing. Only one that is a listed project is named by path |
| `task_review` with `thread`, `file` | the branch's commit (`revision`), up to 200 files, conflicts with the fetched base, the patch of `file` up to 60,000 characters, why it cannot be merged and why the latest work on it failed |
| `task_merge` with `thread`, `revision` | has the pull request merged while the branch is at `revision`; it answers when the merge is under way |

- The phone asks for the list every three seconds while the sheet is open and for a review every ten (three while merging) while
  it is shown, only while the app is in front. An unchanged answer costs a few bytes, and none of these asks an assistant anything.
- Starting, stopping and trying again are the requests of a conversation (`start`, `stop`, `regenerate`), with their operation
  ids. **Stop all** sends one `stop` for each, and says how many failed.
- Merging is off until **Let paired phones merge reviewed work** (Settings → Mobile, `merge` in the identity file) is switched on.
  It goes the way of the second approval on the computer (`ws_ui`, `workspace/remote_tasks.rs`): only an open pull request, of a
  trusted project, with nothing left uncommitted and no job under way, at the reviewed commit. Failed checks and conflicts are
  told on the phone; a merge asked for from a phone never has an assistant fix them by itself.
- Not there: the app makes and removes no worktrees, so there is no launch into a new one (a linked worktree made elsewhere and
  opened as a project takes `start`); assistants' conversations cannot be paused; there is no token or cost budget.

## Approving work

**Review work** (in a conversation's menu, under its changed files and on its line of parallel work) shows what approving would
commit, on which branch and into which base, and each file's patch: the same plan the desktop's dialog makes, so only the
conversation's own changes are offered. A file that may hold a key or password starts unticked. **Commit, push and open pull
request** never merges; merging is the separate confirmation of [Parallel work](#parallel-work), behind its switch.

| `work` with `action` | Does |
| --- | --- |
| `review` with `branch`, `file` | the step that is next (`publish`, `open_pull_request`, `merge` or `none`), files, commits waiting for a push, the messages files can be restored to, why the latest attempt failed and the `revision` |
| `approve` with `revision`, `files` | commits the chosen files, pushes and opens the pull request, leaving out what is done; it answers when the work is under way |
| `restore_preview`, `restore` with `at` | the files a restore would change with their patches, and the restore of exactly those |
| `recover` with `recovery` | gives back what a restore replaced; only the conversation's own recovery points |
| `discard_preview`, `discard` | what would be removed, and its removal; the remote branch and pull request only when named |

- Every change names the `revision` of what was on screen: the content of the files, HEAD and the branch. When any of them moved,
  nothing is done. An approval is compared again by the commit itself, since other conversations share the folder.
- A push or pull request that fails keeps the commit; the next review offers only what is left. A failed restore says which files
  stay changed and can put the earlier ones back.
- Restore and discard change only the listed files; other edits in the folder stay. A restore of more than 200 files cannot be
  reviewed in full and is done on the computer.
- Nothing is changed while the conversation works, waits for an answer, is open in two places, has a job on its branch or belongs
  to a project that is not trusted. Like [staging and publishing](#staging-and-publishing), it needs no switch.
- The work is the desktop's own (`ws_ui`, `remote_work.rs` and `workspace/work_branches/remote.rs`, `discard_work/remote.rs`).

## Approvals

A request's input is sent with the conversation up to 1,500 characters and marked `complete: false` when it is longer; `input`
returns all of it. Allow and Always (`answer`) have to name the request's `revision`, a hash of what an approval acts on, so a
request that was replaced is not agreed to (`review.rs`); the phone offers it only once the whole input is on screen. An input over
100,000 characters is marked `desktop` and allowed at the computer only. Deny needs neither. A phone that does not name a revision
can only deny.

## Notifications

Off until the user switches them on in the app's settings, which then asks iOS for permission. They are **local notifications**:
the phone makes them from what it reads from the paired computer itself. No server, vendor relay or push token is involved, and
everything else works the same with them off. [Push notifications](#push-notifications) are a separate choice.

iOS starts the app now and then (`BGAppRefreshTask`, asked for at most every 15 minutes). It asks for `overview` over the usual
pinned connection and reports what is new (`Notifier` and `AlertLedger` in `apps/gcode-ios/Core`):

| Event | Told once per |
| --- | --- |
| a request waits | request id (`pending` in the summary; a computer without it: per time the conversation starts waiting) |
| work finished and not looked at | time the conversation goes from anything else to unread and idle |

- The notification's name is made of the computer, conversation and request, so a second delivery replaces the first. An answered
  request's notification is taken back at the next look.
- What the app has just had on screen is recorded without notifying, when it comes to the front and when it leaves. So is the first
  look of a pairing.
- It shows a fixed sentence and the project's folder name: no title (it comes from the first message), request input or reply.
- Only `overview` is asked for. `thread` would mark the conversation read on the computer.
- A notification has no buttons. Tapping it opens the conversation of that computer, reads it again and says when the request was
  already answered; approving works as always, on what is on screen.
- A refused permission leaves the switch off. A refused secret (unpaired on the computer) takes back every notification and ends
  the looks; removing the computer in use on the phone does the same.

Trade-offs:

- **Late or never.** iOS decides when the app runs, by how it is used and by battery; often it is much later than 15 minutes, and
  not at all for an app that was swiped away, or with Background App Refresh or Low Power Mode against it.
- **Reach.** The computer has to be awake and reachable at that moment (local network, or a private network such as Tailscale).
- **Secret while locked.** A look usually happens with the phone locked, so with notifications on the pairing is readable from the
  first unlock after a restart. Switching them off restores the stricter setting.

## Push notifications

A second switch, **Push notifications**, apart from the local ones and off until used. Without it, and without a sender named on
the computer, nothing differs: no token is asked for and nothing leaves the local connection.

Apple's push service only takes messages from a sender holding the app team's key, which is never part of an app. So there are
three parties (`crates/push`):

| Party | Does |
| --- | --- |
| phone | asks iOS for a delivery token and registers it over the paired connection (`push_register`, `push_revoke`) |
| computer | keeps the registrations (`push-devices.json`), looks at the conversations every two seconds while one exists and tells the sender what is new |
| sender (`push-sender`) | holds the `.p8` key, keeps leases in memory and passes messages to Apple over HTTP/2 |

The sender is not a relay for the protocol: it takes three requests (put a lease, delete it, send under it) and can ask nothing
of a computer. Nobody runs one for you.

### What is sent

An alert is one of two fixed sentences (*Waiting for your answer*, *Work finished*, both with *Open the app to see the
conversation.*), an opaque event id and a tag of the pairing. The event id is a hash of that tag, the conversation's id and the
request's id or the time the work ended. A Live Activity update is two numbers: how many conversations work and how many requests
wait. No title, project, path, text, input or credential.

**What others learn.** Apple learns the delivery token, the app and when something happened, with the fixed sentence or the
counts. The sender's operator learns the same, the computer's network address, and which of the two kinds of alert it is.

**Cost.** Apple charges nothing for the push service; it needs the paid developer membership that TestFlight needs already. The
sender is one small process on a host with a TLS proxy. Its access key is shared by all computers that use it, so it is meant for
one person or team, not for the public.

### Delivery

- A tap asks the computer what the event is about (`push_event`), then reads the conversation as any notification does and says
  when the request was already answered. Nothing in a notification can approve. A tag of an earlier pairing is ignored.
- One event is sent once: the sender remembers ids per lease, `apns-collapse-id` replaces a repeat on the phone, and a local
  notification is not made for an event whose push is on screen. Alerts older than an hour are dropped by computer, sender and
  Apple. Activity updates carry their time, so a late one changes nothing.
- While the sender is away the computer keeps what waits, and tries again every 30 seconds until it is stale.
- What happens while the computer's app is not running, or during its first look after a start, is not told.

### Leases and revocation

A lease lasts a day and is renewed every six hours while the app runs; a phone not heard of for 14 days is dropped. A new token
replaces the old lease, and a token put under a new lease ends the earlier one, so a computer that was away when the phone paired
anew cannot keep sending. A deleted lease cannot be put again. Switching push off or removing the computer in use gives the token back
to iOS (which works with the computer away) and revokes it on the computer. **Unpair all phones** and switching mobile access off
drop every registration. Revocations are sent to the sender as soon as it can be reached; if the computer's app quits first, at
its next start.

### Live Activity

A third switch, offered once push is on. The app starts the activity while it is in front and work is going on, and updates it
from the list it reads; while it is not in front only the sender's updates change it. The computer repeats the counts every four
minutes while work goes on; ten minutes without an update mark the activity **May be out of date**, which is what a sleeping,
offline or quit computer looks like. It ends when nothing works or waits.

### Setting it up

1. Create an APNs key in the Apple developer account and enable Push Notifications for the app's identifier.
2. Run the sender where only its TLS proxy reaches it. The variables are named with the product's prefix (`product.toml`):
   `<prefix>_PUSH_KEY_FILE`, `_PUSH_KEY_ID`, `_PUSH_TEAM_ID`, `_PUSH_ACCESS_KEY` (32 characters or more), and optionally
   `_PUSH_LISTEN` (default `127.0.0.1:8787`) and `_PUSH_TOPIC` (default: the app's identifier). `cargo run -p ws-push --bin push-sender`.
3. Name it on the computer in `push.json` of the data directory: `{"sender": "https://…", "key": "<access key>"}`. There is no
   settings field for this yet.
4. Build the phone app with `PUSH=1 apps/gcode-ios/generate.sh`, which adds the push entitlement. A debug build uses Apple's
   sandbox, a release build production. The TestFlight workflow does not set this yet.

Delivery latency and energy use have not been measured on a device.

## Versions and capabilities

The version is raised only when a change would break a peer that is not updated; a new method or field does not raise it.

| Peer | Treated as |
| --- | --- |
| no `version`, from either side | version 1 |
| a computer without `capabilities` | does what version 1 does (`Capability.version1`) |
| a capability the phone does not know | ignored |
| a method the computer does not list | not offered: the phone says why, and `Client` does not write it |
| `multiplex`, `operations` | not methods but how the connection behaves ([The connection](#the-connection)); `FEATURES` in `protocol.rs` |
| a computer of a version the phone does not speak | the phone says which app to update and sends nothing after `hello` |
| a phone older than `OLDEST_PHONE_VERSION` | refused with `"code":"incompatible"` and disconnected |

A new method is added to `CAPABILITIES` (`protocol.rs`) and to `Capability` (Swift), not to `version1`. Both sides test the
handshakes in `crates/remote/tests/fixtures/handshake.json`.

## In the desktop app

`ws-remote` knows nothing about the interface. `ws_ui` (`remote.rs`) runs each request on the interface thread against the windows:
`chat/remote.rs` acts on a conversation as its controls would, and `ws-remote` (`wire.rs`) turns conversations into what is sent.
Nothing the
phone does opens a dialog on the computer: what would need one is refused and said on the phone, unless a
[trusted phone](#trusted-phones) confirmed it itself.

## Availability

The service starts and stops with the Mobile access switch. What it serves belongs to the profile windows (`host.rs`). While the
server listens, closing the last of them (**Log Out**; the close button only minimizes) hides the app on macOS, and minimizes the
window elsewhere, instead of destroying it. Assistants keep running, and the Dock icon brings back the same window, so no
conversation gets a second process. Switching mobile access off closes every connection; from then on Log Out destroys the window.
Quitting ends the service.

The phone tells an unreachable computer (asleep, offline, app quit or access off; the pairing is kept) from a refused secret
(`unpaired`), which only pairing again repairs, from versions that do not fit and from
[another certificate answering](./mobile-connections.md#telling-failures-apart).

## Limits

- The desktop app has to run and the computer has to be awake. With **Keep the computer awake** (General) on *Agent* or *On*,
  the app holds macOS awake while it listens for phones; on *Off*, or with the lid of a laptop closed, it sleeps as usual.
- Without a [push sender](#push-notifications), the phone learns of a waiting request while away from the app only when iOS
  lets it look ([Notifications](#notifications)).
- Away from the local network a private network such as Tailscale is needed; nothing goes through a server of ours.
- Amending, undoing and force-pushing stay on the computer. Merging a pull request does too, unless the user allows it
  ([Parallel work](#parallel-work)); merging branches on the computer is in [History, branches and conflicts](#history-branches-and-conflicts).
- When the macOS firewall is on, it asks once whether the app may accept connections.

## Building the app

```bash
brew install xcodegen
apps/gcode-ios/generate.sh            # writes Mobile.xcodeproj from project.yml and product.toml
open apps/gcode-ios/Mobile.xcodeproj  # choose your team under Signing, then run on a device or simulator
swift test --package-path apps/gcode-ios/Core
```

`bun run ios:install` builds the app, installs it on an iPhone 15 simulator and starts it, with no signing team. `IOS_SIMULATOR`
names another simulator, by its name or identifier.

A simulator has no camera. After starting the app, `ios:install` therefore looks for a minute for the [pairing](#pairing) code on the Mac's screen and opens
its link in the simulator, where the app asks before it pairs. `bun run ios:pair` does only this step, in the booted simulator. The
terminal needs the Screen Recording permission.

## Tests

| What | Where |
| --- | --- |
| the computer's encoder and reader, and the phone's, against the same answers and requests | `crates/remote/tests/fixtures/wire.json`, read by `tests/wire.rs`, `tests/server.rs` and `WireTests.swift`: supported values, fields nobody knows, malformed lines |
| the tunnel: unshared ports, revocation, both directions; pictures that are kept | `tests/preview.rs` |
| a stop answered while a read waits, operations done once across connections, cancelling, a new record after a restart | `tests/server.rs`; the phone's routing, order, lost answers and earlier computers in `ClientTests.swift` |
| staging one of two hunks, committing and pushing to a test remote, stale selections and tasks | `ws-git`, `tests/reviewed.rs`; `tests/staging.rs`, `ChangesTests.swift`, `fixtures/git.json` |
| stash restore, a patch round trip, a canceled recovery, a bisect finished with the desktop's operations | `tests/maintenance.rs`, `MaintenanceTests.swift`, `fixtures/maintenance.json` |
| two saved computers kept apart, probing and backoff, a slow link, a lost connection, a wrong certificate, the exported report | `HostTests.swift` |
| handshakes of old and new peers | `fixtures/handshake.json`, read by both sides |
| the phone's workflows end to end: streaming across a lost network, a lost answer, approval, queue races, one hunk committed, a save conflict, revocation, switching computers, idle bytes and silence | `EndToEndTests.swift` against `remote-fixture` |
| language requests, a Unicode symbol resolved as on the computer, late problems, edits that are applied or refused | `tests/language.rs`, `LanguageTests.swift`, `fixtures/language.json`; trust in `ws-ui`, `tests/remote_language.rs` |

```bash
bash scripts/ci/test-mobile.sh             # the package tests, with the end-to-end ones
```

`remote-fixture` (`crates/remote/src/bin`) is a scripted computer on the real server, protocol, encoders, file and Git services.
It asks no assistant: it makes up replies, counts what would have reached a model and takes commands to cut the network, lose an
answer or revoke the pairing. Which workflow is tested by what is in [mobile-parity.md](./mobile-parity.md).

The screens have no automated tests. The **Mobile** workflow runs the package tests on macOS for changes to the app or `ws-remote`. An iOS release runs the same workflow and
uploads only if it passes. It needs no account, signing team or secret.

## TestFlight

The app is distributed through TestFlight only; it is not submitted to the App Store. It has its own versions
(`ios-v*` tags), and `scripts/release/testflight.sh` archives, signs and uploads it. The **Release iOS** workflow runs that, with
the number of the iOS release (1, 2, 3, …) as the build number, and tags the version once the upload is accepted. It needs the secrets `APPLE_TEAM_ID`, `APP_STORE_CONNECT_KEY_BASE64` (the `.p8` file of an
App Store Connect API key with the Admin role, which lets Xcode create the signing files), `APP_STORE_CONNECT_KEY_ID` and
`APP_STORE_CONNECT_ISSUER_ID`.

App Store Connect takes only builds made with the iOS 27 SDK or later from April 2027, so the job runs on GitHub's `xcode-27` runner
(there is no `macos-27` one). An upload by hand needs Xcode 27 as well.

By hand, the account signed in to Xcode is used instead of a key, and the version is the latest `ios-v*` tag:

```bash
APPLE_TEAM_ID=<team> scripts/release/testflight.sh
```

The app record in App Store Connect, with the bundle identifier of `product.toml` followed by `.ios`, has to exist before the first
upload.

## Languages of the phone app

The iOS app follows the language iOS gives it: English, or Turkish from the String Catalogs in `apps/gcode-ios/App/Resources`.
A key is the English text as the code writes it. SwiftUI looks up literals by itself; a text that is a `String`, in the app or
in `RemoteCore`, is written as `String(localized:)`, and reads the app's catalog. Words the computer sends (names, messages,
errors) and the connection report stay as they come. No workflow checks that every text has a
translation; `scripts/ci/check-mobile-strings.sh` does by hand, given the derived data of a build made with
`SWIFT_EMIT_LOC_STRINGS=YES`.
