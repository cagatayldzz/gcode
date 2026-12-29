# Decision: remote destinations for backups

**Changed since.** There is no destination folder to choose any more: backups are written to `backups/` in the data directory, and R2
is the way to keep a copy off the computer. The comparison below is kept as it was decided.

**Question.** Should the app push sealed backups to a remote itself (a private Git repository, S3-compatible storage or WebDAV), beyond writing
to a folder?

**Changed since.** A copy of the newest backup to a Cloudflare R2 bucket is built in (see [backup.md](backup.md#cloudflare-r2)). The folder
stays the destination; R2 only mirrors what was written there, keeps the backups that the folder's retention would, and follows the rules under "If a remote is added later".

**Decision.** No remote is built in for now. The destination is a folder, and a folder the person already syncs (iCloud Drive, Dropbox, OneDrive, a NAS
share, an external disk) reaches any remote through the client that person already trusts. The archive needs no change if a remote is added
later: it is a sealed file, so any transport can carry it.

## What was compared

| | Private Git repository | S3-compatible storage | WebDAV |
| --- | --- | --- | --- |
| Effort | small: `git` is already used for cloning, and the person's own credentials apply (SSH agent, credential helper) | large: request signing, endpoints, regions, multipart for big files, an SDK or a hand-written client | medium: a plain HTTP client, but servers differ (locking, paths, redirects) |
| Security | the remote holds every version forever, so a weak password is exposed to offline guessing for as long as the repository exists; history cannot be pruned without rewriting it | an access key must be stored (in the credential store) and has to be scoped to one bucket; bucket policy mistakes make a backup public | a password or token must be stored; plain `http` is common on home servers and is refused by the app's transport rules |
| Failure handling | pushes fail on conflicts, size limits (100 MB per file on the big hosts) and force-push rules; the repository grows without bound | clear errors and retries, but costs money and needs lifecycle rules for retention | servers time out on large files and report errors inconsistently |
| Retention | would need history rewriting | works with object lifecycle rules | works by deleting files |
| New attack surface | a `git` process in the background with the person's credentials | a signing client and a stored key | an HTTP client talking to arbitrary servers |

## Why none now

- A synced folder already gives off-machine copies without the app holding any remote credential. The only credential the app keeps for backups is
  the password that seals the secrets, in the system's credential store.
- Each remote adds a credential to store, a network client to harden, failure modes to explain and a retention story. None of them removes a risk the
  folder does not already cover for the people this app is for.
- The Git option is the cheapest if the question returns: write the archive into a working copy chosen by the person and run `git add`, `commit` and
  `push` there with their own credentials. It must still honor three rules: the file is the sealed archive (never an unsealed secrets section), the
  password strength check applies, and the repository must be private (the app would refuse a public one). Pruning old versions would be the open problem.

## If a remote is added later

- Credentials for it are stored like other secrets in the credential store, never in the archive or in `backup_settings.json`.
- The upload is a step after `write_atomically`, so a failed upload leaves the local backup intact and is reported like any failed backup.
- The archive format stays as it is: the same sealed file goes to the remote.
