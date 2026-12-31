# Commit messages

The sparkle button beside the commit description writes a message from the diff of the **ticked** files. Nothing is committed by generating.

```text
 ✦ click
   │ Workspace::generate_commit_message  (commit.rs)
   ▼
 background thread
   ├─ ws_git::diff_files(root, ticked_files)         build the diff
   ├─ diff ≤ token limit?  ── yes ─► one request
   │                       └─ no  ─► split per file  → summarize each → merge in a last request
   ▼
 ws_commitgen::generate(&config, &instructions, &diff)  →  Message { summary, description }
   ▼
 fills the Summary and Description fields (only if the project is still the same one)
```

## When no message can be written

Every commit the app writes a message for (a turn's work, **Commit & push**, an empty commit box, a phone's approval, moving work between threads) is refused when the source gives none: a missing key, a revoked sign-in, a service error. Nothing is committed or pushed, the files stay as they are and a notification gives the reason. There is no stand-in message.

## Who writes

**Write with** in the settings chooses between the two sources (`source` in `commit.json`):

- **API key** (default): the chat API request below.
- **AI agent**: an agent of the app that is switched on and has `Provider::writing_arguments` (Claude Code, Codex). `agent` names it; empty means the default agent. `agent_models` keeps the model chosen for each agent, passed as `--model`; without one Claude Code writes with Haiku and Codex with its built-in default. `crates/ui/src/workspace/commit_agent.rs` runs it once per request (`ws_commitgen::generate_with_agent`), with the diff on its input, in the data directory rather than the project, without saving a session or offering a shell, and signed in as the account new conversations use. Credentials are hidden and large diffs are split as for the API. A request is given up after 120 seconds.

## Where it lives

The library is the `ws-commitgen` crate (`crates/commitgen/`). It belongs to the app, not to an extension: the commit box button is in `crates/ui/src/workspace/commit_box.rs` and the settings dialog in `crates/ui/src/commit_settings.rs`.

| File | Role |
| --- | --- |
| `config.rs` | `Config`, the `commit.json` file; `DEFAULT_MODEL`, `MODELS`, `TOKEN_LIMITS`, `LANGUAGES` |
| `prompt.rs` | `system_prompt`, `estimate_tokens`, `split_diff`, `parse_message` |
| `client.rs` | `generate`: the chat API request |

## Configuration

- Settings live in **`commit.json`** in the data directory (mode `0600` from creation). The **API key is not in it**: it is kept in the system credential store (`ws_hosting::TokenStore`, the macOS Keychain) under `commit:api-key`, and the file holds only the reference `api_key_ref`. A key an earlier version wrote into the file moves to the store on the first start and is removed from the file; if the store refuses it, the file is left as it was so the key is not lost. The key is read on demand (opening the settings, generating a message), never at startup. The first start without that file imports
  the values of an earlier `~/.opencommit` file once and never reads it again. `GCODE_DATA_DIR` moves the file for scratch runs.
- The **commit instructions** are in `preferences.json` (`commit_instructions`: `None` is the built-in text, `Some("")` none at all).
- Any OpenAI-compatible service works. A `provider` key written by an earlier version is ignored.
- **Push after commit**: the commit button runs `git push` right after committing.

## Credentials in the diff

Before a request is sent, the diff is scanned for likely credentials (`ws_activity::scan_diff`): key and token shapes, private key blocks, `password = value` assignments, passwords in URLs, and the content of sensitive files such as `.env` or `*.pem`. When something is found nothing is sent: a dialog lists the kind and the place (file and line, never the value) and offers **Cancel**, **Leave these files out** (they are unticked in the commit box and the request is made again), or **Send with values hidden**. `generate` hides the values (`redact_diff`) in every case, so even a caller that skips the review cannot send them. The activity log and crash reports go through the same rules (`ws_activity::redact_text`). A key header written inside quotes (a scanner's own patterns, a self-test) is text about a key and is not asked about, and a line carrying `credential:allow` is a known stand-in that is not asked about either (its value is still hidden in what is sent). Detection is by shape, so it is a safety net and not a guarantee.

## Generate button while a request runs

The sparkle button of the commit box shows only a loader while a message is being written, and a click does nothing. Cancelling is offered only after the request has run for 10 seconds (`CANCEL_OFFER_DELAY` in `crates/ui/src/workspace/commit_box.rs`): then the loader gives way to the cancel button (an X). A fast request therefore never flashes a cancel button. Issue #9 requires that cancellation exists; this rule only decides when it is shown. Do not show the cancel button from the start of a request.
