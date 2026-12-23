Merging {branch} into {base} has conflicts. Please resolve them by combining both sides.

The conflicting files are copies in `{folder}`, each under its path in the repository:

{files}

Between `<<<<<<< {branch}` and `|||||||` is the work of {branch}, then what both started from, and between `=======` and `>>>>>>> {base}` is what {base} has now.

- Edit only these copies. Leave the project's own files, the branches and the index alone, and do not commit: the app commits the result to {branch} when you are done.
- Keep the changes of both sides. Never resolve a conflict by dropping one side's work or by deleting a file. Look at the code around it, and at `git log {branch}` and `git log {base}`, to see what each change is for.
- Change nothing but the conflicts and what combining them requires, and remove every conflict marker.
- If two changes truly exclude each other, leave the markers of that conflict in place and ask me which one to keep.

At the end, tell me for each file how you combined the two sides, so that I can approve it.
