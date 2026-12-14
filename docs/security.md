# Security

How the project finds, handles and reports security problems. To report one, see [SECURITY.md](../SECURITY.md).

## What is checked, and when

| Check | Where | When |
| --- | --- | --- |
| Known vulnerabilities and yanked versions in `Cargo.lock` (RustSec), and that crates come from crates.io only | `security.yml` → *Dependencies*, rules in `deny.toml` | every push to `main`, every pull request, every Monday |
| Secrets in the whole Git history | `security.yml` → *Secrets* (gitleaks) | the same |
| Updates of crates and of GitHub Actions | Dependabot (`.github/dependabot.yml`), grouped, weekly; security updates at once | weekly |
| Third-party actions pinned to a commit | every `uses:` in `.github` names a full commit SHA, with the version it was in a comment; `scripts/tests/security.sh` fails otherwise | every CI run |
| Lint, tests and the rule that `unsafe` code is denied | `ci.yml` and the workspace lints | every change |

The pinned SHAs are what the version tags pointed to when they were written. Dependabot proposes a new SHA together with its version when an action
is released; read the changes of the action before you merge it.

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

## Threat model

What the app protects, from whom, and what it assumes. It is deliberately short; each line points to where the detail is.

**Assets**

- Personal access tokens of hosting accounts, and the secrets the user stores (the system's credential store; [hosting](./hosting.md)).
- The user's source code and Git repositories, including uncommitted work.
- The integrity of what the app runs: its own updates, language servers and formatters, project scripts.

**Who the app does not trust**

| Source | What it could try | What stops it |
| --- | --- | --- |
| A repository the user opens | run scripts, language servers or agent instructions; read secrets and tokens | workspace trust: nothing runs and no credential is handed out until the user trusts the project ([hosting](./hosting.md#who-may-receive-a-stored-secret-workspace-trust)) |
| An extension | reach the network, processes or files without being asked | extensions ask `Host`, which answers by capability and trust; requests are limited to the open repository ([extensions](./extensions.md#trust-and-capabilities)) |
| A hosting service or a network attacker | receive a token on the wrong host, read it in transit, redirect a request | https only (loopback excepted), no credentials in addresses, redirects only within the same origin ([transport security](./hosting.md#transport-security-transport)) |
| A model service | receive secrets or code that should stay local | diffs are redacted before they are sent; the key is in the system's credential store |
| A malicious or tampered update | replace the app | updates are checked before they are installed ([updates](./updates.md)) |
| A dependency with a vulnerability | whatever the vulnerability allows | the checks above; `unsafe` is denied in the workspace; sources are limited to crates.io |

**Assumptions.** The user's account on the computer is not compromised: an attacker who can read the user's Keychain or run code as the user is out
of scope. Tokens carry the permissions the user gave them; the app asks for what it needs and says what is missing.

**Known gaps:** the Linux and Windows archives have no system code signature, so their updates rest on the publisher's signing key, which
the repository owner has to set up ([updates](./updates.md#linux-and-windows)); the fuzz tests are not coverage-guided.