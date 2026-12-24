//! Which debug adapter serves a file and where the installed one is. Nothing is downloaded or installed.

use std::{
  path::{Path, PathBuf},
  time::Duration,
};
use ws_process::{CancelToken, Invocation};

/// Shown when no LLDB adapter is installed.
pub const LLDB_MISSING: &str =
  "Debugging Rust needs lldb-dap, which was not found. Install LLVM (macOS: brew install llvm, or the Xcode command line tools) and try again.";

/// Shown when no Python interpreter can import the adapter.
pub const DEBUGPY_MISSING: &str =
  "Debugging Python needs debugpy and pytest, which this project's Python cannot import. Install them with: python -m pip install debugpy pytest";

/// How long a program that only answers where or whether may take.
const PROBE: Duration = Duration::from_secs(20);

/// The languages whose tests can be debugged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
  Rust,
  Python,
}

impl Language {
  /// The language of a file, or `None` when it cannot be debugged.
  pub fn of(file: &Path) -> Option<Self> {
    match file.extension()?.to_str()? {
      "rs" => Some(Self::Rust),
      "py" => Some(Self::Python),
      _ => None,
    }
  }
}

/// The first file called `name` in the folders of `search_path`, a value like `PATH`.
pub fn find_program(name: &str, search_path: &str) -> Option<PathBuf> {
  let suffix = if cfg!(windows) { ".exe" } else { "" };
  std::env::split_paths(search_path)
    .filter(|folder| folder.is_absolute())
    .map(|folder| folder.join(format!("{name}{suffix}")))
    .find(|candidate| candidate.is_file())
}

/// The installed LLDB adapter: on the search path, where LLVM installs it, or the one of the Xcode tools.
pub fn find_lldb(search_path: &str, cancel: &CancelToken) -> Option<PathBuf> {
  let found = ["lldb-dap", "lldb-vscode"].iter().find_map(|name| find_program(name, search_path));
  let installed =
    || ["/opt/homebrew/opt/llvm/bin/lldb-dap", "/usr/local/opt/llvm/bin/lldb-dap"].iter().map(PathBuf::from).find(|candidate| candidate.is_file());
  found.or_else(installed).or_else(|| {
    // The command line tools keep their programs off the path; `xcrun` knows where.
    cfg!(target_os = "macos").then_some(())?;
    let output = ws_process::run(&Invocation::new("/usr/bin/xcrun").args(["-f", "lldb-dap"]).timeout(PROBE), Some(cancel)).ok()?;
    output.success.then(|| PathBuf::from(output.stdout.trim())).filter(|path| path.is_file())
  })
}

/// The Python that runs the project's tests and can import the adapter: the project's own environment before an installed one.
pub(crate) fn find_python(root: &Path, search_path: &str, cancel: &CancelToken) -> Option<PathBuf> {
  let inside = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
  let environment = [".venv", "venv"].iter().map(|folder| root.join(folder).join(inside)).find(|candidate| candidate.is_file());
  // A project with an environment of its own has its packages there, so an installed Python is not asked in its place.
  let python = environment.or_else(|| ["python3", "python"].iter().find_map(|name| find_program(name, search_path)))?;
  let probe = Invocation::new(python.to_string_lossy()).args(["-c", "import debugpy, pytest"]).current_dir(root).timeout(PROBE);
  ws_process::run(&probe, Some(cancel)).is_ok_and(|output| output.success).then_some(python)
}
