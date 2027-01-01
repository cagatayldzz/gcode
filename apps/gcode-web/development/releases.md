# Releases & CI

## Releasing

The desktop app, the iOS app and the Chrome extension are released on their own, by the **Release Desktop**, **Release iOS** and
**Release Chrome** workflows: open one under **Actions** and choose **Run workflow**. `bun run release`, `bun run release ios` and
`bun run release chrome` request the same for the **pushed default branch**.

Each product has its own tags (`desktop-v*`, `ios-v*`, `chrome-v*`) and starts at 0.1.0. After that the version comes from the
Conventional Commits that touched the product since its latest tag:

| Commit | Bump |
| --- | --- |
| `feat!:` / `BREAKING CHANGE:` | **major** |
| `feat:` | **minor** |
| everything else | **patch** |

When no commit touched the product since its latest tag, the workflow succeeds with a notice and skips building and publishing.
Tests that run beside the preparation still run.

```text
 a desktop release
   1 Tests      scripts, formatting, Clippy, and workspace tests
   2 Prepare    check signing secrets · choose and stamp the version in CI · write release notes
   3 Build      macOS arm64, Linux x86_64 and aarch64, and Windows x86_64
                · sign and notarize the macOS application
   4 Verify     check the expected archives and verify SHA256SUMS.txt
   5 Publish    checksums verified · draft GitHub release · published as latest
```

The version in the repository is **stamped only in CI**; the tag is the source of truth.

Required Actions secrets:

| Secret | For |
| --- | --- |
| `APPLE_CERTIFICATE_BASE64` | the Developer ID certificate |
| `APPLE_CERTIFICATE_PASSWORD` | its password |
| `APPLE_ID` | notarization |
| `APPLE_TEAM_ID` | signing and the updater's same-developer check |
| `APPLE_APP_SPECIFIC_PASSWORD` | notarization |

`APPLE_UPDATE_SIGNING_KEY` (secret) and `UPDATE_PUBLIC_KEY` (variable) are optional. With them the checksum list is signed and the Linux and
Windows builds update themselves; `cargo run -p ws-updater --bin ws-release-sign -- --generate` prints a new pair.

A release is only made from a commit whose **CI** and **Security** runs succeeded. Its assets are the four platform archives,
`SHA256SUMS.txt`, its signature (with a key) and a CycloneDX SBOM, all with signed build provenance (see
[Updates](../../../docs/updates.md)). The GitHub release is a draft until every file is uploaded, so running a failed publish job again is
safe, and a published release is never replaced.

## Release channels

Only **stable** releases are made today. This is the design that beta and nightly builds follow when they are added.

| Channel | Tag | GitHub release | Made from | Offered to |
| --- | --- | --- | --- | --- |
| stable | `desktop-v1.4.0` | latest | a chosen commit, by hand | everyone (the default) |
| beta | `desktop-v1.5.0-beta.2` | pre-release | the next stable version's commits, by hand | users who chose beta |
| nightly | `desktop-v1.5.0-nightly.20270105` | pre-release | the default branch, daily, when it changed | users who chose nightly |

Version policy:

- Versions follow [Semantic Versioning](https://semver.org). The version of a pre-release is the stable version it leads to, computed from
  Conventional Commits as above, plus `-beta.N` (counted from 1 for that version) or `-nightly.YYYYMMDD` (UTC).
- Precedence is SemVer's: `1.5.0-beta.2` < `1.5.0-nightly.…` < `1.5.0`, and every `1.5.0` pre-release is newer than `1.4.0`.
- The next stable version is computed from the last **stable** tag; pre-release tags never move it.
- A channel also offers everything more stable than itself: beta users get a stable release when it is the newest.
- The app never downgrades. Someone who goes back to stable keeps their build until a newer stable release exists.

Every channel passes the same gate, signing, notarization and checksum steps; a channel never weakens verification. Implementing it needs:

1. `release.sh` to accept a channel and write the suffix, keeping `stable_tags` as it is, and to publish pre-releases with `--prerelease`
   instead of `--latest`.
2. `ws_version::is_newer` to compare the suffix (today it ignores it).
3. The updater to keep asking `releases/latest` for stable, which leaves pre-releases out by itself, and to read the release list for the
   other channels.
4. A channel setting under Settings → About.

## Continuous integration

Checks are grouped by workflow, so a check reads as `category / job`:

| Workflow | Jobs | Runs |
| --- | --- | --- |
| **CI** (`ci.yml`) | *Lint*: release automation tests, formatting and Clippy. *Test*: core tests on Linux. *Interface*: the full workspace on macOS | every push to `main` and pull request |
| **Security** (`security.yml`) | *Dependencies*, *Secrets* | the same, weekly and by hand |
| **Website** (`docs.yml`) | *Build*, *Publish* | a push to `main` that changes the site, and by hand |
| **Quality** (`quality.yml`) | *Coverage*, *Fuzz* | weekly and by hand |

The release workflow also tests macOS (the full workspace), Linux, Windows and the core packages in one **Tests** matrix.

## Documentation site

The landing page and documentation use [Docusaurus](https://docusaurus.io) in `apps/gcode-web/`. Architecture documentation is maintained in the repository under `docs/`.

```sh
bun install
bun run docs:dev        # edit locally with hot reload
bun run docs:build      # static site in apps/gcode-web/dist/
bun run docs:preview    # serve that build
```

For GitHub Pages set **Settings → Pages → Build and deployment → Source** to **GitHub Actions**. The **Website** workflow
(`.github/workflows/docs.yml`) builds and publishes the site when site sources change on `main`, and can be run by hand from **Actions**. The base
path comes from `DOCS_BASE` (default `/`; the workflow passes the repository's Pages path).

## Screenshots

The site has no screenshots of the current window yet; the diagrams in `apps/gcode-web/static/images/` are drawings. A screenshot has to show a
**staged demo project** ("atlas"), so that no real name, machine name, path or terminal history appears. To take one:

1. Make a scratch home with a few small Git repositories (one with uncommitted changes) in `~/Developer`.
2. Put a `.zshrc` in a scratch `ZDOTDIR` that clears the screen and sets a plain prompt such as `atlas main $ `, and a `projects.json` and a
   `preferences.json` (`{"theme":"dark"}` or `"light"`) in a scratch `GCODE_DATA_DIR`.
3. Run `HOME=<scratch home> ZDOTDIR=<scratch zsh> GCODE_DATA_DIR=<scratch data> ./target/debug/ws-desktop`, size the window to about 1040×660, open
   the file or diff to show, then capture only the window without its shadow (`screencapture -o -l <window id>`).

**Check every image for names, paths and dates before committing it.**

## Visual inspection with a computer-use agent

Only when explicitly requested: run `bun run dev` with a scratch `GCODE_DATA_DIR`, select the development app by bundle ID
`com.cagatayldzz.gcode.dev`, inspect its accessibility tree and take a fresh window screenshot. Prefer accessible controls; use coordinates
from the current screenshot when a control is not exposed. After each action, inspect the new state before continuing. The operating system
may require Screen Recording and Accessibility permissions for the host.

For precise color or coordinate inspection of a saved PNG:

```sh
cargo run -p ws-visual-check -- /tmp/window.png 200 100 800 600
```

It prints the image size, the RGBA value at image pixel `(200, 100)`, and that pixel's center in an 800 × 600 logical-point window. It assumes
the PNG contains exactly the window, without shadow or cropping, and returns coordinates **relative to the window** — add the window's screen
origin when a tool expects screen coordinates. The tool does not capture the screen or send input. Screenshots can contain private paths or
terminal history: keep them in a scratch location and never commit them.

Download the archive for your platform from the release's Assets. On macOS, extract the archive and move the application
into Applications. Existing installations can use the in-app updater.
