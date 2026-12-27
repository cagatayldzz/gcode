# Chrome extension

Lets the desktop app's assistants read tabs of the user's own Chrome, in as many profiles as it is installed in. It is read only: the
assistant cannot click, type or navigate.

## Install

1. Build or update the desktop app, so that it includes the Chrome host.
2. Register the host: `bash scripts/dev/chrome-host.sh` (or give the path of another build's executable). `--remove` undoes it.
3. In each Chrome profile open `chrome://extensions`, turn on Developer mode, choose **Load unpacked** and pick this folder.
4. Click the extension's button and give the profile a name.
5. Start a new conversation (or restart its assistant) so that it is given the `app_chrome` tools.

## Release

The **Release** workflow with `chrome` chosen (`bun run release chrome`) stamps the version into `manifest.json` and attaches a zip of this
folder to a `chrome-v*` GitHub release. Nothing is sent to the Chrome Web Store.

## Use

Open a page, click the extension's button and choose **Share this tab**. Chrome ends the access when the tab closes or moves to
another site; share it again then.

## How it works

```text
assistant ── MCP ──► app executable `--chrome-tools <data>/chrome`
                          │ one socket per connected profile (mode 0600)
                          ▼
                     app executable started by Chrome (native messaging) ── stdio ──► this extension
```

No network port is opened. Chrome starts the host only for this extension's id (fixed by `key` in `manifest.json`). The desktop app
does not have to hold the tabs, and gives assistants the tools only after the host was registered. Page text is untrusted input to
the assistant: share only pages whose content you accept it reading.
