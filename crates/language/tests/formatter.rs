//! Checks formatter selection (the project's own first, approval-gated) and running a formatter program.

use std::{fs, path::PathBuf};
use ws_language::{find_formatter, Formatter};

/// A formatter that runs one of the stand-in programs in `tests/fixtures`.
fn fixture(name: &str) -> Formatter {
  let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
  Formatter { program, args: Vec::new(), folder: std::env::temp_dir(), project: false }
}

#[test]
fn a_formatter_program_gets_the_text_and_gives_back_the_result() {
  assert_eq!(fixture("shout.sh").format("let a = 1;\n").unwrap(), "LET A = 1;\n");
}

#[test]
fn a_formatter_that_fails_gives_its_own_message() {
  assert_eq!(fixture("refuse.sh").format("x").unwrap_err(), "syntax error on line 1");
}

#[test]
fn the_projects_prettier_is_used_only_in_an_approved_folder() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
  fs::write(root.join("node_modules/.bin/prettier"), "").unwrap();
  fs::write(root.join(".prettierrc"), "{}").unwrap();
  let file = root.join("src/app.ts");
  fs::create_dir_all(file.parent().unwrap()).unwrap();
  fs::write(&file, "").unwrap();
  assert_eq!(find_formatter(&file, None), None);
  let found = find_formatter(&file, Some(&root)).expect("the project's Prettier");
  assert_eq!(found.program, root.join("node_modules/.bin/prettier"));
  assert!(found.project);
}

#[test]
fn the_projects_biome_beats_prettier_and_needs_its_configuration() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
  fs::write(root.join("node_modules/.bin/biome"), "").unwrap();
  let file = root.join("a.json");
  fs::write(&file, "").unwrap();
  // The program is installed but the project did not configure it.
  assert!(find_formatter(&file, Some(&root)).is_none_or(|found| !found.project));
  fs::write(root.join("biome.json"), "{}").unwrap();
  let found = find_formatter(&file, Some(&root)).expect("the project's Biome");
  assert_eq!(found.program, root.join("node_modules/.bin/biome"));
  assert!(found.args.iter().any(|argument| argument.starts_with("--stdin-file-path=")));
}

/// Checks that the native Bun formatter applies project options to TypeScript buffers.
#[test]
fn typescript_uses_the_approved_projects_bun_formatter() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir(root.join("src")).unwrap();
  fs::write(root.join("bunfig.toml"), "[fmt] # Project formatting\nsemi = false\nsingleQuote = true\n").unwrap();
  let file = root.join("src/app.ts");
  fs::write(&file, "const saved = true;\n").unwrap();
  assert_eq!(find_formatter(&file, None), None);
  // Bun is optional on machines that only build or test the Rust workspace.
  let Some(found) = find_formatter(&file, Some(&root)) else { return };
  assert!(found.project);
  assert_eq!(found.folder, root);
  assert_eq!(found.args, ["fmt", "--no-script", &format!("--stdin-filepath={}", file.display())]);
  assert_eq!(found.format("const label=\"test\";\n").unwrap(), "const label = 'test'\n");
  assert_eq!(fs::read_to_string(file).unwrap(), "const saved = true;\n");
}

#[test]
fn rust_files_are_formatted_with_the_edition_the_manifest_names() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("Cargo.toml"), "[package]\nedition = \"2024\"\n").unwrap();
  let file = dir.path().join("lib.rs");
  fs::write(&file, "").unwrap();
  // Only when `rustfmt` is installed does the file have a formatter.
  if let Some(found) = find_formatter(&file, None) {
    assert_eq!(found.args, ["--emit", "stdout", "--edition", "2024"]);
  }
}
