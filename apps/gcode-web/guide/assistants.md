# Assistants

Start a conversation with a coding agent, follow what it does, and decide what happens to the code it changes. gCode does not include
an assistant: it runs the programs installed on your computer, such as Claude Code and Codex. Choose them in
[**Settings → Agents**](./settings.md#agents).

## Starting a thread

Press `⇧⌘O`, or **New thread** in the list of threads. Choose the project (or none), write the first message, attach files or pictures,
and pick the assistant, model, reasoning level and permissions. An assistant starts only in a [trusted project](../../../docs/hosting.md#who-may-receive-a-stored-secret-workspace-trust);
until you trust it, the message waits. A permission mode that acts without asking is shown in a warning color and confirmed once
for each project.

An assistant that can talk is shown as messages: you are asked before it uses a tool you have not allowed (**Allow once**, **Always
allow** for the rest of the conversation, or deny), and you can stop it. Claude Code and Codex are shown this way; other
assistants run in a terminal. A conversation with Codex does not load the project's own `.codex` configuration, does not wait for
other conversations before changing a file, and shows no cost, because Codex reports none.

A conversation can also start from an issue: **Send to agent** in [Code Review](./code-review.md). On GitHub the issue then moves to *In progress*, *In review* and *Done* with the work, and the branch is linked to it. The pull request opened from
it closes that issue.

## Approving changes

**Activity** on the rail lists the threads of every project by status: **Draft**, **Working**, **Needs approval**, **Code changed**,
**Pull request** and **Done**. The status follows from what happens; you do not set it.

A thread works in the project's folder but has a branch of its own. With **Commit each turn to its branch** (**Settings → Commits**,
on by default), its changes are committed there when a turn ends and wait for you:

1. **Commit & push** pushes the branch and opens a pull request.
2. **Merge pull request** has the hosting service merge it.

Both need a [connected account](./accounts.md) for the repository. **Merge each turn by itself**, off by default, does both without
asking and without waiting for checks. If a change may hold a secret, nothing is committed until you decide.

**Changes** in a thread's details, and **Review changes** under a turn, show the diff of the project's folder in the panel beside
the conversation.

## Restoring files

Before each message is sent, the files of a Git project that are not ignored are saved. **Restore files to before this message**, on
a message of yours, puts back the files the conversation changed since then. It names them and asks first, because later edits by
somebody else to those files are overwritten too. The notification afterwards offers **Undo**. Only files are restored, not the
conversation, and a folder outside Git has no checkpoints.

## Delegating tasks

In a thread's details, **Delegate a task** (**+** beside **Tasks**) starts another thread with a separate copy of the repository, made
from the files as they are now. Up to three tasks of a thread run at once; the rest wait. When a task's first turn ends, its answer,
the names of the files it changed and the location of its copy are sent back to the parent thread. **The changes are not applied to your
folder**: have the parent assistant read the copy and apply what you want to keep. **Stop all** stops the tasks, as does stopping the
parent. A task cannot delegate further, and delegating needs a Git repository.

## Merging and discarding threads

Right-click a thread to pin, copy, archive or delete it, or to open its project's settings.

- **Discard work…** undoes the thread's uncommitted changes and those on its branch, and deletes the branch. A file whose changes
  cannot be told apart from other edits is kept and named. What goes is first kept under `refs/discarded/` in the repository, and the
  thread says how to restore it. The remote branch and pull request are removed only if you tick them.
- **Merge threads…** — select several threads of one repository with `⌘` and `⇧` clicks, then right-click. You choose the thread that
  remains; the work of the others moves onto its branch. Conflicts are handed to its assistant, and you review before the merge is
  finished.
- Renaming a thread's branch to one that exists offers to move the thread's work there.

## Tool servers and instructions

**Project settings** (the gear on a project in the project menu) lists the tool servers of the project's `.mcp.json` and of your
profile. **A server is off until you press Allow** for that project, and the approval covers that exact definition: a changed
definition has to be allowed again. Servers you set up in the assistant program itself are not managed here, and an assistant running
in a terminal asks on its own.

The same dialog opens the project's `AGENTS.md` and `CLAUDE.md`, the files that tell assistants how to work there.

## When the app restarts

**Restart to Update** hands running turns over to the new version, which continues them. Any other quit ends the assistant; the
conversation is saved and can go on later.
