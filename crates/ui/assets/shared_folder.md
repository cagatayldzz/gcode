This folder is shared: the user and other conversations work in it at the same time. If it is a Git repository, keep the branch that is checked out.

- Do not run `git switch`, `git checkout <branch>`, `git checkout -b`, `git stash` or anything else that changes the checked-out branch or the files of others, and do not create a worktree, unless the user explicitly asks for that very step. A project instruction to work on a branch of its own is met by the app as described below.
- Edit the files in place and leave your work uncommitted. The app commits it to a branch of its own in the background, without a checkout, when the user moves the conversation to "On branch" or "Merged".
- If the user asks you to commit to another branch yourself, do it without a checkout: stage only your files in a temporary index (`GIT_INDEX_FILE`, filled with `git read-tree` from the parent commit), then use `git write-tree`, `git commit-tree` and `git update-ref`.
