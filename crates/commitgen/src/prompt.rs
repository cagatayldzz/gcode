//! Builds commit-message prompts, splits large patches, and extracts the subject and body from replies.

use super::Config;

/// The commit message split into what goes in the summary field and what goes in the description field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
  pub summary: String,
  pub description: String,
}

/// The rules the model follows: the Conventional Commits convention, shaped by the settings, then the
/// user's own instructions.
pub fn system_prompt(config: &Config, instructions: &str) -> String {
  let mut prompt = String::from(
    "You are to act as the author of a commit message in git. Your mission is to create clean and comprehensive commit messages \
     in the Conventional Commits convention, such as `feat: add search` or `fix(ui): keep the cursor visible`. \
     I will send you the output of `git diff` and you are to convert it into a commit message. \
     Use the present tense and the imperative mood. Do not add any text besides the commit message, no quotes and no code fences.",
  );
  if config.omit_scope {
    prompt.push_str(" Do not put a scope in parentheses after the type.");
  }
  if config.emoji {
    prompt.push_str(" Start the subject with a GitMoji that fits the change, in the form `✨ feat: ...`.");
  }
  if config.one_line {
    prompt.push_str(
      " Write one single line: a concise commit message that covers all changes with an emphasis on the primary update. \
       Do not write a body and do not list a commit per file.",
    );
  } else {
    prompt.push_str(" Write a subject line, then an empty line and a short body. The subject must not be longer than 72 characters.");
    if config.description {
      prompt.push_str(" The body describes what changed in a few short lines.");
    }
  }
  if config.why && !config.one_line {
    prompt.push_str(" Explain why the change was made, not only what changed.");
  } else if config.why {
    prompt.push_str(" Let the subject say why the change was made when the diff makes that clear.");
  }
  let language = super::LANGUAGES.iter().find(|(code, _)| *code == config.language).map_or(config.language.as_str(), |(_, name)| *name);
  prompt.push_str(&format!(" Write the commit message in {language}."));
  let instructions = instructions.trim();
  if !instructions.is_empty() {
    prompt.push_str(&format!("\n\nAdditional instructions from the user, which win over the rules above:\n{instructions}"));
  }
  prompt
}

/// A cheap estimate of the tokens in `text`: about four characters each. A real tokenizer would be slower than the request.
pub fn estimate_tokens(text: &str) -> usize {
  text.chars().count().div_ceil(4)
}

/// Cuts a unified diff into parts of at most `max_tokens` (estimated), per file: files are kept whole and grouped while they
/// fit; a file that alone is too large is cut at a line and marked as truncated.
pub fn split_diff(diff: &str, max_tokens: usize) -> Vec<String> {
  split_diff_with_budget(diff, max_tokens, estimate_tokens)
}

/// Pack whole file patches into prompts, truncating only a file that exceeds the budget by itself.
fn split_diff_with_budget(diff: &str, budget: usize, size: fn(&str) -> usize) -> Vec<String> {
  let budget = budget.max(1);
  let mut files: Vec<String> = Vec::new();
  for line in diff.split_inclusive('\n') {
    if line.starts_with("diff --git ") || files.is_empty() {
      files.push(String::new());
    }
    if let Some(file) = files.last_mut() {
      file.push_str(line);
    }
  }
  let mut parts: Vec<String> = Vec::new();
  let mut current = String::new();
  for file in files.into_iter().filter(|file| !file.trim().is_empty()) {
    let file = if size(&file) > budget { truncate(&file, budget, size) } else { file };
    if !current.is_empty() && size(&current) + size(&file) > budget {
      parts.push(std::mem::take(&mut current));
    }
    current.push_str(&file);
  }
  if !current.is_empty() {
    parts.push(current);
  }
  parts
}

/// Fit an oversized file patch into the provider's budget and mark the omitted text.
fn truncate(file: &str, budget: usize, size: fn(&str) -> usize) -> String {
  let mut kept = String::new();
  for line in file.split_inclusive('\n') {
    if size(&kept) + size(line) + 8.max(size("\n[diff truncated]\n")) > budget {
      break;
    }
    kept.push_str(line);
  }
  if !kept.ends_with('\n') {
    kept.push('\n');
  }
  kept.push_str("[diff truncated]\n");
  kept
}

/// Turns the model's answer into the two fields: the first line is the summary, what follows an empty line the description.
/// Code fences and quotes around the answer are removed. With `one_line` the description is dropped.
pub fn parse_message(raw: &str, one_line: bool) -> Message {
  let mut text = raw.trim();
  if let Some(rest) = text.strip_prefix("```") {
    let rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
    text = rest.trim_end().strip_suffix("```").unwrap_or(rest).trim();
  }
  let text = text.trim_matches(|character| character == '"' || character == '`').trim();
  let (summary, description) = text.split_once('\n').unwrap_or((text, ""));
  Message { summary: summary.trim().to_string(), description: if one_line { String::new() } else { description.trim().to_string() } }
}

/// Keeps at most `max_lines` lines of each file of a unified diff, and marks the files that were cut. The start of a file's change
/// says most about it; this keeps a diff of a thousand files small enough for a few requests.
pub fn shorten_files(diff: &str, max_lines: usize) -> String {
  let mut out = String::new();
  let (mut lines, mut skipped) = (0usize, 0usize);
  for line in diff.split_inclusive('\n') {
    if line.starts_with("diff --git ") {
      if skipped > 0 {
        out.push_str(&format!("[{skipped} more lines left out]\n"));
      }
      (lines, skipped) = (0, 0);
    }
    lines += 1;
    if lines <= max_lines {
      out.push_str(line);
    } else {
      skipped += 1;
    }
  }
  if skipped > 0 {
    out.push_str(&format!("[{skipped} more lines left out]\n"));
  }
  out
}

/// The message for a change nothing could be generated for. It is made from the changed files alone: a commit message is read by
/// others, so nothing the user typed may end up in it.
pub fn fallback_message(diff: &str) -> Message {
  // Each file of a patch starts with this line, which ends with the path the file has now.
  let files: Vec<&str> = diff.lines().filter_map(|line| line.strip_prefix("diff --git ")?.rsplit_once(" b/").map(|(_, path)| path)).collect();
  match files.as_slice() {
    [] => Message { summary: "chore: update files".into(), description: String::new() },
    [file] => Message { summary: format!("chore: update {file}"), description: String::new() },
    files => Message {
      summary: format!("chore: update {} files", files.len()),
      description: files.iter().map(|file| format!("- {file}")).collect::<Vec<_>>().join("\n"),
    },
  }
}
