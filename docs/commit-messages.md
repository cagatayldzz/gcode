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
 ws_ai_agent::commit::generate(&config, &instructions, &diff)  →  Message { summary, description }
   ▼
 fills the Summary and Description fields (only if the project is still the same one)
```

## Where it lives

The library is the `commit` module of the AI Agent extension (`extensions/ai-agent/src/commit/`); the commit box button is in `extensions/ai-agent/ui/commit.rs`.

| File | Role |
| --- | --- |
| `config.rs` | `Config`, the `commit.json` file; `DEFAULT_MODEL`, `MODELS`, `TOKEN_LIMITS`, `LANGUAGES` |
| `prompt.rs` | `system_prompt`, `estimate_tokens`, `split_diff`, `parse_message` |
| `client.rs` | `generate`: the chat API request |

## Configuration

- Settings live in **`commit.json`** in the data directory (mode `0600`; it holds the API key). The first start without that file imports
  the values of an earlier `~/.opencommit` file once and never reads it again. `GCODE_DATA_DIR` moves the file for scratch runs.
- The **commit instructions** are in `preferences.json` (`commit_instructions`: `None` is the built-in text, `Some("")` none at all).
- Any OpenAI-compatible service works. A `provider` key written by an earlier version is ignored.
- **Push after commit**: the commit button runs `git push` right after committing.
