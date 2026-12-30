//! The approval of one conversation's work from a phone: what is asked, and the parts of an answer that need no window. Every
//! action that changes something names the revision of the review it was agreed on, so that the computer can refuse it when
//! what was shown is not there any more.

use serde::Deserialize;
use serde_json::{json, Value};

/// The most characters of one file's patch sent to the phone.
pub const WORK_PATCH_LIMIT: usize = 60_000;

/// What a phone asks about the work of a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WorkAction {
  /// What approving would commit, push and open, with the patch of `file` when one is named. `branch` names the branch to make
  /// for a conversation that has none.
  Review {
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    file: Option<String>,
  },
  /// Commits the chosen files, pushes the branch and opens its pull request. It never merges.
  Approve {
    revision: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    files: Vec<String>,
  },
  /// What putting the files back to how they were before the message at `at` would change.
  #[serde(rename = "restore_preview")]
  RestorePreview { at: usize },
  /// Puts them back, while the preview with `revision` still holds.
  Restore { at: usize, revision: String },
  /// Gives back the files that a restore replaced.
  Recover { recovery: String },
  /// What discarding the conversation's work would remove.
  #[serde(rename = "discard_preview")]
  DiscardPreview,
  /// Discards it. The branch on the remote is deleted and the pull request closed only when they are named.
  Discard {
    revision: String,
    #[serde(default)]
    delete_branch: Option<String>,
    #[serde(default)]
    close_request: Option<u64>,
  },
}

/// The part of a patch of several files that belongs to `path`.
fn section<'a>(patch: &'a str, path: &str) -> Option<&'a str> {
  let header = format!(" b/{path}");
  let mut starts: Vec<usize> = patch.match_indices("diff --git ").map(|(at, _)| at).filter(|at| *at == 0 || patch[..*at].ends_with('\n')).collect();
  starts.push(patch.len());
  starts.windows(2).map(|pair| &patch[pair[0]..pair[1]]).find(|part| part.lines().next().is_some_and(|line| line.ends_with(&header)))
}

/// How many lines a file's patch adds and removes.
pub fn work_counts(patch: &str, path: &str) -> (usize, usize) {
  let Some(part) = section(patch, path) else { return (0, 0) };
  // The two lines that name the files start with the same signs as changed lines, and stand before the first hunk.
  let lines = part.lines().skip_while(|line| !line.starts_with("@@"));
  lines.fold((0, 0), |(added, removed), line| (added + usize::from(line.starts_with('+')), removed + usize::from(line.starts_with('-'))))
}

/// One file's patch as the phone is sent it, cut when it is too long to read there.
pub fn work_patch(file: &str, patch: &str) -> Value {
  let cut = patch.char_indices().nth(WORK_PATCH_LIMIT).map(|(end, _)| end);
  json!({ "file": file, "text": &patch[..cut.unwrap_or(patch.len())], "truncated": cut.is_some() })
}

/// The patch of `path` out of a patch of several files.
pub fn work_file_patch(patch: &str, path: &str) -> Value {
  work_patch(path, section(patch, path).unwrap_or_default())
}
