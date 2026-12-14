# Extensions

An **extension** is a Rust crate under `extensions/<id>/`. All of its code lives in that folder: its logic, its panel, its tests. The app
does not download or interpret anything: extensions are compiled in, and the user **switches them on and off**.

```text
 crates/app            builds the Registry from every extension crate  (the only place that names them)
   │ ws_ui::use_extensions(registry)
   ▼
 crates/ui             the Extensions view, the panel host, the task dialog   (knows ws-extensions only)
   │
   ▼
 crates/extensions     the contract: Extension, Panel, Host, Event, Effect, View, Node, Task, Enablement, Registry
   ▲
   │ depends on the contract only
 extensions/<id>       one crate per extension: notes, issues, simulator, ai-agent
```

## The contract (`crates/extensions`)

| Item | Role |
| --- | --- |
| `Extension` | `info()` (identity, text, icon, version, whether it needs a restart, what it contributes) and an optional `panel()` |
| `Info` | `Info::new(id, name, description, publisher, version, icon)` with `.restart()`, `.contributes(&[..])`, `.planned()` |
| `Panel` | the state machine of a panel: `update(&Event, &Fields, &dyn Host) -> Vec<Effect>`, then `view() -> View`; also `badge()` and `pending()` |
| `Event` | `Init`, `Refresh` (a quiet nudge when the window comes to the front and every minute while it is: panels that show a service's data read it again, keeping the user's choice and drafts), `Click`, `Select`, `Tab`, `Input`, `Menu` (an action of a row's context menu), `Attach` (an image pasted or picked) |
| `Effect` | `Notify`, `Error`, `OpenUrl`, `OpenAccounts`, `PickImage` (ask for an image file), `Task` (a long job in a dialog) |
| `Host` | what a panel may ask the app for: `repository()`, `request()` to that repository's service, `load_data()` and `save_data()` (a saved document per project), `save_attachment()` (an image kept next to it, in `<id>/<project key>.files/`) |
| `View`, `Node` | the declarative tree a panel returns (`column`, `row`, `text`, `markdown`, `button`, `input`, `tabs`, `list`, `item`, …); `ws-ui` draws it with the app's own components, so every extension looks like the app |
| `Task`, `TaskIo` | a job with a log, progress, cancel and an optional review step (for example license prompts); shown by the task dialog |
| `Enablement` | which extensions are switched on, in `extensions.json` in the data directory |
| `Registry` | the extensions the app is built with; `planned()` makes a "soon" placeholder |

A panel runs on a background thread, one event at a time; the interface thread only applies the result. A panel never gets a window,
a focus handle or a file: it asks the `Host`.

## Switching on and off

The Extensions view lists **Enabled** and **Available** extensions. Choosing a row opens its page: **Enable** / **Disable**, the status,
when the change applies, and what the extension contributes.

- An extension with a panel (Notes, Issues, Simulator) applies **at once**: its activity-bar button, sidebar and page appear or go.
- An extension that registers things only at startup (commands, menu items, key bindings: **AI Agent**) is marked with `.restart()`.
  Changing it shows a notification and a **Restart** button; the extension keeps its old state until gcode restarts
  (`Enablement::is_active` follows what was running at startup, `restart_due` tells the view that the choice differs).
- **Restart** quits and starts the app again (`profiles::restart`); unsaved text is kept like on quit.

`extensions.json` is `{"enabled": ["notes", "issues"]}`. A folder `extensions/<id>/manifest.json` left by an earlier version is migrated
once (an installed extension that was not disabled becomes enabled) and then removed.

## The extensions

| Crate | What it is | Restart |
| --- | --- | --- |
| `ws-notes` | notes about the open project: a list in the sidebar, an editor in the main area with a Markdown preview and pasted or picked images, saved per project | no |
| `ws-issues` | issues of the open project's repository on GitHub and GitLab, work items on Azure DevOps: list, filter, create, edit (title, text, labels, assignees, milestone), comment, close with a reason, reopen, lock, delete; the work is done by `ws-tracker` | no |
| `ws-simulator` | iOS simulators and Android virtual devices: list, start, delete; the Android SDK setup is a `Task` written in Rust | no |
| `ws-ai-agent` | Codex and Claude sessions, agent worktrees | yes |

Spotify, YouTube Music, Actions and Scanning are announced as `planned` entries and do nothing yet.

### AI Agent

`extensions/ai-agent/src` has the logic without any interface: `agents` (the agent kinds and their tabs), `daemon`, `worktree` (the
records of agent worktrees). The pieces that draw into the workspace window
(the agent pane and the worktree commands) need the private state of the
window, so they stay in `extensions/ai-agent/ui/*.rs` and are compiled into `ws-ui` through `#[path]` modules. Everything they use that is
not window code comes from `ws-ai-agent`. Moving them out completely needs a contribution API in the window; that is the one coupling left.

Until the extension is running, the AI agents button, the menu items, the palette entries and the shortcut do not exist; the commit box
is unchanged: AI commit messages are part of the app (`ws-commitgen`, see [Commit messages](./commit-messages.md)), not of this extension.

## Adding an extension

1. Create `extensions/<id>/` with a `Cargo.toml` (`ws-<id>`, depending on `ws-extensions` only) and `src/lib.rs` with a type that
   implements `Extension`, and a `pub fn extension() -> Arc<dyn Extension>`.
2. Add it to the workspace dependencies in `Cargo.toml` and to `extensions()` in `crates/app/src/lib.rs`.
3. Put its tests in `extensions/<id>/tests/`. A fake `Host` is enough: no window is needed.
4. Add the package to the `cargo clippy` and `cargo test` lists in `.github/workflows/ci.yml` and `release.yml`.

Everything else (the view, the page, the data, the notifications) comes from the contract.

An extension may also use a **logic crate** that knows nothing of the interface when the same work is needed outside the window. `ws-issues` uses `ws-tracker`, which the
command line tool uses too, so the panel and `ws-cli issues` behave the same; the crate reaches a service only through a `Requester`, which the extension implements with
`Host::request`.

## Trust and capabilities

An extension asks the app for what reaches outside its own data through `Host`, and the app answers for the open project with `Host::allows(Capability)`:

| `Capability` | Meaning | Needs a trusted project |
| --- | --- | --- |
| `Network` | a request to the project's repository host with the connected account (`Host::request`) | yes |
| `Process` | starting a process for the project | yes |
| `ProjectFiles` | reading the project's files | yes |
| `OwnData` | the extension's own document and attachments, kept in the app's data folder | no |

In a project that is not trusted (`Trust Project`, see persistence) the app denies the first three: `Host::request` fails with `NOT_TRUSTED` and the
panel shows why, with a button that sends `Effect::AskTrust`, which opens the same trust dialog as scripts and terminals. Trusting or revoking changes the place of the view, so panels read
again at once. Issues is the panel that uses `Network`; Notes only uses `OwnData`; the Simulator starts the user's own emulators and no project code. Account tokens
are not entries of the secrets list, so they are covered by trust itself and not by grants; secrets reach processes only through grants (`ProcessKind`).
