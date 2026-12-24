//! Discover project commands without evaluating manifests or starting programs.

use serde_json::Value;
use std::{
  fs::File,
  io::{self, Read},
  path::Path,
};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// A discovered project command with the runner information needed to launch it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
  pub source: &'static str,
  pub name: String,
  pub program: &'static str,
  pub arguments: Vec<String>,
  pub body: Option<String>,
}

impl Script {
  /// A command a project lists itself (in the `tasks.json` of its config folder): one line for the shell, started only when the user picks it.
  pub fn shell_command(source: &'static str, name: String, command: String) -> Self {
    Self { source, name, program: "sh", arguments: vec!["-c".into(), command], body: None }
  }

  /// Build the shell command shown and run for this task.
  pub fn command(&self) -> String {
    match (self.program, self.arguments.as_slice()) {
      // A shell command is shown as the line it runs.
      ("sh", [flag, line]) if flag == "-c" => line.clone(),
      _ => format!("{} {}", self.program, self.arguments.join(" ")),
    }
  }

  /// The program and arguments that run this command: through the interactive login shell for its `PATH`, or through `cmd.exe` on Windows.
  pub fn invocation(&self, shell: String) -> (String, Vec<String>) {
    self.invocation_for(cfg!(windows), shell)
  }

  /// [`Script::invocation`] for the chosen system, so that both forms can be checked anywhere.
  pub fn invocation_for(&self, windows: bool, shell: String) -> (String, Vec<String>) {
    if windows {
      // `cmd.exe` finds the `.cmd` launchers of package managers, which cannot be started directly. It gets the line as written:
      // a command of the project is already a line of its shell, and the words of a discovered script are quoted here.
      let line = match (self.program, self.arguments.as_slice()) {
        ("sh", [flag, line]) if flag == "-c" => line.clone(),
        _ => std::iter::once(self.program).chain(self.arguments.iter().map(String::as_str)).map(quote_cmd).collect::<Vec<_>>().join(" "),
      };
      return ("cmd.exe".into(), vec!["/d".into(), "/c".into(), line]);
    }
    // Every script name stays a single literal argument: the login shell only runs `exec` with the words it is given.
    // The shell is interactive as well as login: many people set their `PATH` in the interactive file (`.zshrc`, `.bashrc`), and a
    // script has to find the same programs as a terminal does.
    let mut arguments = vec!["-ilc".into(), "exec \"$@\"".into(), "project-script".into(), self.program.into()];
    arguments.extend(self.arguments.clone());
    (shell, arguments)
  }
}

/// One word of a `cmd.exe` line. A script name comes from the project's manifest, so a character the shell would act on is put
/// between quotes; the two that quoting does not disarm (`"` and `%`) are left out, and such a script fails instead of running
/// something else.
fn quote_cmd(word: &str) -> String {
  let word: String = word.chars().filter(|character| !matches!(character, '"' | '%') && !character.is_control()).collect();
  if !word.is_empty() && word.chars().all(|character| character.is_alphanumeric() || "-_.:/\\@=+".contains(character)) {
    word
  } else {
    format!("\"{word}\"")
  }
}

/// Inspect supported project manifests to find available script commands.
pub fn discover(root: &Path) -> Result<Vec<Script>, String> {
  let mut scripts = Vec::new();
  if let Some(text) = read_manifest(&root.join("package.json")).map_err(|error| format!("Could not read package.json: {error}"))? {
    let package: Value = serde_json::from_str(&text).map_err(|error| format!("Could not read package.json: {error}"))?;
    let package = package.as_object().ok_or("package.json must contain a JSON object.")?;
    let manager = ["bun", "pnpm", "yarn", "npm"]
      .into_iter()
      .find(|manager| {
        package.get("packageManager").and_then(Value::as_str).and_then(|value| value.split_once('@')).is_some_and(|(name, _)| name == *manager)
      })
      .or_else(|| {
        [("bun.lock", "bun"), ("bun.lockb", "bun"), ("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("package-lock.json", "npm")]
          .into_iter()
          .find(|(lock, _)| root.join(lock).is_file())
          .map(|(_, manager)| manager)
      })
      .unwrap_or("npm");
    if let Some(entries) = package.get("scripts").and_then(Value::as_object) {
      scripts.extend(
        entries
          .iter()
          .filter(|(name, body)| body.is_string() && !name.is_empty() && !name.starts_with('-') && !name.chars().any(char::is_control))
          .map(|(name, body)| Script {
            source: "package.json",
            name: name.clone(),
            program: manager,
            arguments: vec!["run".into(), name.clone()],
            body: body.as_str().map(str::to_owned),
          }),
      );
    }
  }
  if root.join("Cargo.toml").is_file() {
    scripts.extend(["build", "check", "test"].into_iter().map(|name| Script {
      source: "Cargo.toml",
      name: name.into(),
      program: "cargo",
      arguments: vec![name.into()],
      body: None,
    }));
  }
  for source in ["GNUmakefile", "Makefile", "makefile"] {
    let Some(text) = read_manifest(&root.join(source)).map_err(|error| format!("Could not read {source}: {error}"))? else {
      continue;
    };
    let mut targets = std::collections::BTreeSet::new();
    for line in text.lines() {
      if line.starts_with(char::is_whitespace) {
        continue;
      }
      let Some((target, rest)) = line.split_once(':') else { continue };
      if rest.trim_start().starts_with('=') || rest.starts_with(":=") {
        continue;
      }
      for target in target.split_whitespace().filter(|target| {
        target.starts_with(|character: char| character.is_ascii_alphanumeric())
          && target.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/'))
      }) {
        targets.insert(target);
      }
    }
    scripts.extend(targets.into_iter().map(|target| Script {
      source,
      name: target.into(),
      program: "make",
      arguments: vec![target.into()],
      body: None,
    }));
    break;
  }
  // A dev container is started and entered with the Dev Containers command line tool, which reads the definition itself.
  if [".devcontainer/devcontainer.json", ".devcontainer.json"].iter().any(|definition| root.join(definition).is_file()) {
    scripts.extend([("up", &["up"][..]), ("shell", &["exec"][..])].into_iter().map(|(name, verb)| {
      let mut arguments: Vec<String> = verb.iter().map(|word| word.to_string()).collect();
      arguments.extend(["--workspace-folder".into(), ".".into()]);
      // The shell is the command `exec` runs inside the container.
      if name == "shell" {
        arguments.push("sh".into());
      }
      Script { source: "devcontainer.json", name: name.into(), program: "devcontainer", arguments, body: None }
    }));
  }
  scripts.sort_by(|left, right| (left.source, &left.name).cmp(&(right.source, &right.name)));
  Ok(scripts)
}

/// Add the commands a project lists itself, as names and command lines, to the ones found in its manifests. A command already
/// listed under the same name is left out: it would run the same thing, and the manifest's entry also knows its body.
pub fn add_tasks(scripts: &mut Vec<Script>, tasks: impl IntoIterator<Item = (String, String)>) {
  for (name, command) in tasks {
    // Both must match: the same name with another command is a different choice for the user.
    if !scripts.iter().any(|known| known.name == name && known.command() == command.trim()) {
      scripts.push(Script::shell_command("project tasks", name, command));
    }
  }
}

/// One titled part of a list of scripts, as positions in that list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptGroup {
  pub title: String,
  pub scripts: Vec<usize>,
}

/// Sort a list of scripts into titled groups for a picker: one per source, and one more for each name prefix that several
/// scripts of a source share (`android:test` and `android:release` go under `android`).
pub fn group(scripts: &[Script]) -> Vec<ScriptGroup> {
  // The prefix is what stands before the first colon; a name that starts with one has none.
  let prefix = |script: &Script| script.name.split_once(':').map(|(prefix, _)| prefix.to_owned()).filter(|prefix| !prefix.is_empty());
  let mut members = std::collections::BTreeMap::<(&str, String), usize>::new();
  for script in scripts {
    // A name without a colon counts for itself, so that `build` and `build:web` make a pair.
    *members.entry((script.source, prefix(script).unwrap_or_else(|| script.name.clone()))).or_default() += 1;
  }
  // Sources keep the order they arrive in; inside one, the scripts without a group come first (`None` sorts before a prefix).
  let mut sources = Vec::new();
  let mut groups = std::collections::BTreeMap::<(usize, Option<String>), Vec<usize>>::new();
  for (index, script) in scripts.iter().enumerate() {
    let source = sources.iter().position(|source| *source == script.source).unwrap_or_else(|| {
      sources.push(script.source);
      sources.len() - 1
    });
    // A lone prefix gets no heading of its own: it would only add a line. The bare script of a prefix (`build` beside
    // `build:web`) belongs with its variants.
    let shared = |name: &str| members.get(&(script.source, name.to_owned())).is_some_and(|count| *count > 1);
    let key = prefix(script).filter(|prefix| shared(prefix)).or_else(|| shared(&script.name).then(|| script.name.clone()));
    groups.entry((source, key)).or_default().push(index);
  }
  groups
    .into_iter()
    .map(|((source, prefix), scripts)| {
      let source = match sources[source] {
        "project tasks" => "Project tasks",
        source => source,
      };
      let title = match prefix {
        Some(prefix) => format!("{source} · {prefix}"),
        None => source.to_owned(),
      };
      ScriptGroup { title, scripts }
    })
    .collect()
}

/// Read a script manifest if present while preserving real filesystem errors.
fn read_manifest(path: &Path) -> io::Result<Option<String>> {
  let metadata = match path.metadata() {
    Ok(metadata) => metadata,
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err(error),
  };
  if !metadata.is_file() {
    return Err(io::Error::other("The manifest is not a regular file."));
  }
  let mut text = String::new();
  File::open(path)?.take(MAX_MANIFEST_BYTES + 1).read_to_string(&mut text)?;
  if text.len() as u64 > MAX_MANIFEST_BYTES {
    return Err(io::Error::other("The manifest is too large."));
  }
  Ok(Some(text))
}
