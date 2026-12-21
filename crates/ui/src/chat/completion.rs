//! The list that opens above the message box when `@`, `$` or `/` is typed: files to attach, skills to name and commands to run.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use ws_index::fuzzy;

/// The most rows the list offers; the rest is reached by typing more.
const LIMIT: usize = 40;

/// The commands the list offers after `/`, kept in a file of their own so that they are data and not code.
const COMMANDS: &str = include_str!("../../assets/slash_commands.json");

/// What a marker asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
  /// `@`: a file of the project to attach.
  File,
  /// `$`: a skill to name.
  Skill,
  /// `/`: a command to run.
  Command,
}

/// The word under the cursor that starts with a marker.
pub(crate) struct Trigger {
  pub kind: Kind,
  /// Where the marker is, as a byte offset into the text.
  pub start: usize,
  /// What follows the marker.
  pub query: String,
}

/// One row of the list.
#[derive(Clone)]
pub(crate) struct Entry {
  /// The main text of the row.
  pub label: String,
  /// The dimmer text after it: a folder, or what a skill or command does.
  pub detail: String,
  /// Where the row's file is, for a file; the skill's own description or the group's name otherwise.
  pub path: Option<PathBuf>,
  /// The text that replaces the marker and what follows it, for a skill or a command.
  pub insert: String,
  /// Which group a skill comes from, shown at the right of its row.
  pub group: &'static str,
}

/// A skill found on disk.
#[derive(Clone)]
pub(crate) struct Skill {
  pub name: String,
  pub description: String,
  pub group: &'static str,
}

/// A command of the data file.
#[derive(Deserialize)]
struct Command {
  name: String,
  description: String,
}

/// The marker word that ends at `cursor`, if there is one: it must start the text or follow a space.
pub(crate) fn trigger(text: &str, cursor: usize) -> Option<Trigger> {
  let before = text.get(..cursor)?;
  let start = before.rfind(char::is_whitespace).map(|at| at + before[at..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
  let word = &before[start..];
  let kind = match word.chars().next()? {
    '@' => Kind::File,
    '$' => Kind::Skill,
    '/' => Kind::Command,
    _ => return None,
  };
  Some(Trigger { kind, start, query: word[1..].to_string() })
}

/// The files of the project below `root`, as paths from it, for the list after `@`.
pub(crate) fn scan_files(root: &Path) -> Vec<PathBuf> {
  ws_index::ProjectIndex::scan(root).files().iter().map(|file| file.path.clone()).collect()
}

/// The skills of the user and of the project at `folder`, read from their `SKILL.md` files.
pub(crate) fn load_skills(folder: &Path) -> Vec<Skill> {
  let personal = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".claude/skills"));
  let mut skills = Vec::new();
  for (directory, group) in [(personal, "Personal Skill"), (Some(folder.join(".claude/skills")), "Project Skill")] {
    let Some(entries) = directory.and_then(|directory| std::fs::read_dir(directory).ok()) else { continue };
    for entry in entries.flatten() {
      let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
      let fallback = entry.file_name().to_string_lossy().into_owned();
      skills.push(read_skill(&text, fallback, group));
    }
  }
  skills.sort_by(|left, right| left.name.cmp(&right.name));
  skills
}

/// A skill from the front matter of its file; the folder's name stands in for a missing `name`.
fn read_skill(text: &str, fallback: String, group: &'static str) -> Skill {
  let (mut name, mut description) = (fallback, String::new());
  for line in text.lines().skip(1).take_while(|line| line.trim() != "---") {
    if let Some(value) = line.strip_prefix("name:") {
      name = value.trim().trim_matches('"').to_string();
    } else if let Some(value) = line.strip_prefix("description:") {
      description = value.trim().trim_matches('"').to_string();
    }
  }
  Skill { name, description, group }
}

/// The rows for `trigger`, best first.
pub(crate) fn entries(trigger: &Trigger, files: &[PathBuf], skills: &[Skill]) -> Vec<Entry> {
  match trigger.kind {
    Kind::File => {
      let names: Vec<String> = files.iter().map(|file| file.display().to_string()).collect();
      // Matching the whole path lets a folder's name find the files in it.
      fuzzy::rank(&trigger.query, names.iter().map(String::as_str), LIMIT)
        .into_iter()
        .map(|index| {
          let path = &files[index];
          Entry {
            label: path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            detail: path.parent().map(|parent| parent.display().to_string()).unwrap_or_default(),
            path: Some(path.clone()),
            insert: String::new(),
            group: "",
          }
        })
        .collect()
    }
    Kind::Skill => {
      let names: Vec<&str> = skills.iter().map(|skill| skill.name.as_str()).collect();
      fuzzy::rank(&trigger.query, names, LIMIT)
        .into_iter()
        .map(|index| {
          let skill = &skills[index];
          Entry { label: skill.name.clone(), detail: skill.description.clone(), path: None, insert: format!("${} ", skill.name), group: skill.group }
        })
        .collect()
    }
    Kind::Command => {
      let commands: Vec<Command> = serde_json::from_str(COMMANDS).unwrap_or_default();
      let names: Vec<&str> = commands.iter().map(|command| command.name.as_str()).collect();
      fuzzy::rank(&trigger.query, names, LIMIT)
        .into_iter()
        .map(|index| {
          let command = &commands[index];
          Entry {
            label: format!("/{}", command.name),
            detail: command.description.clone(),
            path: None,
            insert: format!("/{} ", command.name),
            group: "",
          }
        })
        .collect()
    }
  }
}
