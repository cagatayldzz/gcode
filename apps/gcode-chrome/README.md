# Chrome extension

Lets the desktop app's assistants work in the user's own Chrome, in as many profiles as it is installed in: they open tabs, read
them, click, type and take screenshots through Chrome's debugger.

## Install

1. Build or update the desktop app, so that it includes the Chrome host.
2. Register the host: `bash scripts/dev/chrome-host.sh` (or give the path of another build's executable). `--remove` undoes it.
3. In each Chrome profile open `chrome://extensions`, turn on Developer mode, choose **Load unpacked** and pick this folder.
4. Click the extension's button and give the profile a name.
5. Start a new conversation (or restart its assistant) so that it is given the `app_chrome` tools.

## Release

The **Release Chrome** workflow (`bun run release chrome`) stamps the version into `manifest.json` and attaches a zip of this
folder to a `chrome-v*` GitHub release. Nothing is sent to the Chrome Web Store.

## Use

Ask the assistant to open a page; if Chrome is not running, it is opened. While the host is registered, assistants are given
these tools instead of the app's built-in browser. Its tabs are in a tab group of their own, and it can list and use the tabs of that group only. To
hand it a tab of yours, click the extension's button and choose **Give the assistant this tab**, or drag the tab into the group.

While it works with a tab, Chrome shows a bar saying that the extension is debugging the browser. To take a tab back, drag it out of
the group or use the button; **Cancel** on the bar, or **Take all tabs back**, ends everything. Chrome's own pages
(`chrome://…`) and the Web Store refuse the debugger.

The tools are `open`, `tabs`, `snapshot`, `read`, `links`, `click`, `type`, `press`, `scroll`, `history`, `wait`, `evaluate` and
`screenshot`.

After updating the extension's files, press its reload button on `chrome://extensions`, and use a build of the app that is at least
as new.

## How it works

```text
assistant ── MCP ──► app executable `--chrome-tools <data>/chrome`
                          │ one socket per connected profile (mode 0600)
                          ▼
                     app executable started by Chrome (native messaging) ── stdio ──► this extension
```

No network port is opened, and Chrome needs no debugging port or separate profile: the extension uses `chrome.debugger`. Chrome
starts the host only for this extension's id (fixed by `key` in `manifest.json`). The desktop app does not have to hold the tabs,
and gives assistants the tools only after the host was registered.

In its tabs the assistant acts with your sign-ins. Page text is untrusted input to it, and a page can try to talk it into acting:
hand over only tabs you accept that for, and keep an eye on what it does on sites that matter. Any program running as your user can
reach the host's socket while Chrome is open.

| File | Holds |
| --- | --- |
| `background.js` | the connection to the host and the popup's requests |
| `tools.js` | what each tool does |
| `tabs.js` | the tab groups that say which tabs are the assistant's |
| `debug.js` | the debugger connection, dialogs and scripts |
| `page.js` | the part that runs inside a page |
| `keys.js` | key names to debugger events |
