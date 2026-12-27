# Hosting & accounts

`ws-hosting` knows three services — **GitHub**, **GitLab** and **Azure DevOps** — and nothing about the interface.

## Types

```rust
pub struct Account { /* service, host, organization, user name, issue: Option<String> */ }
pub struct Accounts { items: Vec<Account> }           // accounts.json
pub trait TokenStore: Send + Sync { /* get, set, delete */ }
pub struct KeychainStore { /* the macOS Keychain through `security` */ }
pub struct MemoryStore(/* tests */);

pub fn verify(connection: &Connection) -> Result<String, String>;
pub fn repositories(connection: &Connection) -> Result<Vec<Repository>, String>;
pub fn pull_requests(connection: &Connection, repository: &RepoRef) -> Result<Vec<PullRequest>, String>;
pub fn create_pull_request(connection: &Connection, repository: &RepoRef, new: &NewPullRequest) -> Result<PullRequest, String>;
pub fn repository_request(connection: &Connection, repository: &RepoRef, method: &str, path: &str, body: Option<Value>) -> Result<Value, String>;  // what an extension may ask: that repository only
pub fn rename_repository(connection: &Connection, repository: &RepoRef, new_name: &str) -> Result<String, String>;  // the name it has afterwards
pub fn current_name(connection: &Connection, repository: &RepoRef) -> Result<String, String>;                        // the name it has now (follows GitHub's redirect)
pub fn renamed_url(url: &str, old: &str, new: &str) -> Option<String>;                                             // the same remote form, new name
pub fn verify_permissions(connection: &Connection, repository: &RepoRef, clone_url: &str) -> PermissionReport;
```

A `Connection` is an `Account` plus its token. `RepoRef` says which repository a remote URL names; `web_repository(url, accounts)` finds the
page for **View on …**, using an account to recognize a self-hosted host.

## Credential stores

`KeychainStore` is the system's store: the Keychain through `security` on macOS, the Windows Credential Manager, or a Linux Secret Service
(both through the `keyring` crate, as bytes, which keeps a piece of a stored file within Windows' entry size). There is no file
fallback: when no store is available, saving returns the reason.

## Exports, private copies and memory

A secret export is a `.env` file (text values), a plain JSON bundle, or an encrypted bundle: the bundle sealed with XChaCha20-Poly1305
under a key that Argon2id derives from a password (`ws_hosting::secrets_vault`; the cost parameters are authenticated and bounded when a
file is read). Exports are written atomically and readable by the user only. A file secret reaches programs as a private copy
(`secret-files/NAME/`, directory `0700`, file `0600`), removed when the secret is removed or renamed. Values read from the Keychain stay in
memory for at most 15 minutes and are read again when the list file changes.

## Where secrets live

| What | Where |
| --- | --- |
| The account (service, host, organization, user name) | `accounts.json` in the profile |
| The personal access token | the **macOS Keychain** (`security` program) — never a file, never a log |
| A non-default profile's tokens | Keychain entries prefixed with the profile id (`KeychainStore::new(namespace)`, `Accounts::keychain`) |

Tokens reach the Keychain through the **standard input of `security -i`**, never through a command line. Everything that touches the network or
the Keychain runs on a background thread.

## Who may receive a stored secret (workspace trust)

Stored secrets (Settings → Secrets) are **denied by default**. A process receives one only when both hold, per profile (`trust.json`, `ws_storage::Trust`):

1. the project it starts for is **trusted** (the *Trust This Project* command, or the prompt when a project script runs), and
2. a **grant** covers the start: a secret, the project (`None` = every trusted project) and the kind of process (`None` = every kind: shell, script, agent).

`Workspace::credential_environment` builds each terminal's environment from `ws_hosting::granted_secret_environment`; the Keychain is not read at all when
nothing can be granted. Taking trust back (*Revoke Trust for This Project*) removes the project's own grants; deleting or renaming a secret removes or moves
its grants. Untrusted projects cannot run project tasks or manifest scripts, and the agent instructions of their config folder are not sent to agents.
Trust also covers the project's language servers and formatters and the capabilities extensions need (see extensions). Where to see and change it:
**Settings → Trust** lists the
trusted projects with the secrets each may receive, a button to take a project's trust back and one to remove the grants made for that project alone. The access
menu of a secret (Settings → Secrets) uses checked menu items for its grants. Grants for every project stay in the Secrets menu. Terminals keep the inherited
environment, but agent sessions start without credential-like variables (see terminal).
Trust also covers Git (`ws_git::set_trusted_projects`, fed from the same list). A repository brings its `.git/config` and hooks with it, so
in an untrusted project every `git` the app starts replaces each setting that names a program (file system monitor, filters, diff and
merge drivers, SSH command, signing program, credential helpers, configured hooks) with the user's own value or nothing, turns
`.git/hooks` off, names the standard transport programs, and refuses to update submodules. A connected account's token is not given to
it either: push, pull and fetch use the user's own Git login. In every project the token is offered only to the server it was chosen for,
so a `pushurl` or a redirect to another server receives nothing. In a trusted project the repository's hooks run with the command, and can
read the token a push was given.
Language servers keep their separate per-project approval. The command line tool's `secrets run` is a deliberate command by the user and is not filtered.

## Transport security (`transport`)

Every request that carries a credential (a hosting account's token, the commit message service's key) goes through `ws_hosting::transport`:

- the address must be **https**; plain **http is accepted only for a loopback address** (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`), so a service or a local model on this computer keeps working. A LAN address over http is refused;
- an address with a **user name or password** in it, an unknown scheme (`ftp:`, `file:`, `javascript:`) or no host is refused, and the message never repeats the query or the password;
- the agent **does not follow redirects by itself**. `transport::send` follows one (up to 5) only to the **same origin** (same scheme, host and port; http may upgrade to https on the default ports), and a 301/302/303 repeats as a `GET` without the body. A redirect to another address fails with a message that says the credential was not sent: an HTTP library only strips `Authorization` on a redirect, so a header such as GitLab's `PRIVATE-TOKEN` would otherwise reach the other host.

The commit message service (`ws_commitgen`) checks its address before any work is done and sends through the same function.

## Asking the services less (`traffic`)

Every request goes through `crates/hosting/src/traffic.rs`, so the app does not ask twice and does not run into a service's rate limit:

| What | How |
| --- | --- |
| One agent | connections are reused, not opened per request |
| Reads are kept | an answer is used for 60 s; after that it is asked again with its `ETag` (GitHub does not count a `304` against its limit) |
| Identical reads at once | the second waits for the first and takes its answer (opening a project asks for the repository's name from several places) |
| Changes | a `POST`/`PATCH`/`PUT` makes what was read for that account stale |
| Refresh by the user | `Connection::expire()` (the pull request **Refresh** button, **Check again** on an account) |
| Rate limit | `429`, `Retry-After`, or `X-RateLimit-Remaining: 0` (GitLab: `RateLimit-…`) leave that host alone until its reset; the error says when, and the last answer is shown meanwhile. A `403` for a missing permission is not taken for a limit |

Keys include the token (a fingerprint, in memory only), so a replaced token never gets another's answers. The update check of `ws-updater` keeps its
answer for 10 minutes, and 15 minutes after GitHub refused it for its rate limit. Each request, with whether it was sent, kept or revalidated, is in the activity log.

## Credentials for Git

For `clone`, `push`, `fetch` and `pull` of an HTTPS remote, `connections::credentials_for_repository` finds the account for the remote's host
and gives the `git` program the user name and token **through environment variables** read by a one-command credential helper
(`ws_git::CREDENTIAL_HELPER`):

```text
 WS_GIT_USERNAME ─┐
 WS_GIT_PASSWORD ─┴─►  credential helper (one shell command)  ──►  git
                          so they appear in NO command line, file or log
```

If the server refuses the token (HTTP 401/403) the command runs once more with the user's own Git login, and a message names both when both
fail. SSH remotes keep the user's keys. Self-hosted GitHub Enterprise and GitLab are reached by naming the host; Azure DevOps uses the
organization. `Credentials` redacts the token from `Debug` output.

## A refused token marks its account

```text
 push / pull / fetch error contains  TOKEN_REFUSED     ┐
 pull request refused  (PullRequestEvent::Refused)      ├─►  Account.issue = "what is wrong"
 connecting finds a permission missing                  ┘         │
                                                                    ▼
                    warning badge on the Settings button  ──► Settings → Git accounts
                                                                    │ "Check again"
                    Workspace::recheck_account ─► verify_permissions (background)
                       asks info/refs?service=git-receive-pack  and creates an EMPTY pull request —
                       neither changes anything ─► clears the issue when fixed
```

## What each service verifies

| Service | Confirms on connect |
| --- | --- |
| GitLab, classic GitHub | the token's **scopes**, so a missing one is named |
| Fine-grained GitHub, Azure DevOps | only **reading** can be tried; the interface says pushing and pull requests were not checked |

## Errors

Requests fail with `HostingError`: a `kind` (`Auth`, `Permission`, `NotFound`, `RateLimited`, `Network`, `Invalid`, `Other`) and a message
that is complete on its own. Code decides by the kind, never by the text; `advice()` names what the user can do, `user_message()` is the
message with that advice (once: not when the message already points to Settings), and `is_credential_problem()` marks an account. Every
place that shows a hosting failure uses `user_message()`. It converts into a `String` for the boundaries that only show errors (the
command line). The extension host passes the text on and answers `Host::credential_refused()`, so a panel can offer the account
settings by the kind of the failure, not by its wording.

The same statuses give the same kinds on every service (`tests/provider_contract.rs` runs 401, 403, 404, 422, 429, 500 and an unreachable
host against GitHub, GitLab and Azure DevOps).

## What each service can do

`Provider::supports(Capability)` says what the app can do with a service, and `Provider::require` refuses a feature a service lacks, by
name and before any request ("Using reviews with GitLab is not available yet."). New code asks it instead of matching on the provider.

| Capability | GitHub | GitLab | Azure DevOps |
| --- | --- | --- | --- |
| Repository lists, pull requests, renaming a repository | ✓ | ✓ | ✓ |
| Reviews and checks | ✓ | | |
| Workflow runs and logs | ✓ | | |
| Branch protection | ✓ | ✓ | |
| Sign in in the browser (device flow) | ✓ | | |
| Project boards (GitHub Projects) | ✓ | | |

Settings → Git accounts lists, under each account, what works with its service and what does not. The pull request dialog asks the
service beforehand whether the token may open one and says which permission is missing, and the review dialog does the same before a
verdict can be sent. The extension host does the same for issues and pull requests
(`write_access`: an issue without a title and an empty pull request, which the service refuses either way; on Azure DevOps with
`validateOnly`). A panel can explain a refused action and not send it. The answer is kept for 10 minutes when everything is allowed,
otherwise for 1 minute, and **Check again** drops it. Whether a token may rerun or cancel a workflow run cannot be asked without doing it, so the confirmation names the
permission it needs. `repository_boards` reads GitHub Projects with
the two queries in `crates/hosting/src/queries/`; a token without the `read:project` permission is answered with that sentence. A
panel reaches it through `Host::boards`, for one issue with its status or for the whole repository. Boards are read only.

## GitHub Actions

`workflow_run_page` (paged like the other listings), `workflow_run`, `workflow_jobs`, `job_log`, `job_log_page`, `rerun_workflow_run`,
`rerun_workflow_job` and `cancel_workflow_run`; other
services answer that runs are not available. A log is read up to `LOG_LIMIT` (512 KiB, the end is kept) and passes through
`ws_activity::redact_text`. GitHub answers a log request with a redirect to a signed address on another host: it is followed once and
without the token. **GitHub: Show Workflow Runs** in the command palette opens the dashboard (runs, jobs, log, and rerun or cancel after
a confirmation).

## Reviewing a pull request

`review_status` reads a GitHub pull request's head commit, each reviewer's latest verdict (a plain comment does not undo an approval)
and the check runs and commit statuses of the head commit. `Outcome` sorts each into pending, passed, failed or incomplete, for the
desktop app and the phone alike. `submit_review` sends Approve, Request changes or Comment with optional line comments, always
against the commit that was read: the head is compared first, because the service accepts an approval of an older commit, and a pull
request that moved is refused with an error that tells the user to refresh. Asking
for changes without a message is refused before anything is sent. **GitHub: Review Pull Request** (command palette) asks for the number,
shows both, and sends only after a confirmation.

`pull_request_diff` builds a patch from the files of the pull request (binary and very large ones are only named) and reads the
inline comments, marking those the diff has moved past as outdated. A comment is added by selecting a line in the diff, or typed as
`path:line comment` (`LineComment::parse` refuses paths that leave the repository); removed lines go on the left side. If the pull
request's commit changes on reload, unsent line comments are dropped. Only GitHub is supported; GitLab and Azure DevOps say so.

## Device authorization

`start_device_flow` and `poll_device_flow` implement GitHub's device flow: the service gives a short code and an address, the user
approves there, and polling returns the token (`Poll::{Pending, SlowDown, Token, Denied, Expired}`). It needs the client id of an OAuth
app, which the caller supplies; no app is registered by this project, so the Connect Account dialog does not offer it yet and still
takes a personal access token. A token that comes out of the flow is stored in the Keychain like any other.

## Renaming a repository

`rename_repository` uses `PATCH /repos/{owner}/{repo}` (GitHub), `PUT /projects/{id}` with a name and a path (GitLab) and `PATCH …/_apis/git/repositories/{repo}`
(Azure DevOps), and returns the name the service ended up with. `renamed_url` then rewrites the project's remote address in whatever form it
has (`https`, `ssh://`, `git@host:…`, with or without `.git`). The interface does not offer renaming at present.

## Pull requests in the interface

`Workspace::load_pull_requests` lists open PRs for the branch menu (state `PullRequests::{Idle, Loading, Failed, Loaded}`);
`PullRequestForm` creates one, and the repository's default branch comes from `default_branch`. The branch must be published first.

## Requests of extensions

An extension's script (see [Extensions](./extensions.md#the-script)) reaches a service only through `repository_request`: the path must continue the
open repository's API path (`/repos/{owner}/{name}` on GitHub, `/projects/{path}` on GitLab, `/{project}` on Azure DevOps, where only
`/_apis/wit/…`, the work items, can be reached; `repository_api_path`), the method is one of `GET`/`POST`/`PATCH`/`PUT`/`DELETE`, and `..`, `//`,
`#` and spaces are refused, and `%` after the app's own prefix. Work item changes are sent as `application/json-patch+json`. The account's token is added here, so the script never sees it,
and the request goes through the same cache, rate-limit handling and activity log as the app's own.

## Issues for GitHub, GitLab and Azure Boards (`ws-tracker`)

The Inbox and the command line both use the tracker.

`ws-tracker` also lists and reads pull requests (GitHub and GitLab; comments and state changes through `on_pulls()`). It does with issues what `gh issue` does, for the three services, and knows nothing of the interface or the Keychain. A `Tracker` is made from a
`Service`, the repository's API path and a `Requester` (one method: a request below that path, signed in by the caller). The Inbox and the command line tool implement the
`Requester` with `repository_request`, so both reach only the repository they were given.

| Operation | GitHub | GitLab | Azure Boards |
| --- | --- | --- | --- |
| list (state, assignee, author, labels, milestone, text) | `/issues`, pull requests left out, up to 10 pages | `/issues`, every filter on the server | WIQL, read in batches of 200 |
| view, comments | `/issues/N`, `/comments` | `/issues/N`, `/notes` without system notes | work item, `workItems/N/comments` |
| create, edit | one `POST`/`PATCH`; labels and assignees are the current ones with the changes applied | `add_labels`/`remove_labels`, `assignee_ids` (members are looked up by name) | JSON Patch; tags and the single assignee likewise |
| close, reopen | `state` with `state_reason` (`completed`, `not_planned`, `duplicate`, `reopened`) | `state_event` | tries `Closed`, `Done`, `Resolved` and `Active`, `To Do`, `Committed`, `Approved`, `New` |
| comment, edit, delete a comment | yes | yes | yes |
| lock, unlock | yes (with a reason) | `discussion_locked` | not available |
| delete an issue | not available: GitHub deletes only through GraphQL | yes | yes (recycle bin) |
| labels, milestones | list, create (labels), delete (labels), create, edit and delete milestones | the same | tags (list, delete), iterations (list) |

What a service cannot do is answered with a message that says so, never with a silent no-op. The text search of a GitHub list is made on the answer, since
that list has no search of its own. `repository_request` lets a name with a space reach the service as `%20` (a label, a milestone), and still refuses an escape that
decodes to a dot, a slash, a backslash, a percent sign or a control character.

## Issues from the command line

`ws-cli issues COMMAND` is what an agent or a script uses **instead of the `gh` program**; no other tool or token is involved, only the account connected in Settings → Git accounts.
`list`, `view [--comments]`, `create`, `edit`, `close [--reason] [--comment]`, `reopen`, `comment [--edit ID | --delete ID]`, `lock`, `unlock`, `delete --yes`, `assignees`,
`label list|create|delete` and `milestone list|create|edit|delete` all take `--repo PATH` and `--json`; `ws-cli issues help` lists the flags. The text of an issue or comment comes
from `--body` or `--body-file FILE` (`-` is the standard input). Deleting asks for `--yes`. The logic is `ws_cli::issues`: the remote of the folder (`ws_git::remote_url`)
picks the account of the last used profile that serves its host, with its token from the Keychain, and every request goes through `repository_request`. The command line tool
does not ask for workspace trust: running it is the user's own deliberate act, like `secrets run`. Without a connected account, or with a token that lacks the permission, the
error says what to fix in Settings → Git accounts. Lists are cut at `--limit` (100 by default).
