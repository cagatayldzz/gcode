# Updates

```text
 launch ─► ws_updater::check(current)  ──► Release?  ──► notification (once per tag)
                                                  │
                  Settings → About   ◄──────────┘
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
| Same developer | the same Team ID as the installed app |
| Same app | the same bundle identifier, and the release's version |

## Install

**Restart to Update** (`restart_to_update`) quits and runs `SWAP_SCRIPT`, which waits for the app to exit, swaps `gCode.app` and reopens it,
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
- Only Apple Silicon updates itself; the Linux and Windows archives in each release are installed by hand; the update state lives in the shared settings model (`UpdateState`, `AppUpdate`).

## Debug simulation

Run `bun run simulator` to open the normal workspace with a **Simulation** label in the title band.
Click the label to open the simulation panel. Its categorized switches preview uncommitted changes, outgoing commits, and terminal activity on the active project tab without changing the project.
It uses a temporary profile and sample project. The sidebar badge follows the usual download and
verification states using the fixture in `crates/simulations`. Clicking the checkmark completes the
simulated installation in the same window. Use **Check for Updates…** to replay the scenario.
The simulated update uses an in-memory timer and never fetches or installs an archive.

## Release workflow

`release.yml` runs **Tests** on Linux (the release scripts' tests, formatting, and lint and tests of the core packages; the interface crates and the headless window test run on macOS in `ci.yml` for every push, so a release does not wait for a second macOS runner), then **Prepare** (secret checks, version, notes). Once preparation succeeds,
the **Build** matrix packages every platform. **Verify and publish** checks the packages, generates the checksum manifest,
and publishes the GitHub release in the same job so the downloaded packages can be reused. The assets are
`<name>-<tag>-macos-arm64.zip` (signed and notarized), `-linux-x86_64.tar.gz`, `-linux-aarch64.tar.gz` and `-windows-x86_64.zip`
(unsigned), plus `SHA256SUMS.txt`. GitHub also includes source archives.
