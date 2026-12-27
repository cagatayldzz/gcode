# Language

English for all project-owned identifiers, comments, UI text, logs, tests, docs and scripts. Conversation may use the user's language.

# Formatting

2 spaces, LF, final newline (EditorConfig and `rustfmt.toml` match). Run `cargo fmt --all` after Rust changes. In Rust, one blank line after imports and between items.

# Code comments

Write an English explanation immediately above every new Rust item, including traits, trait methods, implementations, functions, types and constants. Use doc comments for documented items and regular comments for implementation blocks. Add comments above new or changed logic blocks to explain their purpose and the reasoning behind state, event handling and other decisions. Update existing comments when behavior changes. Review the diff for missing explanations before finishing.

# Layout

The product's name is written in `product.toml` only; code, scripts and workflows read it from there (`ws-product` in Rust, `scripts/lib/product.sh` in shell). Never write the product name in code, identifiers, file names or tests: crates and types are named without it. The exceptions are the folders of the apps, `apps/gcode-desktop`, `apps/gcode-ios` (Swift, outside the Cargo workspace; see `docs/mobile.md`) and `apps/gcode-chrome` (the Chrome extension, outside the Cargo workspace; see its README). The other exception is the name shown by the Chrome extension (`manifest.json`, `popup.html`), which Chrome reads as it is.

One language per file: never write shell, AppleScript, SQL or any other language inside a Rust string. Put it in its own file (`.sh`, `.applescript`…) next to the code that uses it, build it in with `include_str!` when the program has to carry it, and run that file. Test doubles of external programs are files in the package's `tests/fixtures/`.

Workspace: `apps/*` (executables), `crates/*` (libraries). An executable that only serves one library is in its `src/bin/`. Dependencies: `apps/gcode-desktop` → `app` → `ui` → `terminal`, `git`, `storage`, `index`. Keep `apps/gcode-desktop` a thin entry point; put application logic in `crates/*`. `terminal`, `git`, `storage` and `index` never depend on the interface. No `unsafe` (`unsafe_code = "deny"`). Update `docs/` when architecture changes (crate boundaries, window layout, files in the data directory).

# Workflows

Name every GitHub Action by its major version tag (`actions/checkout@v7`), never by a commit hash. This is settled: do not propose
hash pinning.

# Interface

Use GPUI Kit (`gpui-kit`) and its default icons. Reference: <https://gpui-kit.com/llms-full.txt> ("Coding Guides"); read the relevant part before interface work. It wins over this file for GPUI Kit usage. Prefer the Kit's components, in particular `Dock`, `Editor`, `Diff`, `Empty`, `StatusBar` and `ScrollableElement`, over hand-built ones.

- Kit components over hand-built elements; one shared component per repeated pattern.
- Size tokens (`text_sm`, `rounded_md`, `size_5`, `gap_2`, `small()`), not inline `px(...)`. Pixels only for terminal geometry, window size/placement, platform boundaries, and named constants (`FONT_SIZE`, `LEFT_DOCK_WIDTH`) for pixel-only component APIs. The Kit sizes icons and dock parts in `rem`, so never change the theme's `font_size`; set the text size of the app's own content with `FONT_SIZE` instead.
- Colors from `cx.theme()` or the palette in `theme.rs` (`colors(cx)`), not raw `rgb`/`hsla` (the terminal palette and `theme.rs` excepted).
- Stable ids from identity (paths, panel ids), never list indexes.
- Keep tasks and subscriptions on their owner; do not detach recurring ones. Retained UI text is `SharedString`. Never store `&mut Window`/`App`/`Context`; store handles.
- No state changes or focus requests in `render`; use handlers, `defer`, `defer_in`.
- One command = one `Action` shared by buttons, menus and keys. Bind keys in `crates/app`.
- Show actionable failures in the UI (a notification), not only logs.
- Speed is a feature: opening a file, switching projects and typing must feel instant. Measure before optimizing (time the step, then the frames after it), never block the interface thread on slow work, and keep dependencies optimized in the dev profile.
- Default to headless verification. Verify as described in "Checks". Only build an app bundle, launch the app, or inspect its UI when the user explicitly requests it. Report visual verification only when performed.

# Issues

Read and change this repository's issues with `cargo run -q -p ws-cli -- issues …` (`help` lists the commands), which uses the account connected in the app, not with the `gh` program.

# Git

Text that goes into a repository or to a hosting service (commit messages, pull request titles and descriptions) is English, describes the change and is never taken from a conversation: not its title and nothing the user typed. It never names an AI assistant as author or helper: no co-author trailers and no "generated with" lines, whatever a tool adds by default.

`git2` for reading state and creating repositories; the `git` program for `clone`, so the user's own credentials apply. Never run a Git command that changes the user's repository (commit, checkout, reset) from the interface without an explicit user action.

# Privacy

Do not commit screenshots or logs that show the user's name, machine name, home path or terminal history. Use a scratch data directory (the `<prefix>_DATA_DIR` variable, prefix in `product.toml`) for any run you intend to show.

# Tests

Rust tests live in the owning package's `tests/` with descriptive names. No inline test modules in production files. Tests that create files or repositories use temporary directories.

# Checks

Before finishing, run `cargo fmt --all -- --check`, then Clippy and tests for the affected packages only (`-p <package>`). Do not run the whole-workspace tests or `bun run check` locally unless the user asks; leave the full run to CI. Commit or push only when the user asks.
