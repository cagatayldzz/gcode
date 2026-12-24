//! What the assistant did with its tools, sorted into kinds and put into words for the transcript.

use crate::strings::{tr, trn};
use std::path::Path;

/// The kind of work a tool does. Each has its own mark and wording, so that a long turn can be read at a glance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
  Command,
  Read,
  Search,
  Edit,
  Web,
  Agent,
  Other,
}

// The sorting of tools by their names and the mark of each kind.
impl ToolKind {
  /// The kind of the tool with this name; a tool that is not known is `Other`.
  pub fn of(name: &str) -> Self {
    match name {
      "Bash" => Self::Command,
      "Read" | "NotebookRead" | "LS" => Self::Read,
      "Grep" | "Glob" | "ToolSearch" => Self::Search,
      "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => Self::Edit,
      "WebFetch" | "WebSearch" => Self::Web,
      "Task" | "Agent" => Self::Agent,
      _ => Self::Other,
    }
  }

  /// The icon that stands for this kind.
  pub fn icon(self) -> &'static str {
    match self {
      Self::Command => "icons/terminal.svg",
      Self::Read => "icons/file-text.svg",
      Self::Search => "icons/search.svg",
      Self::Edit => "icons/pencil.svg",
      Self::Web => "icons/globe.svg",
      Self::Agent => "icons/bot.svg",
      Self::Other => "icons/wrench.svg",
    }
  }

  /// How `count` calls of this kind are summed up, in lower case. For files, `count` is the number of different ones.
  fn counted(self, count: usize) -> String {
    let (one, many) = match self {
      Self::Command => ("ran {} command", "ran {} commands"),
      Self::Read => ("read {} file", "read {} files"),
      Self::Search => ("ran {} search", "ran {} searches"),
      Self::Edit => ("edited {} file", "edited {} files"),
      Self::Web => ("made {} web request", "made {} web requests"),
      Self::Agent => ("ran {} agent", "ran {} agents"),
      Self::Other => ("used {} tool", "used {} tools"),
    };
    trn(count, one, many)
  }
}

/// The first word of one call: what is being done while it runs, and what was done afterwards.
pub fn verb(name: &str, running: bool) -> String {
  let (now, done) = match (ToolKind::of(name), name) {
    (ToolKind::Command, _) => (tr("commonRunning"), tr("toolStepsRan")),
    (ToolKind::Read, _) => (tr("toolStepsReading"), tr("commonRead")),
    (ToolKind::Search, _) => (tr("toolStepsSearching"), tr("toolStepsSearched")),
    (ToolKind::Edit, "Write") => (tr("toolStepsWriting"), tr("toolStepsWrote")),
    (ToolKind::Edit, _) => (tr("toolStepsEditing"), tr("toolStepsEdited")),
    (ToolKind::Web, "WebSearch") => (tr("toolStepsSearchingTheWebFor"), tr("toolStepsSearchedTheWebFor")),
    (ToolKind::Web, _) => (tr("toolStepsFetching"), tr("toolStepsFetched")),
    (ToolKind::Agent, _) => (tr("toolStepsDelegating"), tr("toolStepsDelegated")),
    (ToolKind::Other, _) => {
      // A tool of a connected server is named `mcp__server__tool`, of which only the last two parts mean something.
      let shown = name.strip_prefix("mcp__").map_or_else(|| name.to_string(), |rest| rest.replace("__", ": "));
      return format!("{} {shown}", if running { tr("toolStepsUsing") } else { tr("toolStepsUsed") });
    }
  };
  if running { now } else { done }.to_string()
}

/// What one call works on, on one line. Files inside `folder` are named from there.
pub fn target(name: &str, summary: &str, folder: &Path) -> String {
  let summary = match ToolKind::of(name) {
    ToolKind::Read | ToolKind::Edit => Path::new(summary).strip_prefix(folder).map_or(summary.into(), |inside| inside.display().to_string()),
    // A tool nothing is known about may come with its whole input as JSON, which says nothing in a line.
    ToolKind::Other if summary.starts_with('{') => String::new(),
    _ => summary.to_string(),
  };
  summary.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The icon and the words for calls used one after the other, each given as its name and summary. The kinds keep the order in
/// which they first appeared; calls of several kinds share a neutral icon.
pub fn group(calls: &[(&str, &str)]) -> (&'static str, String) {
  let mut kinds: Vec<ToolKind> = Vec::new();
  for (name, _) in calls {
    let kind = ToolKind::of(name);
    if !kinds.contains(&kind) {
      kinds.push(kind);
    }
  }
  let parts: Vec<String> = kinds
    .iter()
    .map(|&kind| {
      let mut of_kind: Vec<&str> = calls.iter().filter(|(name, _)| ToolKind::of(name) == kind).map(|&(_, summary)| summary).collect();
      // Reading or editing one file twice is still one file.
      if matches!(kind, ToolKind::Read | ToolKind::Edit) {
        of_kind.sort_unstable();
        of_kind.dedup();
      }
      kind.counted(of_kind.len())
    })
    .collect();
  let mut words = parts.join(", ");
  if let Some(first) = words.get_mut(..1) {
    first.make_ascii_uppercase();
  }
  let icon = match kinds.as_slice() {
    [only] => only.icon(),
    _ => "icons/layers.svg",
  };
  (icon, words)
}
