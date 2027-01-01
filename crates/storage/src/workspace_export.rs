//! A workspace as a file that can move to another machine: the projects, their categories and looks, with nothing that belongs to
//! this one. Paths under the home folder are written relative to it (`~/…`), and a clone address loses any user name or token in it.

use crate::{Category, Project, ProjectList};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The format this build writes; a file of a newer one is refused instead of half read.
pub const FORMAT_VERSION: u64 = 1;

/// What reading an exported workspace gave.
#[derive(Clone, Debug)]
pub struct Imported {
  pub list: ProjectList,
  /// Projects whose folder does not exist here. They are kept in the list: the user decides to clone, relocate or remove them.
  pub missing: Vec<PathBuf>,
}

/// An address without the user name, password or token in front of the host.
pub(crate) fn clean_url(url: &str) -> String {
  match url.split_once("://") {
    Some((scheme, rest)) => {
      let (authority, path) = rest.split_once('/').map_or((rest, ""), |(authority, path)| (authority, path));
      let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
      if path.is_empty() {
        format!("{scheme}://{host}")
      } else {
        format!("{scheme}://{host}/{path}")
      }
    }
    None => url.to_owned(),
  }
}

/// A path as the export writes it: `~/…` under the home folder, otherwise as it is. The part below the home folder always uses `/`,
/// so an archive made on one system reads on another.
pub(crate) fn portable(path: &Path, home: &Path) -> String {
  match path.strip_prefix(home) {
    Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
    Ok(rest) => {
      let parts: Vec<String> = rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
      format!("~/{}", parts.join("/"))
    }
    Err(_) => path.to_string_lossy().into_owned(),
  }
}

/// The inverse of [`portable`] on the machine that reads the file: each part is joined with the separator of this system.
pub(crate) fn local(text: &str, home: &Path) -> PathBuf {
  match text.strip_prefix("~/") {
    Some(rest) => rest.split('/').filter(|part| !part.is_empty()).fold(home.to_path_buf(), |path, part| path.join(part)),
    None if text == "~" => home.to_path_buf(),
    None => PathBuf::from(text),
  }
}

/// The workspace as text. Which project was open is not part of it: that is a state of this machine, not of the workspace.
pub fn export_workspace(list: &ProjectList, home: &Path) -> String {
  let projects: Vec<Value> = list
    .projects
    .iter()
    .map(|project| {
      json!({
        "path": portable(&project.path, home),
        "category": project.category,
        "name": project.name,
        "icon": project.icon,
        "color": project.color,
        "favorite": project.favorite,
        "favorite_branches": project.favorite_branches,
        "pinned_branches": project.pinned_branches,
        "remote_url": project.remote_url.as_deref().map(clean_url),
      })
    })
    .collect();
  let categories: Vec<Value> =
    list.categories.iter().map(|category| json!({ "id": category.id, "name": category.name, "collapsed": category.collapsed })).collect();
  serde_json::to_string_pretty(&json!({ "format_version": FORMAT_VERSION, "projects": projects, "categories": categories })).unwrap_or_default()
}

/// Reads an exported workspace for the machine whose home folder is `home`.
pub fn import_workspace(text: &str, home: &Path) -> Result<Imported, String> {
  let root: Value = serde_json::from_str(text).map_err(|error| format!("This is not a workspace file: {error}"))?;
  let version = root.get("format_version").and_then(Value::as_u64).ok_or("This is not a workspace file: it has no format version.")?;
  if version > FORMAT_VERSION {
    return Err(format!("This workspace file was written by a newer version (format {version}); update the app to read it."));
  }
  let text_of = |item: &Value, key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
  let mut list = ProjectList::default();
  for item in root.get("categories").and_then(Value::as_array).into_iter().flatten() {
    if let Some(id) = text_of(item, "id") {
      list.categories.push(Category {
        id,
        name: text_of(item, "name").unwrap_or_default(),
        collapsed: item.get("collapsed").and_then(Value::as_bool).unwrap_or(false),
      });
    }
  }
  for item in root.get("projects").and_then(Value::as_array).into_iter().flatten() {
    let Some(path) = text_of(item, "path").filter(|path| !path.is_empty()) else { continue };
    let mut project = Project::new(local(&path, home));
    // A category that the file does not define is dropped rather than left dangling.
    project.category = text_of(item, "category").filter(|id| list.categories.iter().any(|category| category.id == *id));
    project.name = text_of(item, "name");
    project.icon = text_of(item, "icon");
    project.color = text_of(item, "color");
    project.favorite = item.get("favorite").and_then(Value::as_bool).unwrap_or(false);
    project.favorite_branches =
      item.get("favorite_branches").and_then(Value::as_array).into_iter().flatten().filter_map(|branch| branch.as_str().map(str::to_owned)).collect();
    project.pinned_branches =
      item.get("pinned_branches").and_then(Value::as_array).into_iter().flatten().filter_map(|branch| branch.as_str().map(str::to_owned)).collect();
    project.remote_url = text_of(item, "remote_url").map(|url| clean_url(&url));
    if !list.projects.iter().any(|known| known.path == project.path) {
      list.projects.push(project);
    }
  }
  let missing = list.projects.iter().filter(|project| !project.path.exists()).map(|project| project.path.clone()).collect();
  Ok(Imported { list, missing })
}
