# Updates

```text
 launch ─► ws_updater::check(current)  ──► Release?  ──► notification (once per tag)
                                                  │
                  Settings → General ◄──────────┘
                    "Download & Install"  ► prepare(release, current_app)   verified, staged next to the app
                    "Restart to Update"   ► install()  ► SWAP_SCRIPT
```

## Check

`ws_updater::check` asks the GitHub API for the latest release of the repository in `[workspace.package]`, and
`ws_version::is_newer` decides whether it is newer than the running version (`CARGO_PKG_VERSION`, stamped by the release workflow).

The release's assets must be `gCode-<tag>-macos-arm64.zip` and `SHA256SUMS.txt` **under that repository's own download URLs**, so a tampered
answer cannot point the updater elsewhere.

## Download and verify

Only on request (`SettingsModel::download_update`) is the archive downloaded, next to the running app, and verified:

| Check | Tool |
| --- | --- |
| SHA-256 matches the checksum list | `SHA256SUMS.txt` |
| Only the app inside the archive | member names from `unzip -Z1` (`ws_updater::archive::check_members`): no absolute path, `..` or `\`, nothing outside `gCode.app/` (and the `__MACOSX/` that `ditto --sequesterRsrc` adds), checked before unpacking |
| Only the app after unpacking | the extraction folder holds `gCode.app` alone, and no symbolic link in it leaves the bundle (`check_extracted`) |
| Valid signature | `codesign --verify` |
| Accepted by Gatekeeper | `spctl` |
| Same developer | the Team ID built into the release build (`UPDATE_TEAM_ID`, from the signing secrets), or else that of the installed app; with neither, the update is refused |
| Same app | the same bundle identifier, and the release's version |

## Linux and Windows

These archives carry no system code signature, so trust comes from the publisher: the release holds `SHA256SUMS.txt.sig`, an Ed25519
signature of the checksum list, and release builds carry the public key (`UPDATE_PUBLIC_KEY`). A build without the key does not check for
updates. With the key, `verify_portable` requires the signature, the checksum and an archive that holds only the product's folder. macOS
builds with the key require the signature too.

The install is two renames (`swap`): the running executable becomes `.<name>-previous`, the new one takes its place; if the second
fails the first is undone. The previous executable then runs with `--watch-update` (`run_watcher`): it waits for the app to quit, starts
the new version and watches the launch marker like the macOS installer does; a version that crashes or does not finish starting within a
minute is replaced by a copy of the previous one and remembered in `update-failed`.

**Setting up the key** (once, by the repository owner): run `cargo run -p ws-updater --bin ws-release-sign -- --generate`, store the first value as the
Actions secret `APPLE_UPDATE_SIGNING_KEY` and the second as the Actions variable `UPDATE_PUBLIC_KEY`. Releases made before the key exists
cannot update themselves. Losing the private key means users have to install the next version by hand.

## Restart

Every **Restart to Update** button calls `restart_to_update`. When a terminal of any window is running something that would end,
the front window first names it, and nothing happens without a **Restart**. It then preserves unsaved editor text in every profile
window. When one cannot be preserved (a save is still running, the recovery journal cannot be written) that window says so and
nothing is replaced; the verified update stays ready.

### What survives a restart

| What | After the restart |
| --- | --- |
| Running chat turns | Go on; they are handed over (see [Persistence](./persistence.md)) |
| Commands in terminals held by the [session host](./session-host.md) (macOS) | Go on, and are shown again in a tab of their project |
| Idle shells | Ended; a new one starts when needed |
| Scripts, SSH connections, debuggers, and any program in a terminal the host does not hold | **Ended.** The app asks first |
| Unsaved editor text | Kept by editor recovery, or the restart does not happen |

The host keeps running across the update with the executable it started from, and is replaced the next time the app quits with
nothing left running in it. A newer app has to speak a protocol version the running host also speaks; when it cannot, its new
shells run in the app and the notification says why. The bundled host is signed and notarized with the app.

Reattachment happens while the first window starts, so a version that crashes there is caught by the launch marker below and
replaced by the previous one, which shows the same terminals. A safe start reattaches nothing.

## Install (macOS)

Running turns are handed over first and go on while the app is replaced (see Conversations in [Persistence](./persistence.md)). The
installer tells the app from their relays, which are the same executable, by the app having no arguments.

The app quits and runs `SWAP_SCRIPT`, which waits for the app to exit, swaps `gCode.app` and reopens it,
**restoring the old app if the swap fails**.

## A version that does not start

`SWAP_SCRIPT` (the file `crates/updater/src/swap.sh`, built into the program with `include_str!`) keeps the app it replaces as `.<name>-previous.app` beside the installed app (one copy; the next update replaces it) and then watches
the launch marker of [Safe start](./persistence.md): the new version writes `launching` when it starts and removes it once a window has stayed up.

| What the installer sees | What it does |
| --- | --- |
| the marker appears and goes | the version works; nothing else happens |
| the marker appears, the process is gone | it crashed |
| no marker, or no finish within a minute (`WATCH_STEPS`) | it never started, or hangs |

A crashed, silent or hung version is replaced by the previous app, which is reopened (the marker is removed first, so it does not start in safe mode).
The version is written to `update-failed` in the data directory: the update check skips that release, the next one is offered as usual, and the
first window says once that the version did not start. Until the next release the user keeps working with the previous version.

## Leftovers

The download is staged in a hidden folder beside the app (`.<name>-update-<pid>`), which holds the archive, the new app and, during the swap, the old one.
`SWAP_SCRIPT` removes it once the app is in place, **also after a failed swap** (it stays only when even the restore failed, because the old app is in it).
A download that is never installed (the app quits first, a crash) would leave a full copy of the app per attempt, so every update check and every
download first runs `ws_updater::remove_stale_staging`: a folder goes when its process is gone and it has been untouched for an hour (`STALE_AFTER`).

## Rules

- All of it runs on background threads; progress reaches the model through a channel.
- Development builds (`debug_assertions`) never check or install.
- The first window checks at launch unless `check_updates` is off in `preferences.json`, and announces an available release once.
- The update state lives in the shared settings model (`UpdateState`, `AppUpdate`).

## Debug simulation

Run `bun run simulator` to open the normal workspace with a **Simulation** label in the title band.
Click the label to open the simulation panel. Its categorized switches preview uncommitted changes, outgoing commits, and terminal activity on the active project tab without changing the project.
It uses a temporary profile and sample project. The sidebar badge follows the usual download and
verification states using the fixture in `crates/simulations`. Clicking the checkmark completes the
simulated installation in the same window. Use **Check for Updates…** to replay the scenario.
The simulated update uses an in-memory timer and never fetches or installs an archive.

## Release workflow

A release goes first: its **Free runners** job (`release.sh priority`) cancels the queued and running **CI** and
**Quality** runs of other commits, pull requests included. A cancelled run can be started again by hand.

The repository releases three products on their own, each with its own tags and versions, which start at 0.1.0. Each has its own
workflow (`release-desktop.yml`, `release-ios.yml`, `release-chrome.yml`), so a run's graph shows the jobs of one product only.
By hand, start **Release** (`release.yml`): **Run workflow** asks which one and starts that product's workflow, where the run is
followed. The preparation they share is in `.github/actions/prepare-release`.

| Product | Choice | Tag | Delivered as |
| --- | --- | --- | --- |
| Desktop app | `desktop` | `desktop-v0.1.0` | the release marked *latest* |
| iOS app | `ios` | `ios-v0.1.0` | TestFlight; the GitHub release holds the notes |
| Chrome extension | `chrome` | `chrome-v0.1.0` | a zip of the extension |

`bash scripts/release/release.sh [desktop|ios|chrome]` requests one (desktop when none is named). A product's version and notes come
from the commits that touched it since its last tag: the iOS app and the extension their own folders (the iOS app also
`product.toml` and the icon), the desktop app everything else. Only a desktop release may be *latest*, which is what the updater
reads. The updater accepts `desktop-v` tags only, so a copy from the older shared `v*` releases has to be replaced by hand once.

A release tests the commit it releases itself. It does not ask how the **CI**, **Security** or **Mobile** runs of a push ended, so a red
run on the default branch does not block it. A desktop release runs the **Tests** matrix, an iOS release runs `mobile.yml` and uploads
to TestFlight only if it passes. The Chrome extension has no tests. No release runs the dependency and secret scans of **Security**.

The rest of this section describes a desktop release. It is started by hand from the default branch. **Prepare** chooses the version and writes the notes. The **Tests** matrix (*macOS*: the full workspace,
interface included; *Linux* and *Windows*: the parts that differ between systems; *core*) and the **Build** matrix run beside and
after it; publication waits for all of them. **CI** runs on Linux only and compiles the interface without running its tests. **Verify and publish** compares every archive with the checksum its build recorded, writes `SHA256SUMS.txt` and a
CycloneDX SBOM, signs build provenance for all of them and publishes. The assets are `<name>-desktop-v<version>-macos-arm64.zip` (signed and notarized),
`-linux-x86_64.tar.gz`, `-linux-aarch64.tar.gz` and `-windows-x86_64.zip` (unsigned), `-sbom.cdx.json` and `SHA256SUMS.txt`.

Check where a download came from with `gh attestation verify <file> --repo <owner>/<repository>`.

### Warnings become issues

After a successful publication the **Report warnings** job (`scripts/release/report-warnings.sh`) reads the logs of the run and opens one
issue, labelled `log`, for every distinct warning, listing the jobs that showed it. A warning with an open issue, or one closed as *not
planned*, is not opened again. An open one is closed as completed when a later run no longer prints its warning and every job the issue
lists succeeded there. A run opens at most 20 issues, and a failure of this job does not fail the release. By hand:
`bash scripts/release/report-warnings.sh [--dry-run] <run-id>`.

### Jobs that get no runner

Hosted macOS runners are short at times. `retry.yml` handles this for **CI** and the three products' release workflows in two ways:

- **Watch** (`release.sh watch`) follows each run from its start. When a job has waited more than six minutes for a runner, it cancels the
  run and starts the unfinished jobs again, at most ten times; jobs that passed are kept. The limit is six minutes, not five, because
  GitHub hands out late runners just after five. It does not cancel while another job of the run is running, after a job really failed, or
  while a newer run waits for the same branch.
- **Run again what got no runner** (`release.sh retry`) covers the rest: after about a quarter of an hour GitHub itself cancels the job
  and says *not acquired by Runner*. Such jobs are run again, at most three times; anything that really failed is left alone.

A run cancelled by hand stays cancelled. Only the releases ask for macOS runners: the desktop one for its tests and its build, the iOS one for TestFlight.

### Build caches

A release build takes a few minutes with its Rust cache and about a quarter of an hour without. GitHub keeps 10 GB of cache per
repository and drops the least recently used entries beyond that, and entries unused for seven days. So only **CI**, the release
builds and the release's macOS and Windows tests keep a cache; **Quality** compiles from scratch, so it does not run per change, only
weekly and by hand. A cache is written once under its key and never updated, so the test caches are saved only after everything has
compiled: a cancelled run would otherwise leave a partial one that every later release starts from.

### Failures and retries

Publication creates a draft, uploads to it, pushes the tag, then publishes. Run the failed job again: a draft is replaced, a tag on the
right commit is kept, and a tag pushed by an attempt that could not publish is removed. If a runner dies between the tag and the last step,
rerun the **Verify and publish** job of that run; a new release request would count the tag as released.

### Channels (not built yet)

Only a **stable** channel exists: tags `vX.Y.Z`, which the updater accepts and nothing else. If more are added:

| Channel | Version | Published as | Who gets it |
| --- | --- | --- | --- |
| stable | `X.Y.Z` | a release marked latest | everyone |
| beta | `X.Y.Z-beta.N` | a prerelease | users who choose beta in Settings; they also get newer stable releases |
| nightly | `X.Y.Z-nightly.YYYYMMDD` | one moving prerelease | users who choose nightly |

A channel never installs a lower version; going back to stable waits for the next stable release. `ws_version::is_newer` and
`parse_release` accept only plain versions today and both need work before a second channel.
