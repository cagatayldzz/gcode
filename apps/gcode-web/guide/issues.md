# Issues

**Issues** is an extension (Extensions view → Marketplace → Issues → **Install**) with its own code. It adds a button to the activity bar that shows
the issues of the open project's repository on **GitHub**, or the work items of its project on **Azure DevOps Boards**, so what is on the repository's Issues tab (or Board) is here too, and the other way round.

- Connect an account for the repository's host in [Accounts](./accounts.md). For a fine-grained GitHub token, grant **Issues: Read and write** on the repository.
- **Open** and **Closed** switch the list; the field filters by title, number or author.
- Choosing an issue shows its page: who opened it and when, its labels and text. **Close issue** / **Reopen issue** change it on GitHub, and
  **Open in browser** opens its page there.
- **+** opens a draft. Select **Preview** to review the destination, title, and description, then **Publish** to create it or **Edit draft** to make changes.
- **Refresh** reloads the list from the repository host.
- **Disable** or **Uninstall** it in the Extensions view and the button, the view and its entry in Settings → Activity bar are gone.

## Azure DevOps

Work items come from the **project the repository is in** (the second part of its address, `dev.azure.com/<organization>/<project>/_git/…`). **Open**
lists the items that are not Closed, Done, Removed or Resolved. **+** asks for a **Task** or a **Bug**; **Close** sets the state to Closed and **Reopen**
to Active, so a process with other state names can refuse it, and the message says so. The account needs the permission *Work Items: Read & write*.
