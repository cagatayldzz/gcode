# Git

`ws-git` is the one crate that knows how to talk to a repository. It never depends on the interface, creates its test repositories in
temporary directories, and exposes plain functions that return `Result<_, String>` — the string is a sentence meant for the user.

## Two engines, one rule

```text
              reading state, local edits                 commit, network and sequencer
             ┌────────────────────────────┐             ┌──────────────────────────────┐
             │ libgit2  (git2 crate)       │             │ the `git` program             │
             │  summary · history · diff   │             │  clone · fetch · pull · push  │
             │  branches · tags            │             │  merge · revert · cherry-pick │
             │  create repository          │             │  commit · amend · stash       │
             └────────────────────────────┘             └──────────────────────────────┘
                  fast, in-process                          the user's own credentials apply
```

**Rule:** `git2` is used to read state and create repositories; the `git` program is used for `clone` and everything that needs the user's
credentials, hooks, signing, or Git's full merge machinery. And **no Git command that changes the user's repository runs from the interface without an
explicit user action.**

## What the crate exposes

| Area | Functions |
| --- | --- |
| **State** | `summary`, `quick_status`, `head_summary`, `head_message`, `IgnoreRules` |
| **Diffs** | `file_diff`, `all_changes_diff`, `diff_files`, `file_versions` (for image previews), `commit_file_diff` |
| **History** | `history`, `file_history`, `commit_detail`, `recent_authors`, `reflog` |
| **Commit** | `commit`, `amend_commit`, `undo_commit`, `head_id`, `discard_changes`, `add_to_gitignore`, `check_conventional` |
| **Tags** | `tags`, `create_tag`, `create_annotated_tag`, `delete_tag` |
| **Signing and hooks** | `signing`, `set_signing` (the repository's own configuration), `hooks` (listed, never run) |
| **Cancellation** | `with_cancel`, `CancelToken` |
| **Branches** | `branch_entries`, `create_branch`, `switch_branch`, `switch_branch_with`, `delete_branch`, `delete_remote_branch`, `rename_branch`, `branch_from_commit`, `upstream_remote` |
| **Stash** | `stash_changes`, `stash_ids`, `restore_stash_by_id`, `discard_stash_by_id` |
| **Operation state** | `operation`, `resume_operation` |
| **Remote** | `fetch`, `pull`, `push`, `clone`, `remote_url`, `set_remote_url` |
| **Compare & merge** | `compare_choices`, `compare`, `start_merge`, `read_merge`, `MergeState::{resolve, undo, finish}`, `conflict_versions` (base, ours and theirs of a conflicted file, its kind, and whether it is binary), `unresolved_conflicts` (blocks left in a file, counting a half-edited marker) |
| **History actions** | `revert_commit`, `cherry_pick` |
| **Projects** | `create_project`, `repository_name`, `find_repositories` |

### Cancellation

`with_cancel(&token, || …)` makes every `git` program the closure starts on its thread stoppable: it gets its own process group, which is
killed when `token.cancel()` is called, and the operation returns `CANCELLED`. libgit2 calls are short and are not interrupted. The sync
button's cancel control uses it. A stopped `git` leaves what an interrupted one leaves; stashes and unfinished merges stay for the user.

### The shape of the state

```rust
pub struct Summary {
  pub branch: String,          // or a short commit id when HEAD is detached
  pub changes: Vec<Change>,    // working tree + index, untracked included, sorted by path
  pub sync: Option<Sync>,      // None when the repository has no remote
  pub merging: bool,
}

pub struct Sync {
  pub remote: String,          // the followed remote, else origin
  pub url: String,
  pub upstream: bool,          // the branch has an upstream on the remote
  pub ahead: usize,            // commits only here  → push
  pub behind: usize,           // commits only there → pull (as of the last fetch)
  pub last_fetched: Option<SystemTime>,   // from the time of FETCH_HEAD
}
```

The sync button is a direct function of this value (`render_git_toolbar`):

```text
 !upstream        → "Publish branch"
 behind  > 0      → "Pull <remote>"       (pull first: a diverged branch merges, then ahead > 0 remains)
 ahead   > 0      → "Push <remote>"
 otherwise        → "Fetch <remote>"
```

An arrow beside the button opens **Fetch <remote>** and **Pull <remote>**, which run whatever the button's choice is (it rests on the
last fetch, so it cannot know the remote moved). A push the remote turns down with "fetch first" shows a notification with a
**Fetch origin** button; after the fetch the button reads "Pull" and the branch can be brought up to date.

**Commit & Push**, in the Git panel and in the diff view, shows the commit first and then pushes it as the same kind of job, with the
same progress, stop button and outcomes. Pushes that belong to a conversation's work (`publish_branch`, `push_work`) treat a lost
connection the same way: the remote is asked, and a result nobody knows is told as such instead of as a refusal.

A push from this button is reported as soon as Git confirms it (`ws_git::publish`); nothing is fetched after it, because Git has
already moved the tracking reference. Only when that reference does not show the pushed commit is the pushed branch alone fetched, in
the background. If the connection is lost before the answer arrives, the remote is asked what it has (`git ls-remote`); the push is
never repeated. The result is one of pushed, failed, stopped or unknown. After a stopped or unknown push, or a fetch that failed, the
button and the "⋯" menu say that the remote information may be out of date until the next successful push, pull or fetch from here.

## Operations in detail

### Commit

Commit and amend use `git commit --only`, so Git enforces repository hooks, commit signing and its expected-HEAD update. Files
are selected by literal paths, including both paths of a selected rename. The selection uses whole working-tree files. Staged
changes on unticked paths stay outside the commit unless a hook explicitly stages them into it.

The app holds the worktree's real `index.lock` and copies its index to a private, temporary directory under the Git directory.
Untracked selections are registered with intent to add in that copy. Git only writes the isolated index until the commit succeeds.
The app aligns selected paths and hook-added paths with the committed tree, preserving prior staging for unrelated files, and
atomically publishes the index. A hook rejection or signing failure leaves the real index intact. Hooks can still change files in
the working tree. When Git commits successfully but publishing the index fails, the result carries the created commit and a
separate warning. The interface skips automatic push on that outcome.

Message-only amend uses the same transaction with an empty selection. Amend checks that the existing commit is unpublished and
is not a merge commit. The normal commit and amend flows refuse to start during another Git operation.

### Staging

`staging_diff` reads HEAD versus index or index versus worktree. Stage and unstage operations use the same isolated index and
lock as commit. A hunk operation re-reads the patch under the lock, then applies the selected hunk to the index with
`git apply --cached` (reversed for unstaging). The worktree is untouched. **Commit Staged** uses the current index with native
Git hooks and signing. The existing file selection uses the full working-tree version of each selected file.

### Pull

```rust
// honors the user's pull.rebase; otherwise merges
let args = if rebase_configured { ["pull"] } else { ["pull", "--no-rebase", "--no-edit"] };
```

The repository state distinguishes an interrupted merge from a rebase. The Git toolbar opens the merge resolver or offers
Continue, Skip and Abort for rebase, cherry-pick and revert. Resolve and stage conflicts before continuing. Bisect and patch
application are shown as active operations with terminal guidance. Commit, amend, undo, branch switching and Git discard
check the state again before changing the repository.

### Moving the base forward

`fast_forward(path, base)` brings the checked-out base up to `origin/<base>` in a folder that may hold uncommitted work. It runs
`git merge --ff-only` (without autostash, and keeping ignored files); when git refuses because of a local change, each incoming file
is combined with the folder's version and written out, and the branch is moved with `update-ref`. It returns `MovedWork`: `files`
are what the new commits changed, and a non-empty `kept` names files with overlapping or staged changes, in which case nothing was
changed and the call can be repeated. Staged changes of other files, and other branches, stay as they are.

### History rewriting

When uncommitted changes overlap, the update can be resolved instead of only retried. `prepare_base_resolution(path, base)`
writes copies with conflict markers to `.merge-conflicts/update..<base>/`, and the shown conversation's assistant combines
them. `BaseResolution::publish` then moves the base with those versions, which stay uncommitted. It changes nothing while a
marker is left, or when the base, `origin` or one of the files changed since the copies were written.

History reset and branch rebase use native Git. The confirmation captures the full HEAD reference and commit ID, which the
background operation checks again with the operation state before running. Rebase targets a resolved local or remote-tracking
commit, preserves merge structure, and leaves conflicts in the shared operation flow. It disables automatic stashing and
updates to other branch refs.

### A base that fell behind origin

Conversations work in one folder, so its checked-out base has to keep up with `origin`, or new work starts from old files.
`ws_git::behind_origin` says how far it is behind, going by what was fetched. The interface then offers **Update** over the message
box, and approving a merge from the app updates it without asking again; a merge found on the hosting service leaves it to
**Update**. `ws_git::fast_forward` moves the branch while keeping uncommitted edits: those in a file the new commits change too are
combined with them. It changes nothing when they overlap, when such a file has staged changes or when the base has commits of its
own, and the failure offers to try again. `workspace/base_state.rs` also asks `remote_conflicts` about every open pull request, so
a conflicting one shows as such and offers **Fix** before a merge is tried.

The app creates no worktrees. Where another tool has made one, branch checkout, rename and deletion check whether it holds the
branch first (`linked.rs`).

The History menu can also replay a linear range from the selected commit through HEAD. Drag rows or use the move buttons
to choose the oldest-first order, then mark any trailing row to squash it into the preceding commit. Git combines the original
messages and pauses on conflicts. The existing rebase controls continue or abort the operation. Merge commits cannot be included
in the range. The plan revalidates HEAD and requires each original commit exactly once before starting.

### Switching branches

```text
 switch_branch(name)            safe checkout; a remote-only name first gets a tracking branch
 switch_branch_with(name, Leave | Bring)
    no changes?          → switch_branch
    create stash(current)           untracked files included; capture the new stash ID
    switch_branch(name)  fails?      → attempt to restore that stash on the original branch
    Bring                            → apply that stash and restore its index
```

New stashes retain all earlier entries. The branch list recognizes existing `!!app-stash<branch>` markers. Restore uses
the selected stash commit ID. After successful application, the current reflog selector is found again before dropping
that entry. A no-op stash push does not select an older entry. Git's stash reflog is shared with the terminal.

### Revert and cherry-pick

Both require a clean working tree and an idle repository. A conflicting Git command is aborted. Cherry-pick also attempts
to return to the original branch or detached commit. If the abort or branch restoration fails, the error reports that
failure and the toolbar shows any operation still in progress.

### Merge

`start_merge` runs `git merge --no-ff --no-edit -- <branch>`. Uncommitted changes are allowed; Git itself refuses (changing nothing) when the
merge would overwrite them. On conflicts the merge is left in progress and `read_merge` lists the files:

```rust
pub struct MergeFile { path: String, conflicts: usize, ours: bool, theirs: bool, can_choose_side: bool }
```

`compare` also **predicts** conflicts before the working tree is touched (`merge_commits` in memory), so the interface can show a count.

### Branches removed on the remote

`fetch` and `pull` run with `--prune`, so a branch removed on the remote leaves the list. Its local branch of the same name is deleted as
well only when all of its commits were pushed and the default branch has its work, by a merge, a squash or a rebase (compared by content).
Otherwise it may be the only copy and is kept: the branch menu marks it **Remote gone** and offers to delete it. The default branch and a
branch checked out here or in a worktree are kept too. A conversation waiting on a deleted pushed branch counts as finished
(`branch_is_gone`).

### Network commands and credentials

`fetch`, `pull` and `push` go through `with_login`: run with the connected account's token; if the output looks like a refusal (403/401,
"Authentication failed", "denied", …) run again with the user's own login; if both are refused, return one message naming both. The token
reaches Git through environment variables read by a one-command credential helper — see [Hosting](./hosting.md). Remote commands stream
standard output and standard error to the interface. Only the first 16 KiB and the last 48 KiB of a command's
output are kept, and a line longer than 4 KiB is cut (`output_tail.rs`), so a noisy hook cannot fill the memory. The output of the commit hooks is kept the same way. A line redrawn
without a change is reported once. Git runs the repository's configured pre-push hook with the user's login-shell PATH.
In a project that is not trusted no hook runs and no program named in the repository's configuration is started
(see [Hosting](./hosting.md#who-may-receive-a-stored-secret-workspace-trust)); every `git` command of the app is built by `guard.rs`.
A failing hook stops the push, and its diagnostics can appear in the failure notification alongside Git or remote errors. When the hook's own
output is all there is (no `remote:` or `error:` lines), the message keeps its lines (the last ten) under a heading: a Husky hook, which ends with
`husky - pre-push script failed (code 1)`, is named with its exit code ("The pre-push hook stopped this (exit code 1). It printed: …"); any other
hook gets "A Git hook stopped this." The message ends by saying that nothing was pushed. A type checker's or linter's findings stay one to a line.

## Diffs in the interface

`file_diff` and `commit_file_diff` carry the whole file as context, so that the Kit's Expand Up / Down / All reach lines far from the changes (the Kit
shows three lines around each change at first). `all_changes_diff` keeps the usual three, since it covers many files. `ChangeView` and `CommitView` hand the patch to `DiffTable` (`diff_table.rs`, over the lines and folds of `diff_model.rs`), which draws
the one-file diff itself: three lines around each change, a band of folded lines with expand arrows (20 lines at a time), unified or side by side, long lines wrapped
or scrolling sideways (the same `WrapLines` setting as the Kit diffs), and text chosen by dragging or lines chosen by their numbers (⌘C copies). The Diff view of the panel at the right (`side_diff.rs`) uses the same table in a compact form. The all-changes view and the editor's preview still use the Kit `Diff` through `ShownDiff`; three details live in `diff_view.rs`:

- **Wrapping** is one setting (`WrapLines`) read by `ShownDiff::view`, so every place that shows a diff follows it.

- **Whole-line backgrounds** for added and removed lines come from the theme palette (`diff_added`, `diff_removed`), computed from the patch.
- **`parse_patch`** gives each file the language the editor uses for it, because the Kit detects languages from the extension alone. A file the
  Kit calls plain text (`Cargo.lock`, `.zsh`, `.yml`, `.kt`…) gets the editor's language when the registry knows it.

## Testing

Every function above has a test in `crates/git/tests/` that works on real repositories in temporary directories:

| File | Covers |
| --- | --- |
| `summary.rs` | the repository summary and quick status |
| `history.rs` | log, commit detail, tags, undo |
| `branches.rs` | branches, switching, sync counts, push/fetch/pull, credentials |
| `compare.rs` | branch comparison, merge, conflicts |
| `base_move.rs` | the base moved forward over uncommitted work: clean, overlapping, staged and obstructed cases |
| `push_outcome.rs` | a push told apart from its refresh: refused, stopped, lost connection, offline after the push |
| `remote_workflow.rs` | a bare `origin` and two clones: fast-forward, diverged and conflicting pulls, publish, remote-only branches, rename, delete, stash Leave/Bring, merge with local changes |
| `commit_actions.rs` | revert, cherry-pick, branch from commit, amend, ignore rules, co-author suggestions |

## Searching history

**Git: Search Commit Messages** and **Git: Search Commit Changes** (command palette) look through every branch for a text. The first matches
messages, ignoring case; the second uses Git's pickaxe (`-S`) and finds the commits that added or removed the text. The text is passed as a
literal after `--`, so a pattern character or an option-like query is plain text; at most 100 commits come back (`ws_git::search_commits`).
A found commit can get a branch from the dialog.

## Submodules

**Git: Submodules** lists the submodules of the open repository with their state (not cloned, at the recorded commit, at another commit,
or with uncommitted changes) and an **Update** button that runs `git submodule update --init --recursive` with the user's own credentials
and never prompts. Git does not overwrite a submodule that has local changes.

## Commit graph, blame and recovery

**Git: Show Commit Graph** (command palette) lists the commits of HEAD and every local and remote branch with their lanes, 500 at
first and 500 more with **Load more**, up to 5 000 (**Bookmarked only** reads them all, so an old bookmark is not missed),
(`ws_git::graph`; `lay_out` places them and is tested alone). Only the rows in view are built. A star bookmarks a commit, also from the
History menu, and **Bookmarked only** lists just those; bookmarks are `bookmarked_commits` of the project in `projects.json`.

In the reflog, **Preview** lists the commits a branch at that entry would bring back (`ws_git::lost_commits`) before
anything is made.

The reflog, the recovery preview, a file's timeline and each side of a branch comparison are read 50 entries at a time; a button
under the list reads the next 50.

## Stashes, bisect and LFS

**Git: Manage Stashes** lists every stash, shows what one holds (`stash_patch`, cut at 256 KB), applies it while **keeping** the entry,
and drops it only after a confirmation. A stash is named by its commit id (`ws_git::stash`), so a stale list cannot hit another one.

**Git: Bisect** starts a search between a commit with a problem (HEAD by default) and an older one without it, from a clean working
tree, and takes **Has the problem**, **Works** or **Cannot test** until the first bad commit is named; **Stop and Go Back** resets.

**Git: Large Files (LFS)** shows the tracked patterns and files, downloads them and tracks new patterns through `git lfs`; without the
extension it says how to install it. Every change in these dialogs is one explicit button.

## Policy and health

The signing and hooks dialog also turns a hook on or off (its executable bit; not on Windows), shows how the checked-out branch is
protected when the service says (`ws_hosting::branch_protection`: GitHub rules, GitLab; nothing for Azure DevOps), and runs
read-only health checks on request (`ws_git::repository_health`: `fsck` connectivity, unfinished operation, detached HEAD, missing
identity, unpacked objects).

## Conflicts, patches and permalinks

In the merge dialog, a file's **More options → Compare Versions** shows base, ours, theirs and the working result side by side, with
the number of conflicts still marked in the result.

**Git: Export Patch…** (tracked changes against HEAD) and a commit's **Export Patch…** preview the patch before saving it. **Git: Apply
Patch…** lists what a patch file changes and whether it fits, and applies it to the working tree only on the button; nothing is staged
or committed. **Git: Copy Permalink to Selection** copies the address of the selected lines at HEAD on the hosting service and warns
when HEAD is not pushed or when the selected lines of the editor buffer, saved or not, are not the same lines of the commit.

Conflict blocks written with `merge.conflictStyle=diff3` or `zdiff3` keep their `|||||||` ancestor section apart from both sides. When
Git's state cannot be read, the Changes view says so and keeps the last known list as stale instead of showing a clean tree, and
switching or creating a branch is refused until it can.

## Pinned branches

**Pin** in the context menu of a branch row keeps it right below the default branch, above **Favorites**, in the order of pinning;
the History comparison list and the push dialog group branches the same way. A pinned branch is not listed again under Favorites
or Recent, and keeps its star for when it is unpinned. Pins are kept per project (`pinned_branches` in `projects.json`, also in
the workspace export), follow a rename and go with a deleted branch.

## Branches of threads in the lists

With `branch_after_turn`, off by default, a turn is committed to the branch the user created for the thread before the user approves anything. The branch menu, the comparison
list and Cherry-pick leave that branch out until its work is pushed or its pull request is open (`Workspace::hidden_branches`). It is
listed when the user named it or has it checked out, and when turns are merged without asking.

Naming a thread's branch creates it at once at the checked-out commit, without switching to it. While it has no commit of its own it
is brought up to the checked-out commit before the first one, and it is deleted with its thread.
