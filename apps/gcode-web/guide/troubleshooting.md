# Troubleshooting

## The app does not start, or crashes while starting

After a launch that did not finish, the next start is a **safe start**: no project is opened and a notification says so. Pick a project
to continue. You can also ask for it with the `--safe-mode` argument or the `GCODE_SAFE_MODE` environment variable.

A crash writes a report to the `logs/` folder of the data folder:

```sh
open "$HOME/Library/Application Support/gCode/logs"
```

The report stays on your computer. Read it before you share it: it can contain project names and file paths.

## Finding a message that has gone

Run **Show Notifications** in the command palette (`⇧⌘P`) for the recent failures.

## A project cannot run scripts, language servers or assistants

The project is not trusted. Run **Trust This Project** in the command palette, or check **Settings → Trust**. Trust only code you
would run yourself.

## An assistant does not start or seems stuck

- **Not found:** the program must be installed and on your `PATH`; otherwise use **Set command…** in **Settings → Agents**.
- **Sign in:** use **Settings → Agent accounts**.
- **A turn prints nothing for five minutes:** a card names the running step; choose **Keep waiting** or **Stop and continue**.
- **A tool server is missing:** allow it in [Project settings](./assistants.md#tool-servers-and-instructions).

## No diagnostics or completion

Language servers are off until you turn them on in **Settings → Language servers**, and run only in projects you approve. Only
TypeScript is bundled, on macOS; install the others yourself.

## Git cannot push, pull or open a pull request

- A warning by your profile's mark means an account lost a permission: open **Settings → Git accounts**, fix the token and press
  **Check again**, or **Reconnect**. See [Accounts](./accounts.md#when-a-token-is-refused).
- SSH remotes use your own keys, not the account's token.
- After a conflict, use **Resolve** or **Abort** in the Git panel.

## Something ended after an update

Terminals come back with new shells; programs that ran in them are not restarted. If a new version does not start, the previous one is
put back ([Updates](../../../docs/updates.md#a-version-that-does-not-start)).

## Devices and browser

- Touch does nothing on an iOS simulator: press **Set up** on the device screen to install AXe.
- Rotate does nothing: allow gCode under **System Settings → Privacy & Security → Accessibility**.
- A browser screenshot fails: allow screen recording for gCode in the same place.

## Linux and Windows

Saving a token or secret needs a running, unlocked credential store. See [platform support](./platforms.md) for the other limits.

## Report a problem

**Send Feedback…** (application menu, command palette or **Settings → About**) opens a new issue. Report security problems privately,
as described in the [security policy](https://github.com/cagatayldzz/gcode/security/policy).
