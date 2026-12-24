# Code Review

Open **Extensions → Code Review** and choose **Enable**. Then select **Code Review** on the rail to work with the pull requests and issues of the open project's repository on **GitHub** or **GitLab**, or its work items on **Azure Boards** (Azure DevOps pull requests are not listed yet). Everything is saved on the hosting service, with the token of the account you connected. If you had the Issues extension on, Code Review is on in its place.

- Connect an account for the repository's host in [Accounts](./accounts.md). For a fine-grained GitHub token, grant **Issues** and **Pull requests**: *Read and write*; GitLab needs the `api` scope and Azure DevOps *Work Items: Read & write*.

## The list

- **All**, **PRs** and **Issues** choose the kind, each with its count.
- **Sort** orders by *Newest* or *Recently updated*. **Filter** chooses the state (*Opened*, *Closed*, *Merged*), your part (*Everyone*, *Involving me*, *Review requested*, *Authored by me*, *Assigned to me*) and a label.
- The field searches the title, number, author and text, and `label:bug`, `assignee:ada`, `author:ada`, `milestone:v1` (or `assignee:none`) narrow it down. Put a name with spaces in quotes: `label:"good first issue"`. Pasting the link of a pull request or issue of this repository opens it.
- Right-click a row to pin it to the top, close or reopen it, copy its link, open it in the browser or delete it, without opening it first. Pins are kept on this computer, per project.
- **…** has **Refresh**, **New issue** and, on GitHub, **GitHub Projects**.

## The page of an item

- **Summary** shows its state, who opened it and when, assignees, labels, milestone, for a pull request its branches and requested reviewers, then the text and the conversation. **Timeline** lists what happened in order.
- Above it: **Pin**, **Copy link**, **Open on GitHub** (or in the browser) and **Send to agent**, which opens a new conversation with the item's text. The field at the bottom starts one with your question about the item. Nothing is sent before you have read it.
- The column at the right of the chosen item shows who it is assigned to, its labels and milestone, and holds the buttons below. It stays in view while the text scrolls.
- Comments that were read are kept while the panel is open and read again when the item was updated; **Refresh** reads them again too.
- **Edit** changes an issue's title, text, labels, assignees and milestone. Only what you changed is sent.
- **Close** and **Reopen** change the state of an issue or a pull request that is not merged. On GitHub, **Close as** picks *Completed*, *Not planned* or *Duplicate* for an issue. **Close with comment** posts what is in the comment box first.
- **Lock conversation** (GitHub and GitLab) and **Delete** (GitLab and Azure Boards, after a second press) are for issues.
- The box under the conversation adds a **Comment**. The pencil and the bin on a comment change or delete it.
- **New issue** opens a draft with title, description, labels, assignees and milestone (a Task or a Bug on Azure Boards). Select **Preview** to review the destination and what will be sent, then **Publish** to create it or **Edit draft** to make changes.

## Azure Boards

Work items come from the **project the repository is in** (the second part of its address, `dev.azure.com/<organization>/<project>/_git/…`). The *Open* filter lists the items that are not Closed, Done, Removed or Resolved. Labels are **tags**, the milestone is the **iteration** (type its name, for example `Sprint 1`), and a work item has a single assignee (a name or an email). **Close** tries *Closed*, *Done* and *Resolved*, and **Reopen** *Active*, *To Do*, *Committed*, *Approved* and *New*, so that the common processes work; if yours names its states differently, the message lists the ones that were tried. Azure Boards cannot lock a work item.

## For AI agents and scripts

Everything the panel does is also a command, so an agent does not need the `gh` program: `ws-cli issues list`, `view 12 --comments`, `create --title …`, `edit 12 --add-label bug`, `close 12 --reason not-planned --comment …`, `reopen`, `comment`, `lock`, `delete --yes`, `label …` and `milestone …`, with `--repo PATH` and `--json`. It uses the same connected account on all three services; run `ws-cli issues help` for every flag.
