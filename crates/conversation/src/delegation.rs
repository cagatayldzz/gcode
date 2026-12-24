//! Tasks a conversation hands to others: which may run, which wait, which stop with their parent and what is told back.

use crate::{Conversation, Item};
use std::path::Path;

/// How many tasks of one conversation run at the same time; the others wait their turn.
pub const RUNNING_TASKS: usize = 3;

/// The most of a task's answer that is handed back, in characters.
const ANSWER_LIMIT: usize = 8_000;

/// Every task below the conversation `parent`, also those its tasks handed on.
pub fn descendants<'a>(all: &[&'a Conversation], parent: &str) -> Vec<&'a Conversation> {
  let mut found: Vec<&Conversation> = Vec::new();
  let mut ids = vec![parent.to_string()];
  while let Some(id) = ids.pop() {
    for child in all.iter().filter(|child| child.parent.as_deref() == Some(&id)) {
      // Saved files are not trusted to form a tree: one that is already listed is not followed again.
      if child.id != parent && !found.iter().any(|known| known.id == child.id) {
        ids.push(child.id.clone());
        found.push(child);
      }
    }
  }
  found
}

/// The ids of the waiting tasks that may start now, in the order they were made.
pub fn ready(all: &[&Conversation]) -> Vec<String> {
  let mut waiting: Vec<&&Conversation> = all.iter().filter(|task| task.waiting_task.is_some()).collect();
  waiting.sort_by_key(|task| (task.updated, task.id.clone()));
  let mut chosen: Vec<&&Conversation> = Vec::new();
  for task in waiting {
    let running = all.iter().filter(|other| other.parent == task.parent && other.working).count();
    let started = chosen.iter().filter(|other| other.parent == task.parent).count();
    if running + started < RUNNING_TASKS {
      chosen.push(task);
    }
  }
  chosen.iter().map(|task| task.id.clone()).collect()
}

/// What the parent is told once the turn of a task is over: its answer, what it changed and, when it worked in a copy, where.
pub fn task_report(task: &Conversation, copy: Option<&Path>) -> String {
  let start = task.items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap_or(0);
  let turn = &task.items[start..];
  let answer = turn.iter().rev().find_map(|item| match item {
    Item::Reply { text, .. } => Some(text.as_str()),
    _ => None,
  });
  let failed = turn.iter().rev().find_map(|item| match item {
    Item::Notice { text } => Some(text.as_str()),
    _ => None,
  });
  let answer: String = answer.or(failed).unwrap_or("It gave no answer.").chars().take(ANSWER_LIMIT).collect();
  let mut told = format!("[The delegated task \"{}\" is over. Its answer:]\n\n{answer}", task.title);
  let changed = task.own_files();
  if let Some(copy) = copy.filter(|_| !changed.is_empty()) {
    let files: Vec<String> = changed.iter().map(|file| file.strip_prefix(copy).unwrap_or(file).display().to_string()).collect();
    told.push_str(&format!(
      "\n\n[It worked in a separate copy of the repository, at {}, and changed: {}. None of this is in your folder. Read the files there \
       and apply what you want to keep.]",
      copy.display(),
      files.join(", ")
    ));
  }
  told
}
