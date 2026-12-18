//! Setup shared by the tests that need a trusted repository.

use std::path::Path;

/// Trusts the repository at `path`, as Trust This Project does, so that its hooks and programs run. Each folder is its own owner,
/// so tests running side by side do not undo each other.
pub fn trust(path: &Path) {
  ws_git::set_trusted_projects(&path.to_string_lossy(), vec![path.to_owned()]);
}
