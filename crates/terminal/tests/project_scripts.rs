//! Checks discovery and launch commands for package scripts, Cargo tasks, and Make targets.

use std::fs;
use ws_terminal::project_scripts::{add_tasks, discover, group, Script};

#[test]
fn discovers_package_scripts_with_the_configured_runner_before_consulting_lockfiles() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("bun.lock"), "").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"packageManager":"pnpm@9","scripts":{"dev:api":"node server.js","--version":"bad","name;echo":"one argument","invalid":false}}"#,
  )
  .unwrap();
  let scripts = discover(dir.path()).unwrap();
  assert_eq!(scripts.iter().map(|script| script.name.as_str()).collect::<Vec<_>>(), ["dev:api", "name;echo"]);
  assert_eq!(scripts[0].program, "pnpm");
  assert_eq!(scripts[0].body.as_deref(), Some("node server.js"));
  // The Unix line is asked for by name: `invocation` follows the system the test runs on, and Windows has its own test below.
  assert_eq!(scripts[1].invocation_for(false, "/bin/sh".into()).1, ["-ilc", "exec \"$@\"", "project-script", "pnpm", "run", "name;echo"]);
}

#[test]
fn uses_lockfiles_and_discovers_cargo_and_literal_make_targets() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("package.json"), r#"{"scripts":{"dev":"server"}}"#).unwrap();
  fs::write(dir.path().join("yarn.lock"), "").unwrap();
  fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
  fs::write(dir.path().join("Makefile"), ".PHONY: clean\nclean: \n\tprintf 'ignore: this'\nNAME := value\n%.o: %.c\n").unwrap();
  let scripts = discover(dir.path()).unwrap();

  assert_eq!(
    scripts.iter().map(|script| script.command()).collect::<Vec<_>>(),
    ["cargo build", "cargo check", "cargo test", "make clean", "yarn run dev"]
  );
}

#[test]
fn damaged_package_manifest_produces_a_useful_error() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("package.json"), "invalid json").unwrap();
  assert!(discover(dir.path()).unwrap_err().contains("package.json"));
}

#[test]
fn a_command_of_the_project_runs_as_one_shell_line_and_is_shown_as_that_line() {
  use ws_terminal::project_scripts::Script;
  let script = Script::shell_command("project tasks", "deploy".into(), "bun run build && bun run deploy; echo \"done\"".into());
  assert_eq!(script.command(), "bun run build && bun run deploy; echo \"done\"");
  let (shell, arguments) = script.invocation_for(false, "/bin/zsh".into());
  assert_eq!(shell, "/bin/zsh");
  // The line is one argument of `sh -c`, so the login shell never reads it.
  assert_eq!(arguments, ["-ilc", "exec \"$@\"", "project-script", "sh", "-c", "bun run build && bun run deploy; echo \"done\""]);
}

/// On Windows a script runs through `cmd.exe`, and a name from the manifest cannot add a command to the line.
#[test]
fn windows_runs_scripts_through_cmd_with_quoted_names() {
  use ws_terminal::project_scripts::Script;
  let script = Script::shell_command("project tasks", "deploy".into(), "bun run build && bun run deploy".into());
  let (program, arguments) = script.invocation_for(true, "/bin/sh".into());
  assert_eq!(program, "cmd.exe");
  assert_eq!(arguments, ["/d", "/c", "bun run build && bun run deploy"]);
  let hostile =
    Script { source: "package.json", name: "x".into(), program: "npm", arguments: vec!["run".into(), "x\" & del %TEMP% & \"".into()], body: None };
  let (_, arguments) = hostile.invocation_for(true, String::new());
  assert_eq!(arguments[2], "npm run \"x & del TEMP & \"");
}

/// A project task that repeats a manifest script is listed once, while the same name with another command stays a choice.
#[test]
fn project_tasks_that_repeat_a_manifest_script_are_listed_once() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("package.json"), r#"{"packageManager":"bun@1","scripts":{"check":"lint","dev":"server"}}"#).unwrap();
  let mut scripts = discover(dir.path()).unwrap();
  let tasks = [("check", "bun run check"), ("dev", "bun run dev --open"), ("deploy", "ship"), ("deploy", "ship")];
  add_tasks(&mut scripts, tasks.map(|(name, command)| (name.to_owned(), command.to_owned())));
  assert_eq!(
    scripts.iter().map(|script| (script.source, script.name.as_str(), script.command())).collect::<Vec<_>>(),
    [
      ("package.json", "check", "bun run check".to_owned()),
      ("package.json", "dev", "bun run dev".to_owned()),
      ("project tasks", "dev", "bun run dev --open".to_owned()),
      ("project tasks", "deploy", "ship".to_owned()),
    ]
  );
}

/// A program whose folder is added to `PATH` only in the interactive file of the shell is found, as it is in a terminal.
#[cfg(target_os = "macos")]
#[test]
fn a_script_finds_programs_that_only_the_interactive_shell_file_adds() {
  use std::os::unix::fs::PermissionsExt as _;
  use ws_terminal::project_scripts::Script;
  let home = tempfile::tempdir().unwrap();
  let programs = home.path().join("programs");
  fs::create_dir(&programs).unwrap();
  // An empty script is enough: the exit code tells whether the shell found it.
  let tool = programs.join("only-in-interactive-path");
  fs::write(&tool, "#!/bin/sh\n").unwrap();
  fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
  fs::write(home.path().join(".zshrc"), format!("export PATH=\"{}:$PATH\"\n", programs.display())).unwrap();
  let script = Script::shell_command("project tasks", "tool".into(), "only-in-interactive-path".into());
  let (shell, arguments) = script.invocation_for(false, "/bin/zsh".into());
  // `ZDOTDIR` keeps the settings of the person running the test out of it.
  let status = std::process::Command::new(shell)
    .args(arguments)
    .env("HOME", home.path())
    .env("ZDOTDIR", home.path())
    .env("PATH", "/usr/bin:/bin")
    .stdin(std::process::Stdio::null())
    .status()
    .unwrap();
  assert!(status.success());
}

// The picker's headings come from the source and from prefixes that several scripts share.
#[test]
fn groups_scripts_by_source_and_shared_prefix() {
  let script = |source, name: &str| Script::shell_command(source, name.into(), "true".into());
  let scripts = [
    script("Cargo.toml", "build"),
    script("package.json", "android:install"),
    script("package.json", "android:test"),
    script("package.json", "api:diff"),
    script("package.json", "build"),
    script("package.json", "build:web"),
    script("package.json", "check"),
    script("project tasks", "deploy"),
  ];

  let groups: Vec<(String, Vec<usize>)> = group(&scripts).into_iter().map(|group| (group.title, group.scripts)).collect();

  assert_eq!(
    groups,
    [
      ("Cargo.toml".to_owned(), vec![0]),
      ("package.json".to_owned(), vec![3, 6]),
      ("package.json · android".to_owned(), vec![1, 2]),
      ("package.json · build".to_owned(), vec![4, 5]),
      ("Project tasks".to_owned(), vec![7]),
    ]
  );
}

/// A project with a dev container definition offers to start it and to open a shell in it.
#[test]
fn a_dev_container_definition_offers_to_start_and_enter_it() {
  let dir = tempfile::tempdir().unwrap();
  assert!(discover(dir.path()).unwrap().is_empty());
  fs::create_dir(dir.path().join(".devcontainer")).unwrap();
  fs::write(dir.path().join(".devcontainer/devcontainer.json"), "{}").unwrap();
  let commands: Vec<String> = discover(dir.path()).unwrap().iter().map(|script| script.command()).collect();
  assert_eq!(commands, ["devcontainer exec --workspace-folder . sh", "devcontainer up --workspace-folder ."]);
}
