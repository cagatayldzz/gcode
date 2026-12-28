# Security

How the project finds, handles and reports security problems. To report one, see [SECURITY.md](../SECURITY.md).

## What is checked, and when

| Check | Where | When |
| --- | --- | --- |
| Known vulnerabilities and yanked versions in `Cargo.lock` (RustSec), and that crates come from crates.io only | `security.yml` → *Dependencies*, rules in `deny.toml` | every push to `main`, every pull request, every Monday |
| Secrets in the whole Git history | `security.yml` → *Secrets* (gitleaks) | the same |
| Updates of crates and of GitHub Actions | Dependabot (`.github/dependabot.yml`), grouped, weekly; security updates at once | weekly |
| Actions named by version tag | every `uses:` in `.github` names a major version tag such as `@v8`; `scripts/tests/security.sh` fails otherwise | every CI run |
| Lint, tests and the rule that `unsafe` code is denied | `ci.yml` and the workspace lints | every change |

Actions are named by their major version tag on purpose, for readability. Dependabot proposes the next major version when an action is
released; read the changes of the action before you merge it.

Each release carries a software bill of materials (CycloneDX) and signed build provenance; see [Updates](updates.md) for how to check them.

## Handling a finding

1. **Look at it the day it appears.** A failing *Dependencies* or *Secrets* check is a finding. The weekly run exists to catch advisories that
   were published after the last change.
2. **Decide what it means here.** Is the vulnerable code reachable from the app, with input an attacker controls? Write the answer in the pull request
   or the issue that fixes it.
3. **Fix it, in this order of preference:** update the dependency (Dependabot usually already has the pull request); replace it; remove the feature
   that needs it; as the last resort, make an exception.
4. **A leaked secret is revoked first**, then removed. Removing it from the history does not make it safe again.

| Severity (CVSS, or our own judgement if there is none) | Fix or exception within |
| --- | --- |
| Critical (9.0 and above), or the app is clearly exploitable | 7 days |
| High (7.0 to 8.9) | 14 days |
| Medium and low | the next release |

## Exceptions

An exception is an entry in `ignore` of `deny.toml`. It needs:

- the advisory id (`RUSTSEC-…`),
- the reason it does not apply here or cannot be fixed yet, and
- **the date it ends, at most 90 days after it was made**, written in the reason as `Expires YYYY-MM-DD`.

`scripts/tests/security.sh` (part of every CI run) fails once a date has passed or when an entry has none. Then the exception is either fixed or
renewed with a new reason in a reviewed pull request; it never renews itself. A leaked secret never gets an exception.

## Backups

A backup (`ws-cli backup`, and **Backup: Restore…** in the app; format in [persistence](./persistence.md#backup-archive)) is the one place where the user's
secrets leave the credential store on purpose. The decisions behind it:

- **Sealing.** Secrets are sealed with the bundle of **Export all**: Argon2id (64 MiB, 3 passes, 1 lane; the reader accepts at most 256 MiB, 10 passes
  and 4 lanes, so a crafted file cannot exhaust the machine) derives a 256-bit key, and XChaCha20-Poly1305 encrypts and authenticates the bundle with
  the parameters, the salt and the nonce as associated data. Any changed byte, and a wrong password, fail alike with one message that names no secret.
  Salt and nonce are new for every backup. Without a password the archive has no secrets section; it says so in its manifest.
- **The password cannot be reset.** Nothing derives from it or stores it; the app records only that a password was set (`backup_state.json`). A backup
  password must be at least 10 characters and is refused when it is well known, made of few different characters, or short with a single kind
  of character; the tool shows a hint and says plainly that there is no reset.
- **Recovery key (optional).** `--recovery-key` seals the bundle under a random 256-bit data key, and seals that key twice: under the password and
  under a generated recovery key of 100 bits (`XXXXX-XXXXX-XXXXX-XXXXX`). Either opens the backup; the recovery key is shown once and kept nowhere. It
  protects against losing the password. It does not protect against losing both, against someone who has the key (it is as strong as the password
  and should be stored apart from the backup file), or against a weak password being guessed (the key is a second way in, not a second lock).
- **What a backup never holds.** Tokens of accounts, the plain value of any secret, and environment variables that look like credentials (their names
  are reported). Clone addresses lose any user name or token.
- **Trust is never restored silently.** Trusted projects and credential grants are listed and applied only on the person's explicit decision, so a
  backup cannot make a project trusted on a new machine.
- **A hostile archive.** The reader refuses files over 256 MiB, more than 512 sections and section names that are not plain; sections must match their
  SHA-256; a restore writes only the documents it knows by name, inside the data folder, and a profile id that could leave it is refused.
- **Scheduled backups.** The secrets of an automatic backup are sealed like any other, under a password the person chose for them. It is kept in the
  system's credential store (namespace `backup-password`) and never in a file, and it must pass the same strength check. Without it the backup leaves
  the secrets out and its notes say so. There is no code path that writes a secrets section unsealed, so a destination in a synced folder never
  holds plain secrets. A destination that is missing is never created, so an unmounted disk does not collect backups in its mount point.
- **Undo.** Before a restore writes, the files it will replace are copied to `restore-points/` (mode 0700), and the current secrets are sealed there under
  a random key that is kept in the credential store and nowhere else. A restore that is interrupted is rolled back at the next start.

## Threat model

What the app protects, from whom, and what it assumes. It is deliberately short; each line points to where the detail is.

**Assets**

- Personal access tokens of hosting accounts, and the secrets the user stores (the system's credential store; [hosting](./hosting.md)).
- The user's source code and Git repositories, including uncommitted work.
- The integrity of what the app runs: its own updates, language servers and formatters, project scripts.

**Who the app does not trust**

| Source | What it could try | What stops it |
| --- | --- | --- |
| A repository the user opens | run scripts, language servers, agent instructions, or programs named in its `.git/config` and hooks; read secrets and tokens | workspace trust: nothing runs and no credential is handed out until the user trusts the project ([hosting](./hosting.md#who-may-receive-a-stored-secret-workspace-trust)) |
| An extension | reach the network, processes or files without being asked | extensions ask `Host`, which answers by capability and trust; requests are limited to the open repository ([extensions](./extensions.md#trust-and-capabilities)) |
| A hosting service or a network attacker | receive a token on the wrong host, read it in transit, redirect a request | https only (loopback excepted), no credentials in addresses, redirects only within the same origin ([transport security](./hosting.md#transport-security-transport)) |
| A model service | receive secrets or code that should stay local | diffs are redacted before they are sent; the key is in the system's credential store |
| A page shown in the built-in browser | run scripts, lead to another program | the web view has no bridge to the app, and follows `http` and `https` addresses only |
| Another device on the network, while mobile access is on | read conversations, or make an assistant run commands | off until switched on; TLS with a certificate the phone pins; a 256-bit secret, compared before any request; only listed projects can be named ([mobile access](./mobile.md)) |
| A malicious or tampered update | replace the app | updates are checked before they are installed ([updates](./updates.md)) |
| A dependency with a vulnerability | whatever the vulnerability allows | the checks above; `unsafe` is denied in the workspace; sources are limited to crates.io |

**Browser sign-ins.** So that they survive a restart, the built-in browser stores session cookies on disk for up to seven days, in
WebKit's cookie store beside the lasting ones, protected by the user's account only ([persistence](./persistence.md#sign-ins-of-the-built-in-browser)).

**Mobile access.** Whoever holds the pairing code can do with conversations what the user can, including allowing a command. With the separate switch for
terminals, off until used, it can also type into shells as the user ([terminals](./mobile.md#terminals)). A lost phone
is cut off with Settings → Mobile → Unpair all phones.

**Assumptions.** The user's account on the computer is not compromised: an attacker who can read the user's Keychain or run code as the user is out
of scope. Tokens carry the permissions the user gave them; the app asks for what it needs and says what is missing.

**Known gaps:** the Linux and Windows archives have no system code signature, so their updates rest on the publisher's signing key, which
the repository owner has to set up ([updates](./updates.md#linux-and-windows)); the fuzz tests are not coverage-guided.
## Starting an assistant

No assistant process starts in a project the user has not trusted: a message is held in its box until the project is trusted, and an
automation reports it instead. A linked worktree of a trusted repository counts as trusted when both ends of the link agree. A mode
that acts without asking ("Full access") is shown in the warning color and confirmed once per project (`full_access` in `trust.json`);
revoking trust forgets the confirmation.
