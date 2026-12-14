# Issues

Open **Extensions → Issues** and choose **Enable**. Then select **Issues** in the activity bar to work with the issues of the open project's repository on **GitHub** or **GitLab**, or its work items on **Azure Boards**. Everything is saved on the hosting service, with the token of the account you connected.

- Connect an account for the repository's host in [Accounts](./accounts.md). For a fine-grained GitHub token, grant **Issues: Read and write** on the repository; GitLab needs the `api` scope and Azure DevOps *Work Items: Read & write*.
- **Open** and **Closed** switch the list. The field filters it: words look in the title, number, author and text, and `label:bug`, `assignee:ada`, `author:ada`, `milestone:v1` (or `assignee:none`) narrow it down. Put a name with spaces in quotes: `label:"good first issue"`.
- Right-click a row to close or reopen the issue, open it in the browser or delete it, without opening it first.
- Choosing an issue shows its page: who opened it and when, its labels, assignees, milestone and text, and its conversation.
  - **Edit** changes the title, text, labels, assignees and milestone. Only what you changed is sent. The names that exist in the repository are listed under the fields.
  - **Close issue** / **Reopen issue** change its state. On GitHub, **Close as** picks *Completed*, *Not planned* or *Duplicate*. **Close with comment** posts what is in the comment box first.
  - **Lock conversation** / **Unlock conversation** (GitHub and GitLab) and **Delete** (GitLab and Azure Boards, after a second press; GitHub only lets you close) are next to them.
  - The box under the conversation adds a **Comment**. The pencil and the bin on a comment change or delete it.
  - **Open in browser** opens its page on the service.
- **+** opens a draft with title, description, labels, assignees and milestone (a Task or a Bug on Azure Boards). Select **Preview** to review the destination and what will be sent, then **Publish** to create it or **Edit draft** to make changes.
- **Refresh** reloads the list from the repository host.
- **Disable** or **Uninstall** it in the Extensions view and the button, the view and its entry in Settings → Activity bar are gone.

## Azure Boards

Work items come from the **project the repository is in** (the second part of its address, `dev.azure.com/<organization>/<project>/_git/…`). **Open** lists the items that are not Closed, Done, Removed or Resolved. Labels are **tags**, the milestone is the **iteration** (type its name, for example `Sprint 1`), and a work item has a single assignee (a name or an email). **Close** tries *Closed*, *Done* and *Resolved*, and **Reopen** *Active*, *To Do*, *Committed*, *Approved* and *New*, so that the common processes work; if yours names its states differently, the message lists the ones that were tried. Azure Boards cannot lock a work item.

## For AI agents and scripts

Everything the panel does is also a command, so an agent does not need the `gh` program: `ws-cli issues list`, `view 12 --comments`, `create --title …`, `edit 12 --add-label bug`, `close 12 --reason not-planned --comment …`, `reopen`, `comment`, `lock`, `delete --yes`, `label …` and `milestone …`, with `--repo PATH` and `--json`. It uses the same connected account on all three services; run `ws-cli issues help` for every flag.
