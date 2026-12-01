//! The config folder of a project (see [`config_folder`]): settings, commands, recommended extensions and agent instructions that the team shares by
//! committing them. Everything in it is data. A file can change how the editor behaves or add a command to the list, but nothing here
//! runs by itself: commands start only when the user picks one, and the approval of language servers is never given by a file.

use crate::{LineEndings, ProjectEditorSettings};
use serde_json::Value;
use std::{
  fs::File,
  io::{self, Read},
  path::Path,
};

/// The name of the folder inside a project: a dot and the product's name in lower case, so renaming the product renames it.
pub fn config_folder() -> String {
  format!(".{}", ws_product::slug())
}

/// The largest a file of the folder may be; a larger one is reported and left out.
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// The longest the agent instructions may be: they are handed to the agent as a command-line argument.
const MAX_INSTRUCTIONS_BYTES: usize = 32 * 1024;
const MAX_TASKS: usize = 100;
const MAX_NAME_CHARS: usize = 64;
const MAX_COMMAND_CHARS: usize = 2_000;

/// The editor settings a project's `settings.json` gives; what it leaves out stays as the user set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorOverrides {
  pub tab_size: Option<usize>,
  pub hard_tabs: Option<bool>,
  pub line_endings: Option<LineEndings>,
  pub format_on_save: Option<bool>,
}

impl EditorOverrides {
  /// `stored` with the settings of the file on top.
  pub fn apply(self, stored: ProjectEditorSettings) -> ProjectEditorSettings {
    ProjectEditorSettings {
      tab_size: self.tab_size.unwrap_or(stored.tab_size),
      hard_tabs: self.hard_tabs.unwrap_or(stored.hard_tabs),
      line_endings: self.line_endings.unwrap_or(stored.line_endings),
      format_on_save: self.format_on_save.unwrap_or(stored.format_on_save),
    }
  }

  /// Tell callers whether the project defines any editor setting to apply.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }
}

/// A command from `tasks.json`: a name to pick from the list and the shell command it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigTask {
  pub name: String,
  pub command: String,
}

/// What the config folder of a project says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectConfig {
  pub editor: EditorOverrides,
  pub tasks: Vec<ConfigTask>,
  /// The ids of the extensions the project recommends (they are never installed for the user).
  pub recommended_extensions: Vec<String>,
  /// What to tell an agent when its session starts in this project.
  pub agent_instructions: Option<String>,
  /// Why a file was not used, to show the user: an unreadable file, bad JSON, a value that makes no sense.
  pub problems: Vec<String>,
}

impl ProjectConfig {
  /// Reads the folder of the project at `root`. A missing folder or file gives the defaults; a file that cannot be used is left out and
  /// named in `problems`, and the others still count.
  pub fn load(root: &Path) -> Self {
    let folder = root.join(config_folder());
    let mut config = Self::default();
    if !folder.is_dir() {
      return config;
    }
    match read_text(&folder.join("settings.json")) {
      Ok(Some(text)) => match parse_object(&text) {
        Ok(object) => config.editor = parse_settings(&object, &mut config.problems),
        Err(error) => config.problems.push(format!("settings.json: {error}")),
      },
      Ok(None) => {}
      Err(error) => config.problems.push(format!("settings.json: {error}")),
    }
    match read_text(&folder.join("tasks.json")) {
      Ok(Some(text)) => match parse_object(&text) {
        Ok(object) => config.tasks = parse_tasks(&object, &mut config.problems),
        Err(error) => config.problems.push(format!("tasks.json: {error}")),
      },
      Ok(None) => {}
      Err(error) => config.problems.push(format!("tasks.json: {error}")),
    }
    match read_text(&folder.join("extensions.json")) {
      Ok(Some(text)) => match parse_object(&text) {
        Ok(object) => config.recommended_extensions = parse_recommendations(&object, &mut config.problems),
        Err(error) => config.problems.push(format!("extensions.json: {error}")),
      },
      Ok(None) => {}
      Err(error) => config.problems.push(format!("extensions.json: {error}")),
    }
    match read_text(&folder.join("agents.md")) {
      Ok(Some(text)) => {
        let text = text.trim();
        if text.len() > MAX_INSTRUCTIONS_BYTES {
          config.problems.push(format!("agents.md: longer than {} KB, so it is not used.", MAX_INSTRUCTIONS_BYTES / 1024));
        } else if !text.is_empty() && !text.contains('\0') {
          config.agent_instructions = Some(text.to_owned());
        }
      }
      Ok(None) => {}
      Err(error) => config.problems.push(format!("agents.md: {error}")),
    }
    config
  }
}

/// Read an optional project file, distinguishing absence from an I/O failure.
fn read_text(path: &Path) -> io::Result<Option<String>> {
  let metadata = match path.metadata() {
    Ok(metadata) => metadata,
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err(error),
  };
  if !metadata.is_file() {
    return Err(io::Error::other("it is not a regular file"));
  }
  let mut text = String::new();
  File::open(path)?.take(MAX_FILE_BYTES + 1).read_to_string(&mut text)?;
  if text.len() as u64 > MAX_FILE_BYTES {
    return Err(io::Error::other("it is too large"));
  }
  Ok(Some(text))
}

/// Require a JSON object at the root of a project configuration file.
fn parse_object(text: &str) -> Result<serde_json::Map<String, Value>, String> {
  match serde_json::from_str::<Value>(text) {
    Ok(Value::Object(object)) => Ok(object),
    Ok(_) => Err("it must hold a JSON object".into()),
    Err(error) => Err(format!("it is not valid JSON ({error})")),
  }
}

/// Read editor overrides and report invalid entries without discarding valid ones.
fn parse_settings(object: &serde_json::Map<String, Value>, problems: &mut Vec<String>) -> EditorOverrides {
  let mut editor = EditorOverrides::default();
  if let Some(value) = object.get("tab_size") {
    match value.as_u64().filter(|size| (1..=16).contains(size)) {
      Some(size) => editor.tab_size = Some(size as usize),
      None => problems.push("settings.json: tab_size must be a number from 1 to 16.".into()),
    }
  }
  if let Some(value) = object.get("hard_tabs") {
    match value.as_bool() {
      Some(flag) => editor.hard_tabs = Some(flag),
      None => problems.push("settings.json: hard_tabs must be true or false.".into()),
    }
  }
  if let Some(value) = object.get("line_endings") {
    match value.as_str() {
      Some("preserve") => editor.line_endings = Some(LineEndings::Preserve),
      Some("lf") => editor.line_endings = Some(LineEndings::Lf),
      Some("crlf") => editor.line_endings = Some(LineEndings::Crlf),
      _ => problems.push("settings.json: line_endings must be \"preserve\", \"lf\" or \"crlf\".".into()),
    }
  }
  if let Some(value) = object.get("format_on_save") {
    match value.as_bool() {
      Some(flag) => editor.format_on_save = Some(flag),
      None => problems.push("settings.json: format_on_save must be true or false.".into()),
    }
  }
  editor
}

/// Validate task names and commands before exposing them to the task picker.
fn parse_tasks(object: &serde_json::Map<String, Value>, problems: &mut Vec<String>) -> Vec<ConfigTask> {
  let Some(items) = object.get("tasks") else { return Vec::new() };
  let Some(items) = items.as_array() else {
    problems.push("tasks.json: \"tasks\" must be a list.".into());
    return Vec::new();
  };
  let mut tasks: Vec<ConfigTask> = Vec::new();
  for (index, item) in items.iter().enumerate() {
    if tasks.len() >= MAX_TASKS {
      problems.push(format!("tasks.json: only the first {MAX_TASKS} tasks are used."));
      break;
    }
    let name = item.get("name").and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let command = item.get("command").and_then(Value::as_str).map(str::trim).unwrap_or_default();
    let name_ok = !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.starts_with('-') && !name.chars().any(char::is_control);
    let command_ok = !command.is_empty() && command.chars().count() <= MAX_COMMAND_CHARS && !command.contains(['\n', '\r', '\0']);
    if !name_ok || !command_ok {
      problems.push(format!("tasks.json: task {} needs a short name and a one-line command.", index + 1));
    } else if tasks.iter().any(|task| task.name == name) {
      problems.push(format!("tasks.json: the name \"{name}\" is used twice; the first one counts."));
    } else {
      tasks.push(ConfigTask { name: name.to_owned(), command: command.to_owned() });
    }
  }
  tasks
}

/// Read extension recommendations and report entries with the wrong shape.
fn parse_recommendations(object: &serde_json::Map<String, Value>, problems: &mut Vec<String>) -> Vec<String> {
  let Some(items) = object.get("recommendations") else { return Vec::new() };
  let Some(items) = items.as_array() else {
    problems.push("extensions.json: \"recommendations\" must be a list of extension ids.".into());
    return Vec::new();
  };
  let mut ids: Vec<String> = Vec::new();
  for item in items {
    match item.as_str() {
      Some(id) if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') => {
        if !ids.iter().any(|known| known == id) {
          ids.push(id.to_owned());
        }
      }
      _ => problems.push("extensions.json: an extension id is lowercase letters, digits and dashes.".into()),
    }
  }
  ids
}
