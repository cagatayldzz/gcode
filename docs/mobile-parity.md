# Mobile parity

Which desktop workflows the phones can do, which issue asked for it, which methods of `ws-remote` carry it and what tests it.
`crates/remote/tests/parity.rs` fails when a method of `CAPABILITIES` is missing here, a named test file is gone, or a supported
row has neither a test nor a waiver. A computer names the methods it serves, so a phone offers a row only when its methods are
listed ([versions and capabilities](./mobile.md#versions-and-capabilities)); protocol version 1 is the only one so far.

**iOS** is `yes`, `part` (what is missing is in **Not there**) or `no`. **Android** has no app yet (issues #508 and #509), so every
row is `no`.

Test names: `core/X` is `apps/gcode-ios/Core/Tests/RemoteCoreTests/XTests.swift` (on macOS, `scripts/ci/test-mobile.sh`),
`remote/x` is `crates/remote/tests/x.rs`, `ui/x` is `crates/ui/tests/x.rs` (the desktop release runs these on macOS), `push/x` is
`crates/push/tests/x.rs`, and `simulator` is `apps/gcode-ios/UITests` (`scripts/ci/test-mobile-simulator.sh`).

| Workflow | Issues | Methods | iOS | Android | Tests | Not there |
| --- | --- | --- | --- | --- | --- | --- |
| pair, connect, versions, old peers | #479 | — | yes | no | core/Handshake, core/Protocol, core/Wire, remote/wire, remote/server, core/EndToEnd, simulator | |
| revocation, host switch, diagnostics | #477 #542 | — | part | no | core/Host, core/Session, core/EndToEnd | other execution locations (#506) |
| list, read and follow conversations | #454 #475 | `overview` `thread` `watch` | yes | no | core/Following, core/EndToEnd, simulator | |
| send, stop, answer, reply, full input | #454 | `send` `stop` `answer` `reply` `input` | yes | no | core/Client, core/Approval, core/EndToEnd, simulator | |
| older conversations and entries | #455 | `threads` `entries` `tool_output` | yes | no | core/Paging, remote/pages | |
| start with assistant, model and mode | #456 | `start` `start_options` | yes | no | core/StartOptions, remote/start, ui/remote_start | |
| attach files | #457 | `attach` `upload_begin` `upload_chunk` `upload_cancel` `submit` | yes | no | core/Upload, remote/upload, ui/remote_uploads | |
| organize, queue, branches | #458 | `organize` `find_threads` `lineage` `edit_queued` `cancel_queued` `regenerate` `branch` | part | no | core/ThreadAction, ui/remote_threads, core/EndToEnd | forking a provider session; the entry a branch was made at |
| review, approve, restore, discard | #459 #517 | `work` | part | no | core/Work, ui/remote_work | multi-issue batches |
| stage, commit, publish | #465 | `git` `git_status` `git_diff` `git_stage` `git_run` `git_task` | yes | no | core/Changes, remote/staging, ui/remote_git, core/EndToEnd | |
| history, branches, conflicts, maintenance | #466 #467 | `repository` | yes | no | core/Repository, core/Maintenance, remote/repository, remote/maintenance | |
| repositories and issues | #468 | `repositories` `issues` `issue` `create_issue` `edit_issue` `comment_issue` `set_issue_state` | yes | no | core/Issue, remote/issues | |
| pull requests and workflow runs | #469 | `pulls` `pull_draft` `open_pull` `pull` `pull_diff` `pull_review` `runs` `run_jobs` `job_log` `rerun_run` | yes | no | core/Hosting, remote/hosting | merging from this screen |
| development servers and screenshots | #470 | `previews` `tunnel` `attach` | yes | no | core/Preview, remote/preview | |
| simulators and emulators | #471 | `devices` `device` `frame` `touch` | yes | no | core/Device, remote/devices | |
| extensions and notes | #472 | `extensions` `toggle` `notes` `note` `createnote` `editnote` `pinnote` `deletenote` | yes | no | core/Note, ui/remote_notes | |
| automations | #473 | `automations` `save_automation` `switch_automation` `run_automation` | yes | no | core/Automation, remote/automations, ui/remote_automations | deleting |
| usage and settings | #474 | `usage` `settings` | yes | no | core/HostSummary | changing settings |
| navigation on iPhone and iPad | #475 | — | yes | no | core/Navigation, simulator | |
| notifications, push, Live Activity | #476 #536 | `push_register` `push_revoke` `push_event` | part | no | core/Alert, core/Push, push/host, push/sender | FCM; delivery on a device is unverified |
| browse, edit, search and change files | #475 | `folder` `file` `buffer` `save` `history` `version` `search` `replace_preview` `replace` `plan_change` `change_file` | yes | no | core/Editing, core/Find, remote/browse, remote/edit, remote/find, remote/manage, ui/remote_edit, core/EndToEnd | |
| language features | #475 | `language` `apply_edit` | yes | no | core/Language, remote/language, ui/remote_language | |
| terminals | #475 | `terminals` `screen` `shells` `open_shell` `close_shell` `shell_input` `console` | yes | no | core/Console, remote/console, ui/remote_terminals | |
| projects and actions | #477 | `projects` `favorite` `open_project` `clone_project` `create_project` `import_project` `cancel_task` `actions` `run_action` `stop_action` | yes | no | core/Project, remote/projects, ui/remote_projects | |
| parallel work and worktrees | #537 | `tasks` `worktrees` `task_review` `task_merge` | part | no | core/Task, remote/tasks, ui/remote_tasks | task graph, launch into a new worktree, pause, budgets |
| chat and terminal hand-over | #538 | `continuation` | part | no | core/Continuation, remote/continuation, ui/remote_continuation | transcript of the terminal; cost comparison |
| voice dictation | #539 | — | yes | no | core/Dictation | microphone and energy on a device are unverified |
| tool servers | #540 | `tool_servers` `change_tool_server` | part | no | core/ToolServer, remote/tool_servers, ui/remote_tool_servers | signing in (OAuth) |
| host browser tabs | #541 | `browser_tabs` `browser` `browser_frame` `browser_input` | part | no | core/BrowserTab, remote/browser | element-aware annotation (#505) |
| measured performance | #478 #543 | — | part | no | core/EndToEnd | device budgets ([mobile-performance.md](./mobile-performance.md)) |
| native Android app | #508 #509 | — | no | no | | the app |

## Waivers

Checked by hand, because no automated test can reach them:

- Camera scanning, the photo library, the microphone and speech recognition.
- Delivery of push notifications and Live Activities by Apple.
- Frame rate, energy and memory on a phone.
- The screens of the workflows that the simulator run does not open. Their logic is tested in `RemoteCore`.

## Gates

| Gate | Where |
| --- | --- |
| an incompatible protocol or encoder | the fixtures both sides read; `core/EndToEnd` against the server built from the same commit |
| bytes of an unchanged list (at most 250 B a look) | `core/EndToEnd` |
| nothing sent after a conversation is left | `core/EndToEnd` |
| a change done once when its answer is lost | `core/EndToEnd`, `remote/server` |
| reads that never reach a model | `core/EndToEnd`: the scripted computer counts what would ask one |
| bounded state | paging, queue and ledger limits in `core/Paging`, `remote/pages`, `remote/server` |

Token and cost parity of a message sent from the phone with the assistant's own program is that of the desktop app, whose message
path it uses; it is not measured here (issue #524, [cost-parity.md](./cost-parity.md)). Timing and energy are not gated in CI,
since a shared runner's and a simulator's say nothing about a phone.
