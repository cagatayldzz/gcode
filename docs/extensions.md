# Extensions

```text
 Extensions view ─► ws_extensions::fetch_index()   extensions/index.json (this repository, main branch)
   "Install"     ─► ws_extensions::install(&Available)   download manifest ► SHA-256 ► id ► <data dir>/extensions/<id>/manifest.json
   "Uninstall"   ─► ws_extensions::uninstall(id)         remove the folder
```

An **extension** is optional: nothing is installed on a fresh start. **Notes** is an extension with its own script too: plain notes about the open project, a list in the sidebar and an editor in the main area, kept per project with the `storage` permission. **Issues** is an extension with its own script: it lists the issues of the
open project's repository on GitHub, and opens, closes and reopens them (see [The script](#the-script)). The first extension is **AI Agent** (Codex and Claude sessions in their own
view). Until it is installed, the AI agents activity button is hidden, and the AI commands (menu, palette, shortcut) open the Extensions
view with a note instead of starting a session.

**AI Agent** also switches on the AI commit messages: the generate button and the settings button of the commit box. Until it is installed the
commit box is only its two text fields, and generating a message says to install the extension. The model and the instructions stay in the
commit settings, which open from the right-click menu of the generate button (**Settings**, **Disable**, **Remove**; the last two ask first).

The Extensions view lists each extension as one compact row (icon, name, a line about it, publisher and version, and a mark for disabled,
update or soon). Choosing a row shows the extension's page in the main area (`ExtensionPage`): the larger header with **Install**, **Update**,
**Enable** / **Disable** and **Uninstall**, what it is and contributes, and a table of its identifier, version, publisher and status.

An installed extension can be **disabled**: an empty `disabled` file in its folder (`set_enabled`). It stays installed and does nothing; the Extensions
view shows it as disabled with an **Enable** button, and installing or updating it switches it on again.

## What a package is

Each extension owns its implementation under `extensions/<id>/`. Its marketplace package consists of `manifest.json` and the
downloadable files listed there, such as a Rhai script. The desktop app verifies those files before running the script in a sandbox.

A first-party extension can also ship trusted native source under its own directory. The desktop build compiles those companions
from the repository. Marketplace installation does not download or load native code. For scripted companions, the shared registry
matches the installed package ID and the required permission before registering fixed native functions and view hooks.
`crates/extensions` implements manifests, installation and the Rhai sandbox. The UI owns shared rendering, window lifecycle and
confirmation. Native companions own the commands, labels, and screens specific to their extension.

```json
{
  "id": "issues", "name": "Issues", "version": "0.1.0", "publisher": "gcode",
  "main": "main.rhai",
  "files": [{ "path": "main.rhai", "sha256": "…" }],
  "permissions": ["repository"],
  "contributes": { "activity_bar": [{ "id": "issues", "title": "Issues", "icon": "icons/circle-dot.svg" }] }
}
```

| Part | What it is |
| --- | --- |
| `files` | every file of the package with its SHA-256; installing downloads each and refuses a mismatch, and the script is checked again each time it is loaded |
| `permissions` | what the script may call. Only the functions a permission names exist for it (`repository`: the open project's repository and requests to it; `storage`: a saved document per project) |
| `contributes` | where the extension shows in the interface. Today: `activity_bar` (a button, its sidebar view and its page in the main area), and for AI Agent `agents` |

**AI Agent** uses a manifest without a script. Its native source and commit-generation library are in `extensions/ai-agent/`.
The manifest enables known agents through `contributes.agents`. The companion fixes each agent's executable and arguments.

## The script

A script is [Rhai](https://rhai.rs), run by `ws_extensions::Script`. It has **no files, no network, no processes and no access to the
interface**; `eval` is off and one call stops after a bounded number of operations. It is a state machine of two functions, and the app keeps
the state:

```text
 event (shown, clicked, typed) ─► update(state, event) ─► new state ─► view(state) ─► elements ─► the app draws them
                                   runs on a background thread, one event at a time
```

`view` returns `#{ sidebar: element, page: element | () }`; the sidebar fills the sidebar and the page the main area. An element is a map with a
`kind` (`column`, `row`, `text`, `badge`, `heading`, `button`, `input`, `tabs`, `list`, `item`, `spinner`, `empty`, `scroll`, `divider`; see
`crates/extensions/src/view.rs`), drawn with the app's own components, so every extension looks like the app and none can draw outside the
places it was given. Events are `init` (the view is shown, or another repository is open), `click`, `select`, `tab` and `input`, each with the
`values` of the text fields.

An `input` with `lines` above 1 is a text area; `live` sends its text at every change, and `fill` makes it take the height left in its column.

A state with a number in `badge` puts that number in a blue pill on the extension's button in the activity bar (nothing when it is 0).

| Function the script can call | Needs | What it does |
| --- | --- | --- |
| `repository()` | `repository` | the open project's repository: `provider`, `owner`, `name`, `url`, `path` (what its API paths start with), or `()` when no connected account serves it |
| `request(method, path[, body])` | `repository` | a request to **that repository** on its service (`ws_hosting::repository_request`): the path must continue `repository().path`, and the account's token is added by the app, never shown to the script |
| `simulator_devices()`, `open_simulator(id)` | `simulator` | list available iOS devices and open a selected available device in Apple Simulator on macOS; the host chooses the commands and checks the identifier |
| `android_devices()`, `open_android_emulator(name)` | `simulator` | list configured Android virtual devices and start a selected device using the Android SDK emulator; the host verifies the device name |
| `setup_android_emulator()` | `simulator` | open the Simulator companion’s macOS setup dialog for the download and license review |
| `notify(text)`, `open_url(https_url)`, `open_accounts()` | none | done by the app after the call ends (`open_accounts` shows Settings → Accounts) |
| `ago(timestamp)` | none | "5m ago" for a service's timestamp |
| `now()`, `age(seconds)` | none | the time as seconds since 1970, and "5m ago" for such a time (a script has no clock of its own) |
| `load_data()`, `save_data(value)` | `storage` | the one document the script keeps for the open project (`()` when nothing was saved); the app writes it whole to `<profile folder>/extension-data/<extension id>/<hash of the project path>.json`, at most 4 MiB, and the script never sees the path |

The **Simulator** extension groups iOS and Android devices separately. Android discovery checks `ANDROID_HOME`, `ANDROID_SDK_ROOT`, the platform's default SDK directory, and `PATH`; an unavailable SDK does not hide the other platform's devices.
On macOS, **Set up Android Emulator** writes `simulator/android-setup.command` in the app data directory and opens a setup dialog that presents download progress and license choices. The interactive script installs an isolated JDK if needed, verifies downloads, installs SDK packages after the user reviews and approves the outstanding licenses together, and creates an Android API 35 device with a Pixel 7 hardware profile if it does not already exist. Verified archives in `simulator/downloads/` are reused. The Simulator panel refreshes when the installer exits.

## Switching off

The views are made from what is installed **and switched on** (`Workspace::reconcile_extension_views`, run when the installed set changes in any
window). Disabling or removing an extension drops its views, so its button leaves the activity row and the **Activity bar** page of Settings,
its sidebar and page go, and a view that was open falls back to the Explorer. Nothing of it is drawn or run any more.

## The registry

The registry is this repository: [`extensions/`](https://github.com/cagatayldzz/gcode/tree/main/extensions). `index.json` lists each
extension with its manifest's path and the **SHA-256 of the manifest**. The app reads both from `raw.githubusercontent.com` under this
repository's `extensions/` folder only (`parse_index` drops an entry whose id, path or hash is not plain, so a tampered index cannot point the
app at another place).

| Check on install | Where |
| --- | --- |
| the manifest's SHA-256 is the one in the index | `install_from` |
| the manifest's `id` is the one that was asked for | `install_from` |
| every file's SHA-256 is the one the manifest lists, and the folder is written as a whole | `install_from` |
| the id is a plain folder name | `parse_manifest`, `uninstall_in` |

A test (`the_published_index_matches_the_manifests_in_the_repository`) reads `extensions/` and installs every listed extension, files included,
into a scratch folder, so changing a file without updating its hash fails CI.

**To publish a change:** edit the package, raise `version` in the manifest and in `index.json`, update the SHA-256 of every changed file in the
manifest's `files`, then the SHA-256 of the manifest in `index.json` (`shasum -a 256`). The Extensions view then offers **Update** for installed
copies whose version differs.

## Drafts

An index entry with `"status": "draft"` (and no `package` or `sha256`) is only a sketch: the Marketplace lists it with **Coming soon** and
`install` refuses it. Spotify, YouTube Music, Actions and Scanning (code analysis, dependency updates, security alerts) are drafts. To make one real, add its `<id>/manifest.json`, replace `status` with `package` and `sha256`,
and build the feature in the app that the manifest switches on.

## In the interface

`ExtensionsPanel` (`extensions.rs`) is the sidebar view behind the Extensions button at the end of the left rail's activity column: a search field, **Installed**,
and **Marketplace** (what the index has that is not installed). The index is read when the view is first shown and on **Refresh**. What is
installed is read from the data folder at start and kept in one global shared by every window, so installing in one window shows in all.
Installing and removing run on background threads; a failure is shown as a notification.

## Rules

- No network on start: the marketplace is read only when the Extensions view is shown.
- Development and release builds behave the same; there is no default extension.
- `ws-extensions` never depends on the interface.
