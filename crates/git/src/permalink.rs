//! What a permanent link to lines of a file needs: the commit, the file's path in the repository, and what to warn about when
//! the link would not show the same lines.

use git2::{BranchType, Repository};
use std::path::Path;

/// Where a link to a file points.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermalinkSource {
  /// The full id of HEAD.
  pub commit: String,
  /// The file relative to the repository, with `/` between folders.
  pub file: String,
  pub warning: Option<String>,
}

/// The text of the editor buffer a selection was made in, and the lines selected in it.
#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
  /// The whole buffer, saved or not.
  pub text: &'a str,
  /// The first selected line, counted from 1.
  pub first: u32,
  /// The last selected line, counted from 1.
  pub last: u32,
}

/// Reads the link's commit and path for a file of the working tree. The file has to be part of HEAD. Only the file on disk is looked
/// at; use [`permalink_source_for_selection`] when the lines were chosen in an editor buffer, which may differ from the disk.
pub fn permalink_source(file: &Path) -> Result<PermalinkSource, String> {
  source(file, None)
}

/// Like [`permalink_source`] for lines chosen in an editor buffer. The line numbers belong to the buffer, so they are checked against
/// the committed file: when the selected lines are not the same lines of the commit (an unsaved edit above them, for instance) the
/// result carries a warning instead of claiming that the link is exact.
pub fn permalink_source_for_selection(file: &Path, selection: Selection) -> Result<PermalinkSource, String> {
  source(file, Some(selection))
}

/// The lines `first..=last` (counted from 1) of `text`, without their line endings.
fn lines_of(text: &str, first: u32, last: u32) -> Option<Vec<&str>> {
  let (start, end) = (first.checked_sub(1)? as usize, last as usize);
  let lines: Vec<&str> = text.lines().skip(start).take(end.checked_sub(start)?).collect();
  // A range that reaches past the end of the text selects nothing real.
  (lines.len() == end - start).then_some(lines)
}

/// Shared by both readers: `selection` is `None` when only the file on disk matters.
fn source(file: &Path, selection: Option<Selection>) -> Result<PermalinkSource, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(file.parent().ok_or("The file has no folder.")?).map_err(message)?;
  let workdir = repository.workdir().ok_or("This repository has no working tree.")?;
  let canonical = |path: &Path| path.canonicalize().map_err(|error| error.to_string());
  let relative = canonical(file)?.strip_prefix(canonical(workdir)?).map_err(|_| "The file is outside the repository.")?.to_path_buf();
  let head = repository.head().and_then(|head| head.peel_to_commit()).map_err(message)?;
  let entry = head.tree().map_err(message)?.get_path(&relative).map_err(|_| "Commit the file first: it is not part of HEAD.")?;
  // What the link is compared with: the buffer when the lines come from one, otherwise the file on disk.
  let current = match selection {
    Some(selection) => git2::Oid::hash_object(git2::ObjectType::Blob, selection.text.as_bytes()).map_err(message)?,
    None => git2::Oid::hash_file(git2::ObjectType::Blob, file).map_err(message)?,
  };
  // A branch of the remote that reaches HEAD means the service has the commit.
  let pushed = repository.branches(Some(BranchType::Remote)).map_err(message)?.flatten().any(|(branch, _)| {
    branch.get().peel_to_commit().is_ok_and(|tip| tip.id() == head.id() || repository.graph_descendant_of(tip.id(), head.id()).unwrap_or(false))
  });
  // Both problems matter, so both are told: an unpushed commit must not hide that the lines may be wrong.
  let mut warnings: Vec<String> = Vec::new();
  if !pushed {
    warnings.push("This commit is not pushed yet, so the link will not work until it is.".into());
  }
  if current != entry.id() {
    match selection {
      Some(selection) => {
        // The buffer differs from the commit. The link is still exact when the selected lines are the same lines of the commit; only
        // then can the edit be ignored. Otherwise the numbers point at other text.
        let committed = repository.find_blob(entry.id()).map_err(message)?;
        let before = std::str::from_utf8(committed.content()).ok().and_then(|text| lines_of(text, selection.first, selection.last));
        let after = lines_of(selection.text, selection.first, selection.last);
        // A range that could not be read on either side is not a match.
        if !matches!((&before, &after), (Some(before), Some(after)) if before == after) {
          warnings.push("The selected lines differ from the commit because of unsaved or local changes, so the link may show other lines.".into());
        }
      }
      None => warnings.push("The file has local changes, so the link may show other lines.".into()),
    }
  }
  let warning = (!warnings.is_empty()).then(|| warnings.join(" "));
  let file = relative.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
  Ok(PermalinkSource { commit: head.id().to_string(), file, warning })
}
