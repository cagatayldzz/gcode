# Inbox

Choose **Inbox** on the rail to see the issues and pull requests of every project whose repository a connected account serves. Connect one in [Accounts](./accounts.md).

- The chosen item takes the place of the list, with its text and comments; Back returns to it. The field at the bottom adds a comment.
- For a GitHub pull request, the item also shows its changes and checks.
- Tabs list open or closed items, the filter menu left of the table narrows them, and a dot on the rail says that an open item changed since you saw it.
- **Open in new session** keeps the item with a new conversation. Nothing is sent before you have read it.

## For AI agents and scripts

Issues are also available on the command line, so an agent does not need the `gh` program: `ws-cli issues list`, `view 12 --comments`, `create --title …`, `edit 12 --add-label bug`, `close 12 --reason not-planned --comment …`, `reopen`, `comment`, `lock`, `delete --yes`, `label …` and `milestone …`, with `--repo PATH` and `--json`. Run `ws-cli issues help` for every flag.
