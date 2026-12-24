//! What the app works out about a project ahead of time, so that opening a project or a file only has to read the result:
//!
//! - [`ProjectIndex`]: every file the project's Git ignore rules let through, kept on disk and checked with a few `stat` calls
//!   when the project is opened again, and kept current from filesystem events ([`ProjectWatcher`]);
//! - [`scopes`]: the headers of the blocks around a line, for sticky scroll, and [`snippets`]: the texts to insert;
//! - [`structured`]: the bounded readers of the JSON, table and hexadecimal viewers;
//! - [`test_explorer`]: the tests declared in a project's source files, and the command that runs one;
//! - [`packages`]: the packages of a monorepo, found by reading manifests without running anything;
//! - [`fuzzy`]: the matching of a few typed letters against file paths, for opening a file quickly;
//! - [`highlight`]: the colors of `.env` and `.gitignore` files, worked out once for the whole text as runs that cover it.
//!
//! The crate knows nothing of the interface: roles stand for colors, and the interface maps them to its theme.

pub mod fuzzy;
pub mod highlight;
mod index;
pub mod packages;
pub mod scopes;
pub mod snippets;
pub mod structured;
pub mod test_explorer;
mod watch;

pub use index::{FileEntry, IndexInfo, Opened, ProjectIndex};
pub use watch::{Batch, ProjectWatcher};
