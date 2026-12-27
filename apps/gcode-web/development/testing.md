# Testing

```text
 crates/<crate>/tests/*.rs      Rust tests — never inline in production files
 scripts/tests/*.sh             shell tests for scripts and workflows
```

## Principles

- Tests live in `crates/<crate>/tests/` with descriptive names that read as a sentence.
- Tests that create files or repositories use **temporary directories** (and remove them).
- Tests that touch the data directory use temporary directories; `GCODE_DATA_DIR` overrides the location.
- Plain-Rust crates are tested **without a window**; that is why logic is kept out of `ui` whenever it can be.

## By crate

| Crate | Style | Examples |
| --- | --- | --- |
| `terminal` | Runs **real programs** (`/bin/sh -c …`) through a PTY | key/mouse encoding tables, scrollback search, session lifecycle |
| `git` | **Real repositories** in temporary directories, including a bare `origin` with two clones | pulls (fast-forward, diverged, conflicting), publish, stash Leave/Bring, revert, cherry-pick, amend |
| `storage` | Temporary data directories | atomic writes, `.bak`/`.corrupt` recovery, profile files |
| `index` | Generated trees | fuzzy ranking, `.env`/`.gitignore`/Dockerfile runs, saved index validity |
| `hosting`, `updater`, `version` | Pure parsing and fakes (`MemoryStore`) | token scopes, diff splitting, release parsing, checksum matching |
| `ui` | **Headless**: plain-data modules and the Kit's `test-support` | window render, syntax roles, terminal layouts, explorer rows, project search |

### A Git test, as a pattern

```rust
// crates/git/tests/remote_workflow.rs
#[test]
fn pull_merges_when_both_sides_have_new_commits() {
  let remote = Remote::new("diverged");                  // bare origin + `mine` + `other` clones
  commit_file(&remote.other, "b.txt", "b", "teammate");
  git(&remote.other, &["push"]);
  commit_file(&remote.mine, "c.txt", "c", "mine");
  ws_git::fetch(&remote.mine, None, |_| {}).unwrap();

  ws_git::pull(&remote.mine, None, |_| {}).unwrap();

  let sync = ws_git::summary(&remote.mine).unwrap().sync.unwrap();
  assert_eq!((sync.ahead, sync.behind), (2, 0));         // my commit + the merge commit
}
```

The test drives the library exactly as the interface does, then asserts both the **repository state** and the **user-visible numbers**.

## The window render test

The window tests (`crates/ui/tests/window_render/`, one file for each feature) open and draw the **real window headlessly** (GPUI Kit `test-support`). A panic while building or
drawing the interface — which would crash the app at launch — fails `bun run check`. **Add a case there when a change touches what the first
window draws.**

### Fixtures

- A test that needs a project writes it into a `tempfile::tempdir()` and points `<prefix>_DATA_DIR` at another one; the window tests take
  turns on that variable (`scratch_data_dir`).
- Large fixtures are built in the test (`crates/git/tests/large_repository.rs`: 3,000 files, 300 commits), never committed.
- External programs are test doubles in the package's `tests/fixtures/` (`crates/process/tests/fixtures/*.sh` for the process runner);
  they are run by the shell, so they need no file permission. Tests that need a Unix shell are `#![cfg(unix)]`.
- Time limits in tests are many times what a laptop needs: they catch a quadratic walk or a wait on the interface thread, not a slow
  runner.

### A test that fails: flaky or a regression?

1. Run it again alone (`cargo test -p <package> --test <file> <name>`). A test that fails the same way twice is a **regression**.
2. A test that passes alone and fails in the full run shares something: the data-directory variable, a port, a clock. Look for what it
   shares before anything else.
3. A test that fails once in many runs with no code change is **flaky**. Do not rerun until it is green and do not add a retry: find the
   race (a sleep that should wait for a condition, a real clock that should be the test clock) and fix it, or delete the assertion that
   cannot hold. Open an issue labeled `flaky` with the failing output if it cannot be fixed in the same change.
4. Time-bound tests: if only the time assertion fails, run the benchmark (`bun run benchmark`) and compare it with the
   [recorded baselines](./performance.md#recorded-baselines). A case over its budget is a regression; one within it on a quiet machine
   is a noisy runner.

CI re-runs only jobs that never got a runner (`retry.yml`); a failing test is never retried automatically.

## Window state tests

Beside the render test, the window tests (`crates/ui/tests/window_render/`) drives the real window through what a user does and checks the state, not the
pixels: switching projects (tabs of each project kept, an unsaved edit still unsaved on return and written only by Save, nothing written
while a project is away) and a search that is still waiting when the project changes. The rules those depend on are plain data and have
their own tests: `job_scope.rs` (where a finished job lands), `job_board.rs` (owner, progress, superseded, cancelled, shutdown),
`project_state.rs` and `close_order.rs`.

## Visual baselines

`ws-visual-check` compares a screenshot with a baseline kept for each platform, because every system draws text and shadows its own way:

```sh
# Save the baseline of this platform (once, then after a change of the look that was meant), and review the image before committing it.
cargo run -q -p ws-visual-check -- baseline tests/visual/baselines welcome shot.png --update
# Check a new screenshot; a difference leaves the screenshot and an image that marks the changed pixels in red under ./visual-failures.
cargo run -q -p ws-visual-check -- baseline tests/visual/baselines welcome shot.png
```

The check passes when at most 0.1% of the pixels differ by more than 2 in any color channel (`--ratio`, `--channel` change that). A
missing baseline fails: a screenshot with nothing to compare to proves nothing. Take the screenshots only on the reference platforms of
each baseline (macOS, Linux, Windows), with a scratch data directory, a fixed window size and the theme named in the file name, and keep
screenshots that show a name, a machine name or a home path out of the repository. Capturing a window needs the app to run, so it is done
by hand with `ws-capture`; no baseline is committed yet.

## Syntax tests

`crates/ui/tests/syntax_highlighting.rs` registers the languages and asserts that tokens use the theme's semantic colors in **both** light
and dark themes:

```rust
for (token, role) in [("fun", "keyword"), ("greet", "function"), ("String", "type"), ("// Says hi.", "comment")] {
  let offset = source.find(token).unwrap();
  let expected = theme.style(role).and_then(|style| style.color).unwrap();
  // the highlighted style at `offset` must carry `expected`
}
```

## Shell tests

`scripts/tests/` covers version stamping, release notes, packaging, and workflow guarantees. `scripts/tests/run.sh` runs them all; `bun run
check` and CI both do.

## Generated input, coverage and races

Tests named `*_fuzz.rs` feed generated input (with [proptest](https://proptest-rs.github.io/proptest/)) to the code that reads text the
app did not write: language server frames, addresses and edits, patches, conflict markers and model answers. A normal run tries 256 cases
each; the weekly **Quality** workflow tries 50,000. A failing case is saved as a `.proptest-regressions` file with its seed: commit it
with the fix, and every later run tries it first. `PROPTEST_CASES=50000 bash scripts/ci/test-workspace.sh core fuzz` does the same locally.

The same weekly workflow also measures line coverage of the core packages (`test-workspace.sh core coverage`, with `cargo-llvm-cov`); the
table is in the run's summary and the `coverage.lcov` artifact has the detail. Concurrent saves and stale versions are tested in
`crates/storage/tests/files.rs`.

## What runs where

| Where | What |
| --- | --- |
| `bun run check` | shell tests, `cargo fmt --check`, clippy (warnings are errors), tests |
| CI `lint` (Linux) | shell tests, format and clippy of the plain-Rust crates |
| CI `test` (Linux) | tests of the plain-Rust crates |
| CI `interface` (macOS) | tests of the full workspace, including the headless window render test |
| Desktop release (Linux, Windows) | terminal, credential store, clipboard, key bindings, and whether the app starts; see the [platform guide](../guide/platforms.md) |
| Quality, weekly | line coverage, 50,000 generated cases per fuzz test, and the benchmarks against their budgets |
| Release workflow | the whole workspace's clippy and tests on the release runner |

For routine changes: `cargo check --locked -p <package>` and `cargo test --locked -p <package>`, then `bun run check`. None of it bundles or
opens gCode.
