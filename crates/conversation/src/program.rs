//! Finds and runs an assistant's program where no login shell does it, which is the case on Windows.

use std::{
  ffi::OsStr,
  path::{Path, PathBuf},
};

/// The kinds of file Windows can start, in the order they are preferred. A package manager also puts a shell script without an
/// extension beside its `.cmd` file, which Windows cannot run.
const EXTENSIONS: [&str; 4] = ["exe", "com", "cmd", "bat"];

/// The file that `program` names: a path is checked as it is, a bare name is looked for in the folders of `path`.
pub fn find_program(program: &str, path: &OsStr) -> Option<PathBuf> {
  let named = Path::new(program);
  // A folder in the name says where the program is, so the PATH has no say.
  if named.components().count() > 1 {
    return runnable(named);
  }
  std::env::split_paths(path).filter(|folder| !folder.as_os_str().is_empty()).find_map(|folder| runnable(&folder.join(named)))
}

/// The program and arguments that start `program` without a shell.
pub fn direct(program: &str, path: &OsStr, arguments: &[String]) -> (String, Vec<String>) {
  // One that is not found keeps its name, so that the failure to start it says which program is missing.
  let Some(found) = find_program(program, path) else { return (program.to_string(), arguments.to_vec()) };
  let batch = found.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat"));
  // A batch file cannot be given a line break: starting it would be refused. The lines of an instruction are joined instead.
  let arguments = arguments.iter().map(|argument| if batch { argument.replace("\r\n", " ").replace(['\r', '\n'], " ") } else { argument.clone() });
  (found.to_string_lossy().into_owned(), arguments.collect())
}

/// `file` itself when it has a startable extension, else the first startable file that adds one to it.
fn runnable(file: &Path) -> Option<PathBuf> {
  let startable = file.extension().is_some_and(|extension| EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)));
  if startable && file.is_file() {
    return Some(file.to_path_buf());
  }
  EXTENSIONS.iter().find_map(|extension| {
    // Appended rather than replaced: a name such as `tool.v2` keeps its dot.
    let mut name = file.as_os_str().to_owned();
    name.push(".");
    name.push(extension);
    Some(PathBuf::from(name)).filter(|candidate| candidate.is_file())
  })
}
