# Chrome extension

Lets the desktop app's assistants work in the user's own Chrome, in as many profiles as it is installed in: they open tabs, read
them, click, type and take screenshots through Chrome's debugger.

## Install

1. Install the desktop app and start it once. A release in an application bundle registers itself as the extension's host at
   every start, when Chrome is installed.
2. In each Chrome profile open `chrome://extensions`, turn on Developer mode, choose **Load unpacked** and pick this folder.

That is all: the extension connects by itself, within half a minute if Chrome was already open. Its button shows the state and
lets you name the profile. Start a new conversation (or restart its assistant) so that it is given the `app_chrome` tools.

A development build does not register itself; use `bash scripts/dev/chrome-host.sh [executable]`. `--remove` takes the
registration and the remembered connection away (an installed release registers again at its next start).

## Release

The **Release Chrome** workflow (`bun run release chrome`) stamps the version into `manifest.json` and attaches a zip of this
folder to a `chrome-v*` GitHub release. Nothing is sent to the Chrome Web Store.

## Use

Ask the assistant to open a page; if Chrome is not running, it is opened. Once the extension has connected, assistants are given
these tools instead of the app's built-in browser. It opens its tabs in a window of its own, which it does not focus, in a tab
group of their own, and it can list and use the tabs of its groups only. To hand it a tab of yours, drag the tab into the group.
`open` also takes a tab of yours into the group, without asking, when you have one on the site of the address and the assistant
has none there. It is loaded again only when it is at another address of that site. Pinned tabs, tabs in your own groups and tabs
you took back are left alone. Otherwise `open` uses a tab the assistant already has and makes one only when it has none, also
when it names a tab that you have closed; the other tools say that such a tab is gone. It keeps its tabs when the extension is reloaded, but not when Chrome is restarted.

It never focuses a window, and switches tabs only in a window that holds nothing but its own tabs. Once a tab of yours is in that
window, or its group is in yours, the window counts as yours and the next new tab opens in another one. A tab in your window is
never brought to the front: the assistant can read it, navigate it and run scripts in it, but it can click, type and take a
screenshot there only while you are showing it. Chrome may also stop drawing a window that is minimized or completely covered;
if a command then goes unanswered, the assistant is told so.

While it works with a tab, Chrome shows a bar saying that the extension is debugging the browser. The app hides it when it is the
one that starts Chrome, with `--silent-debugger-extension-api`; this hides the bar for every extension that uses the debugger. A
Chrome you started yourself shows it unless it was given the same switch. To take a tab back, drag it out of the group;
**Cancel** on the bar, when shown, ends everything. Chrome's own pages
(`chrome://…`) and the Web Store refuse the debugger.

The tools are `open`, `tabs`, `snapshot`, `read`, `links`, `click`, `type`, `fill`, `press`, `scroll`, `history`, `wait`,
`evaluate` and `screenshot`.

Answers are kept small, as the assistant pays for every character: an element keeps its ref until its page is loaded again,
`click`, `type`, `fill` and `press` answer with what changed only, `snapshot`, `read` and `links` take `find`, a script's value
is cut after 10,000 characters and screenshots are at most 1024 pixels wide.

## Follow what it does

The assistant has a cursor of its own on the pages it works with: it moves to what is clicked or typed into, marks the element and
says what it is doing. Pages scroll smoothly while they are visible, what a snapshot reported is outlined for a moment, and a
call that failed says so in red. It is hidden from the assistant's screenshots. **Show activity** on the extension's button opens a side
panel with every call as it happens, its page, how long it took and why it failed. Click an entry, or **Show its tab**, to bring
that tab to the front; the panel never does so by itself. Red entries failed and yellow ones need a look (a click that landed on something on top, a dismissed dialog, a page only partly read); **Problems only**
leaves just those. The log is kept until Chrome is closed.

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
and gives assistants the tools only after the extension has connected once.

In its tabs the assistant acts with your sign-ins. Page text is untrusted input to it, and a page can try to talk it into acting:
hand over only tabs you accept that for, and keep an eye on what it does on sites that matter. Any program running as your user can
reach the host's socket while Chrome is open.

| File | Holds |
| --- | --- |
| `background.js` | the connection to the host and the popup's state |
| `tools.js` | what each tool does |
| `tabs.js` | the tab groups that say which tabs are the assistant's |
| `debug.js` | the debugger connection, dialogs and scripts |
| `page.js` | the part that runs inside a page |
| `overlay.js` | the cursor shown over a page |
| `log.js` | what was done, kept for the session |
| `panel.*` | the activity panel |
| `keys.js` | key names to debugger events |
