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
    (ToolKind::Web, "WebSearch") => (tr("toolStepsSearchingWeb"), tr("toolStepsSearchedWeb")),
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

/// What a call is, said without naming what it works on, which stands on a line of its own under these words.
pub fn phrase(name: &str, running: bool) -> String {
  let (now, done) = match (ToolKind::of(name), name) {
    (ToolKind::Command, _) => ("toolPhraseRunningCommand", "toolPhraseRanCommand"),
    (ToolKind::Read, _) => ("toolPhraseReadingFile", "toolPhraseReadFile"),
    (ToolKind::Search, _) => ("toolPhraseRunningSearch", "toolPhraseRanSearch"),
    (ToolKind::Edit, "Write") => ("toolPhraseWritingFile", "toolPhraseWroteFile"),
    (ToolKind::Edit, _) => ("toolPhraseEditingFile", "toolPhraseEditedFile"),
    (ToolKind::Web, "WebSearch") => ("toolStepsSearchingWeb", "toolStepsSearchedWeb"),
    (ToolKind::Web, _) => ("toolPhraseFetchingPage", "toolPhraseFetchedPage"),
    (ToolKind::Agent, _) => ("toolPhraseRunningAgent", "toolPhraseRanAgent"),
    // A tool nothing is known about is named.
    (ToolKind::Other, _) => return verb(name, running),
  };
  tr(if running { now } else { done }).to_string()
}

/// The endings by which a word of a command is taken for a file.
const FILE_ENDINGS: [&str; 16] = ["rs", "toml", "json", "md", "sh", "yml", "yaml", "ts", "tsx", "js", "py", "lock", "txt", "sql", "css", "html"];

/// How many files a call shows beside its words.
const CHIP_FILES: usize = 2;

/// What a call touches, as short marks beside its words: for a file tool the file, for a command the files it names and then its
/// program.
pub fn chips(name: &str, summary: &str) -> Vec<String> {
  let file_name = |word: &str| Path::new(word).file_name().map(|name| name.to_string_lossy().into_owned());
  match ToolKind::of(name) {
    ToolKind::Read | ToolKind::Edit => file_name(summary).into_iter().collect(),
    ToolKind::Command => {
      let line = summary.lines().next().unwrap_or_default();
      let mut found: Vec<String> = Vec::new();
      for word in line.split(|c: char| c.is_whitespace() || ";|&<>()\"'".contains(c)) {
        let is_file = Path::new(word).extension().and_then(|ending| ending.to_str()).is_some_and(|ending| FILE_ENDINGS.contains(&ending));
        // A pattern such as `*.rs` names no one file.
        if let Some(file) = file_name(word).filter(|_| is_file && !word.contains('*')) {
          if found.len() < CHIP_FILES && !found.contains(&file) {
            found.push(file);
          }
        }
      }
      // Variables set in front of the program are not the program.
      let program = line.split_whitespace().find(|word| !word.contains('=')).and_then(file_name);
      found.extend(program.filter(|program| !found.contains(program)));
      found
    }
    _ => Vec::new(),
  }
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
