# Privacy

gCode collects no usage data and has no telemetry. It has no account of its own and no server of its own. Data leaves your computer
when a feature you use needs another service.

## What is stored on your computer

Settings, projects, conversations, drafts, attachments, unsaved editor text, file history and logs are in the data folder
(`~/Library/Application Support/gCode` on macOS), which only your user can read. Tokens, API keys and secrets are kept in the system's
credential store (the macOS Keychain). See [Persistence](../../../docs/persistence.md) for every file.

- Conversations and drafts are saved as written. Do not assume a secret typed into one is hidden.
- [Checkpoints](./assistants.md#restoring-files) and [discarded work](./assistants.md#merging-and-discarding-threads) are kept inside
  the project's own Git repository. They include new files that Git does not ignore, so keep files with secrets in `.gitignore`.
  Deleting a conversation removes its checkpoints.
- Delegated tasks work in copies under `worktrees/` in the data folder.
- On macOS, commands running in a shell are kept by a background process of your own after you quit. It is reached only through a
  private folder, `runtime/`, in the data folder, and nothing about it goes over the network. Turn **Keep commands running** off in
  the terminal settings to end everything with the app.
- Likely credentials are hidden in the activity log and crash reports. This recognizes common shapes and is not a guarantee.

## What can leave your computer

| Feature | Goes to | What |
| --- | --- | --- |
| Assistants | The provider of the assistant program you run | Your messages, attachments, and whatever the assistant reads in the project. The provider's own terms apply. |
| Tool servers you allow | Each server | What the assistant sends it. |
| [Commit messages](../../../docs/commit-messages.md) | The model service you configure | The diff of the ticked files. It is scanned for likely credentials first; you are asked, and detected values are hidden. The on-device option sends nothing. |
| Accounts, Git, issues and pull requests | Your hosting service or remote | What you push or write, and requests to list repositories, pull requests and issues. |
| Update check | GitHub | A request for the latest release. |
| Assistant update and usage checks | The npm registry; the assistant program's service | A request for the newest version, and for the limits of your account. **Settings → About → Check for updates on launch** turns off the background checks. |
| Device setup | Google, Adoptium and the providers of the tools | Downloads of the tools you choose to install. |
| [Backup](../../../docs/backup.md) | The folder you choose; Cloudflare R2 if you set it up | The backup. Secrets are included only sealed under your password. |
| Built-in browser | The pages you open | What a browser sends. |

**Send Feedback…** only opens a filled-in issue in your browser, with the app version and operating system. Nothing is sent until you
submit it, and the issue is public. Crash reports are never sent.

The threat model is in [Security](../../../docs/security.md).
