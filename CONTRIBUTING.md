# Contributing

## Set up

On Apple Silicon with macOS 15 or later, install the Xcode Command Line Tools, Rust (the version in `rust-toolchain.toml`), Bun and
Git. Then:

```sh
git clone https://github.com/cagatayldzz/gcode.git
cd gcode
bun install
bun run dev
```

More in [development setup](apps/gcode-web/development/index.md).

## Before you open a pull request

- Follow the [conventions](AGENTS.md): language, formatting, comments, layout and interface rules.
- Put tests in the owning package's `tests/` folder.
- Run the formatting check, and Clippy and the tests for the packages you changed; CI does the full run. `bun run check` and `bun run test` run everything locally when you want that.
- Update `docs/` when crate boundaries, the window layout or the files of the data directory change.
- Do not include screenshots or logs that show a user name, machine name, home path or terminal history. Use a scratch data
  directory (the `GCODE_DATA_DIR` variable).

## Commits and releases

Commit messages and pull request titles are English, describe the change and follow
[Conventional Commits](https://www.conventionalcommits.org): `feat:`, `fix:`, `docs:`, `chore:` and so on. They decide the next version,
and the changelog of each [release](https://github.com/cagatayldzz/gcode/releases) is written from them.

## Where things are decided

Planned work is in the [issues](https://github.com/cagatayldzz/gcode/issues), labelled `[P1]` to `[P3]` in their titles. How the
program is put together is described in [docs/](docs/index.md).

Report security problems as [SECURITY.md](SECURITY.md) says, not in a public issue.
