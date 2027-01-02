# Distribution and launch

Releases are GitHub releases ([Releases & CI](../apps/gcode-web/development/releases.md)). This page covers the other ways in,
how users report problems, what the project measures, and the checklist before announcing the app.

## Package manager channels

| Platform | Channel | Manifest | State |
| --- | --- | --- | --- |
| macOS | Homebrew cask, from a tap of the project | `homebrew/<slug>.rb` | generated, not published |
| Windows | winget (portable package in a zip) | `winget/*.yaml` | generated, not submitted |
| Linux | Arch User Repository, `-bin` package | `aur/PKGBUILD` | generated, not submitted |

After a release, the owner writes the manifests from its checksum list:

```sh
gh release download <tag> --pattern SHA256SUMS.txt
gh attestation verify SHA256SUMS.txt --repo <owner>/<repository>
bash scripts/release/channels.sh <tag> SHA256SUMS.txt dist/channels
```

The templates are in `scripts/release/channels/`. None of the manifests has been installed or validated by its package manager
yet, and publishing each needs the owner's account: a `homebrew-tap` repository, a pull request to `microsoft/winget-pkgs` and
an AUR account. Before the first submission, check them with `brew audit --cask`, `winget validate` and `makepkg`; the library
list of the PKGBUILD in particular is an assumption until `namcap` has seen the package.

Updating:

- **Homebrew:** the cask says `auto_updates`, so the app updates itself and `brew upgrade` leaves it alone unless asked.
- **winget:** `winget upgrade` installs a new manifest version. The app's own update also works in a portable install, after
  which winget still shows the older version.
- **Windows portable archive:** its `data` folder holds the app's data, so deleting or replacing the product folder removes it.
  Before submitting the winget manifest, check that `winget upgrade` and `winget uninstall` keep that folder.
- **AUR:** the executable is owned by root, so the in-app update cannot replace it; update with the package manager.

Debian, RPM and Flatpak packages are not made: the Linux desktop has no validated support baseline yet
([Platform support](../apps/gcode-web/guide/platforms.md)).

## Feedback

**Send Feedback…** (the application menu, the command palette and Settings → General) opens a new issue of the repository in the
browser, filled in with the app's version, the operating system and the processor architecture, and a note that the issue is
public. The app sends nothing itself: the user sees the text and decides whether to submit it. Submitting needs a GitHub
account. Vulnerabilities go to private reporting instead ([Security policy](../SECURITY.md)).

## Metrics

**Decision: no telemetry.** The app collects and sends no usage data, and no crash report leaves the machine. Download counts
of release assets, which GitHub keeps anyway, and reported issues are what the project learns from.

Adding any metric later needs all of: off until the user switches it on, a page that lists every field sent, no paths, names,
code or identifiers of the machine or account, a way to see what would be sent, and an update of this decision.

## Launch checklist

- [ ] CI and Security pass on the commit; the release workflow publishes every platform
- [ ] `UPDATE_PUBLIC_KEY` and the signing key are set, and an update from the previous release installs on macOS
- [ ] The macOS archive opens on a clean Mac without a Gatekeeper warning
- [ ] The Linux and Windows archives start on a clean machine of the supported baseline
- [ ] README, the website, the user guide and the platform table describe the released version
- [ ] Screenshots show the demo project only
- [ ] `SECURITY.md` private vulnerability reporting is enabled on the repository
- [ ] Issue templates work, and **Send Feedback…** opens a filled-in issue from a release build
- [ ] Package manifests are generated, validated by their tools and submitted
- [ ] Release notes and the announcement are written; someone watches the issues for the first days
