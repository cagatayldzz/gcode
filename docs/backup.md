# Backup, restore and moving to a new machine

A backup is one file that holds what is worth carrying away: your settings, projects, accounts and (sealed under a password) your secrets. It
is made from **Settings → Backup**, from the command palette (**Backup: Back Up Now**), or with `ws-cli backup`. How the file is built is in
[persistence](./persistence.md#backup-archive); the decisions about passwords and trust are in [security](./security.md#backups).

## Back up

- **By hand.** Settings → Backup → **Back up now**, or `ws-cli backup create`. The tool writes `./<name>-backup-<date>.json` unless you give
  `--output`. Add `--include-secrets` to seal the secrets under a password (and `--recovery-key` for a second way to open them).
- **Automatically.** Choose a schedule in Settings → Backup (daily or weekly, weekly by default), a backup when the app quits, or one a few
  minutes after settings, projects or secrets change. The work runs on a background thread owned by the app, so typing and opening files do not wait
  for it. The file is written under a hidden name and renamed when complete.
- **Where they are.** Automatic backups go to `backups/` in the data directory; there is no folder to choose. **Open folder** shows it. A copy
  on the same disk does not survive losing the computer, so set up [Cloudflare R2](#cloudflare-r2) for a copy off it.
- **Secrets in automatic backups.** They are included only when you turn **Secrets** on (its own section, always open, below the cloud copy) and keep a password for scheduled backups (it is stored in
  the system's credential store, never in a file). Without it the backup holds everything else and its notes say the secrets were left out. A
  secret is never written unsealed, in the backup folder or anywhere else.
- **Retention.** One backup a day is kept: the newest of each of the last 7 days (by default) that have one, in the folder and in R2. Only files the app
  named `<name>-auto-<date>-<seconds>.json` are ever removed; anything else in the folder is left alone.
- **Optional data.** Saved versions of files, editor drafts and terminal layouts are off by default (they are large or private). Settings → Backup
  shows the size of each before you turn it on. Files over 1 MiB and credential-like files are never kept in local history, so they are not in a backup.
- **Reminders.** When you store secrets and have never made a backup, or the last one is old (14 days by default), a quiet notice offers **Back up
  now**, at most once in that period, and Settings → Backup shows a failed or old backup until it is dealt with. **Remind me** switches this off. Scheduled backups also wait while the system saves power (Low Power Mode on macOS, the power-saver profile on Linux, the Power saver plan on Windows); **Back up now** does not wait.
- **If the disk is full** the free space is checked before the write, so the backup is skipped with a message that says how much is needed, instead of leaving a half file.
- **If the backup folder cannot be written to**, the reason is shown once and the next try is an hour later.

`ws-cli backup status` shows the last backup and its health, `ws-cli backup run` makes the automatic backup now (from a cron job or a launch agent,
for example), and `ws-cli backup schedule-password set|clear` keeps or forgets the password of scheduled backups.

## Restore on the same machine

Settings → Backup → **Restore…** (or **Backup: Restore…** in the command palette, or **Restore from a backup** in the welcome dialog; it works
with an empty data folder and in safe start). Pick the file. You see what it would change: each section with what it holds and the files it
replaces, conflicts, projects whose folder is missing, accounts that must sign in again, and the trust that is only listed. Nothing is written
until you press **Restore**. Untick sections you do not want, or tick *Keep what is here and add what the backup has* to merge. Type the password
(or the recovery key) to restore the secrets too; leave it empty to restore everything else.

Before the first write the files that will change are copied to a restore point. If anything fails while the secrets are written (the credential store locks, say), the files and the secrets are put back automatically, so a restore ends whole or not at all. **Undo restore** (or `ws-cli backup undo`) puts them back, and
a restore that is cut short (a crash, a power cut) is rolled back at the next start. After a restore, **Restart now** (it saves unsaved text first) loads the
restored data; until then a change you make can overwrite it. The checklist after a restore says what is left: accounts to sign in (tokens are
never in a backup), trust to review, missing project folders, and language servers to switch on.

## Move to a new machine

1. On the old machine make a backup **with secrets** and write the password down somewhere safe (or keep the recovery key).
2. Copy the file to the new machine. A cloud folder works; the archive's secrets are sealed.
3. Install the app and open **Restore from a backup** in the welcome dialog. Paths under your home folder (`~/…`) follow your new home folder; if
   the projects live somewhere else now, restore from the command line with `--remap /old/folder=/new/folder`. A macOS backup restores on Linux or
   Windows and the other way round.
4. Sign in to your accounts again, review trust (`--apply-trust` only if you decide to trust those projects on the new machine), and clone the
   projects that are not there: the restore lists each missing folder with the address to clone it from.

Documents written by an older build are migrated while they are restored. A backup from a newer format is refused with a message to update the app.

## If you lost the password

The password cannot be reset: nothing derives from it and nothing stores it. If you made the backup with a recovery key, type the key where the
password is asked. Without either, the sealed secrets cannot be opened, but everything else in the file still restores (leave the password empty),
and you can enter the secrets again.

## Every file of the data folder

| File | Backed up | Note |
| --- | --- | --- |
| `profiles.json` | yes | the list of profiles; a restore adds profiles and never removes or renames local ones |
| `keybindings.json` | yes | |
| `environments.json` | yes | credential-looking variables are left out and reported by name |
| `templates.json` | yes | |
| `ssh_profiles.json` | yes | |
| `extensions.json` | yes | |
| `commit.json` | yes | holds a reference to the key, not the key |
| `window.json` | yes | |
| `recent.json` | yes | |
| `preferences.json` | yes | per profile |
| `projects.json` | yes | per profile; clone addresses lose any user name or token |
| `accounts.json` | yes | per profile; no tokens, the person signs in again |
| `trust.json` | yes | per profile; listed by a restore, applied only on request |
| `secrets.json` | yes | the names and values go in the sealed `secrets` section, with a password |
| `local-history/` | optional | saved versions of files (`history` sections) |
| `editor-recovery/` | optional | unsaved drafts (`recovery` sections) |
| `terminal_layouts.json` | optional | saved terminal tabs and splits (`terminals` section) |
| `index/` | no | a cache that is rebuilt |
| `logs/` | no | crash reports of this machine |
| `launching` | no | state of a launch in progress |
| `launching-dev` | no | state of a launch in progress |
| `update-failed` | no | state of this machine's last update |
| `notifications.json` | no | a history of this machine |
| `feed.json` | no | a history of this machine |
| `activity.log` | no | a log of this machine |
| `secret-files/` | no | private copies that are made again from the credential store |
| `design-history/` | no | earlier versions of designs, kept on this machine |
| `restore-points/` | no | copies made by a restore of this machine |
| `backups/` | no | the backups themselves |
| `backup_state.json` | no | when the last backup was made; never a password |
| `backup_settings.json` | no | the schedule and options of this machine |
| `r2.json` | no | the bucket this machine copies its backups to; the secret access key is in the credential store |
| `r2-download` | no | a backup fetched from the bucket to be restored; removed when its review is closed or its restore ends |
| `retired_sessions.json` | no | which session logs of this machine belonged to deleted conversations |
| `profile_usage.json` | no | the figures of the Profile page, counted again from the logs |
| `helper_calls.jsonl` | no | what this machine's background model requests used |
| `agent-accounts/` | no | sign-ins of coding agents on this machine |

A test compares this table with the files a backup carries and the exclusion list, so a new file cannot be added to one and forgotten in the other.

## Cloudflare R2

**Settings → Backup → Cloudflare R2** keeps copies of the backups in a bucket of your own. The
backup is written to the backup folder first, and the copy is the same file under the same name, so secrets are only in it sealed. Each backup is its own object, and after an upload the
retention of the folder (newest, weekly, monthly) is applied to the bucket too. Machines that share a bucket share that count. The single
`<name>-latest-backup` object of earlier versions is left in place. A failed upload leaves the local backup in place, is shown on the page
and is tried again an hour later.

1. Press **Open Cloudflare**: the dashboard opens the token page with R2 storage (edit) and account settings (read) already chosen.
   Create the token and copy it.
2. Press **Paste and connect**. The app takes the token from the clipboard and shows each check as it runs: the token, the account (you
   choose when the token reaches several), the bucket (`<name>-backups`, made when missing) and listing it. The S3 keys are
   derived from the token (its id, and the SHA-256 of its value); the token itself is kept nowhere and leaves the clipboard.
3. On a new machine connect the same way and press **Restore from R2…**. Choose a backup by the time it
   was made; the usual review follows.

Such a token reaches every bucket of the accounts it covers. For keys that reach one bucket only, make an R2 API token with
**Object Read & Write** for it in the dashboard, open **Enter keys by hand** and type the account ID, the bucket and the two keys.

Jurisdiction-specific buckets are entered by writing the account ID with its suffix, such as `<account>.eu`.

## The other exports

They stay as they are and complement a full backup:

- **Export all** on the Secrets page: the secrets only, as `.env`, a bundle or an encrypted bundle. It works for every secret.
- **Workspace: Export Projects**: a portable snapshot of the project list and categories, to share with someone.
- **Themes, patches and terminal output** can be exported on their own; they are not part of a backup because they are shared artifacts, not state.
