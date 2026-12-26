//! What the window keeps for the projects that are not on screen, and the moves in and out of it. No interface in here, so the
//! transitions are tested alone.

use crate::job_scope::{Draft, Drafts};
use std::{
  borrow::Borrow,
  collections::HashMap,
  path::{Path, PathBuf},
};

/// A project, told apart by its folder. Keeps what is kept per project from being keyed by any other path, such as a file's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ProjectId(PathBuf);

impl From<&Path> for ProjectId {
  /// The project in this folder.
  fn from(root: &Path) -> Self {
    Self(root.to_path_buf())
  }
}

impl Borrow<Path> for ProjectId {
  /// Lets a folder look its project up.
  fn borrow(&self) -> &Path {
    &self.0
  }
}

/// The views and commit drafts of the projects that are not open. `V` is what the window shows for one.
#[derive(Debug)]
pub(crate) struct Retained<V> {
  views: HashMap<ProjectId, V>,
  drafts: Drafts,
}

impl<V> Default for Retained<V> {
  /// Nothing kept.
  fn default() -> Self {
    Self { views: HashMap::new(), drafts: Drafts::default() }
  }
}

impl<V> Retained<V> {
  /// The window leaves `root`: keep what it showed and what was typed for it.
  pub(crate) fn leave(&mut self, root: &Path, view: V, draft: Draft) {
    self.views.insert(root.into(), view);
    self.drafts.put_away(root, draft);
  }

  /// The window shows `root` now. Its view and draft are handed over and no longer kept; a project seen for the first time has
  /// neither.
  pub(crate) fn enter(&mut self, root: &Path) -> (Option<V>, Draft) {
    (self.views.remove(root), self.drafts.take(root))
  }

  /// How many projects have a view kept for them.
  pub(crate) fn len(&self) -> usize {
    self.views.len()
  }

  /// The view of a project that is not open, to follow something that changed meanwhile.
  pub(crate) fn view_mut(&mut self, root: &Path) -> Option<&mut V> {
    self.views.get_mut(root)
  }

  /// Every kept view, to follow a file that moved.
  pub(crate) fn views_mut(&mut self) -> impl Iterator<Item = &mut V> {
    self.views.values_mut()
  }

  /// A project that was removed or moved has nothing to come back to.
  pub(crate) fn forget(&mut self, root: &Path) {
    self.views.remove(root);
  }

  /// The commit drafts, for a commit made or taken back in a project that is not open.
  pub(crate) fn drafts(&mut self) -> &mut Drafts {
    &mut self.drafts
  }
}
