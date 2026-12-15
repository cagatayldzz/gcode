//! Listing, creating and deleting the tags of a repository. Only local tags change; nothing is pushed.

use git2::{Oid, Repository};
use std::path::Path;

/// One tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
  pub name: String,
  /// The commit (or other object) the tag leads to.
  pub target: String,
  /// The message of an annotated tag; `None` for a lightweight one.
  pub message: Option<String>,
}

// Git's messages are already sentences.
fn message(error: git2::Error) -> String {
  error.message().to_owned()
}

/// The tags of the repository, by name.
pub fn tags(path: &Path) -> Result<Vec<Tag>, String> {
  let repository = Repository::discover(path).map_err(message)?;
  let mut found = Vec::new();
  repository
    .tag_foreach(|id, name| {
      let name = String::from_utf8_lossy(name).trim_start_matches("refs/tags/").to_owned();
      let annotation = repository.find_tag(id).ok();
      // A lightweight tag is the commit itself; an annotated one is a tag object that names it.
      let target = annotation.as_ref().map_or(id, |tag| tag.target_id());
      let text = annotation.and_then(|tag| tag.message().ok().flatten().map(|text| text.trim_end().to_owned()));
      found.push(Tag { name, target: target.to_string(), message: text });
      true
    })
    .map_err(message)?;
  found.sort_by(|a, b| a.name.cmp(&b.name));
  Ok(found)
}

// The repository and the commit a new tag goes on, after checking that the name can be used.
fn prepare<'a>(repository: &'a Repository, id: &str, name: &str) -> Result<git2::Object<'a>, String> {
  if name.is_empty() {
    return Err("Enter a tag name.".into());
  }
  if !git2::Reference::is_valid_name(&format!("refs/tags/{name}")) {
    return Err(format!("\"{name}\" is not a valid tag name."));
  }
  if repository.find_reference(&format!("refs/tags/{name}")).is_ok() {
    return Err(format!("A tag named {name} already exists."));
  }
  repository.find_object(Oid::from_str(id).map_err(message)?, None).map_err(message)
}

/// Creates a lightweight tag with this name on a commit. The name must be valid and not taken.
pub fn create_tag(path: &Path, id: &str, name: &str) -> Result<(), String> {
  let name = name.trim();
  let repository = Repository::discover(path).map_err(message)?;
  let object = prepare(&repository, id, name)?;
  repository.tag_lightweight(name, &object, false).map(|_| ()).map_err(message)
}

/// Creates an annotated tag: it carries a message, its author and the time.
pub fn create_annotated_tag(path: &Path, id: &str, name: &str, text: &str) -> Result<(), String> {
  let name = name.trim();
  if text.trim().is_empty() {
    return Err("Enter a message for the annotated tag.".into());
  }
  let repository = Repository::discover(path).map_err(message)?;
  let object = prepare(&repository, id, name)?;
  let signature = repository.signature().map_err(message)?;
  repository.tag(name, &object, &signature, text.trim(), false).map(|_| ()).map_err(message)
}

/// Deletes a local tag. A tag already pushed stays on the remote.
pub fn delete_tag(path: &Path, name: &str) -> Result<(), String> {
  Repository::discover(path).map_err(message)?.tag_delete(name).map_err(message)
}
