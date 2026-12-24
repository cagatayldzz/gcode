//! What it takes to debug one test: the adapter to start and the launch request to give it. A Rust test is built first.

use crate::adapters::{find_lldb, find_program, find_python, Language, DEBUGPY_MISSING, LLDB_MISSING};
use serde_json::{json, Value};
use std::{
  path::{Path, PathBuf},
  time::Duration,
};
use ws_index::test_explorer::rust_target;
use ws_process::{CancelToken, Invocation};

/// How long building a test may take.
const BUILD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Cargo's JSON messages are far longer than what is kept of other programs' output.
const BUILD_OUTPUT: usize = 64 * 1024 * 1024;

/// An adapter to start and what to ask it to launch.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
  /// The adapter program and its arguments.
  pub program: PathBuf,
  pub args: Vec<String>,
  /// The folder the adapter runs in.
  pub cwd: PathBuf,
  /// The adapter kind, as the protocol's `initialize` request names it.
  pub adapter_id: &'static str,
  /// The arguments of the `launch` request.
  pub arguments: Value,
}

/// The launch of one test of a built test executable through LLDB.
pub fn rust_launch(adapter: PathBuf, executable: &Path, package: &Path, test: &str) -> Launch {
  Launch {
    program: adapter,
    args: Vec::new(),
    cwd: package.to_path_buf(),
    adapter_id: "lldb",
    arguments: json!({
      "program": executable,
      // One thread and no capture: stepping stays in one test and its output is seen as it happens.
      "args": [test, "--test-threads=1", "--nocapture"],
      "cwd": package,
      "env": [format!("CARGO_MANIFEST_DIR={}", package.display())],
      "stopOnEntry": false,
    }),
  }
}

/// The launch of one test through `pytest` under debugpy.
pub fn python_launch(python: PathBuf, root: &Path, file: &Path, test: &str) -> Launch {
  Launch {
    args: vec!["-m".into(), "debugpy.adapter".into()],
    cwd: root.to_path_buf(),
    adapter_id: "debugpy",
    arguments: json!({
      "type": "python",
      "module": "pytest",
      "args": [format!("{}::{test}", file.to_string_lossy().replace('\\', "/")), "-s"],
      "cwd": root,
      "python": [&python],
      "console": "internalConsole",
      "redirectOutput": true,
      "justMyCode": true,
    }),
    program: python,
  }
}

/// The test executable for `source` among Cargo's JSON messages. `target` names the integration test the file belongs to; for
/// any other file it is the target rooted at that file, else the library, else the first program.
pub fn test_executable(messages: &str, source: &Path, target: Option<&str>) -> Option<PathBuf> {
  let mut found: Vec<(u8, PathBuf)> = Vec::new();
  for message in messages.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
    if message["reason"] != "compiler-artifact" || message["profile"]["test"] != true {
      continue;
    }
    let Some(executable) = message["executable"].as_str() else { continue };
    let is = |kind: &str| message["target"]["kind"].as_array().is_some_and(|kinds| kinds.iter().any(|item| item == kind));
    let rank = match target {
      Some(name) if is("test") && message["target"]["name"] == name => 0,
      Some(_) => continue,
      None if message["target"]["src_path"].as_str().is_some_and(|path| Path::new(path).ends_with(source)) => 0,
      None if is("lib") || is("rlib") || is("proc-macro") => 1,
      None if is("bin") => 2,
      None => continue,
    };
    found.push((rank, PathBuf::from(executable)));
  }
  found.into_iter().min_by_key(|(rank, _)| *rank).map(|(_, path)| path)
}

/// Finds the adapter and, for Rust, builds the test. `file` is relative to the project folder `root`, and `search_path` is the
/// `PATH` of the user's shell. Runs programs, so it belongs off the interface thread. The error says what to do.
pub fn prepare(root: &Path, file: &Path, name: &str, search_path: &str, cancel: &CancelToken) -> Result<Launch, String> {
  match Language::of(file).ok_or("Only Rust and Python tests can be debugged.")? {
    Language::Python => {
      let python = find_python(root, search_path, cancel).ok_or(DEBUGPY_MISSING)?;
      Ok(python_launch(python, root, file, name))
    }
    Language::Rust => {
      let adapter = find_lldb(search_path, cancel).ok_or(LLDB_MISSING)?;
      let (package, target) = rust_target(root, file);
      let inside = file.strip_prefix(&package).unwrap_or(file);
      let package = root.join(&package);
      let cargo = find_program("cargo", search_path).ok_or("Cargo was not found on your PATH.")?;
      let mut build = Invocation::new(cargo.to_string_lossy())
        .args(["test", "--no-run", "--message-format=json-render-diagnostics", "--manifest-path"])
        .args([package.join("Cargo.toml").to_string_lossy()])
        .current_dir(root)
        .env("PATH", search_path)
        .timeout(BUILD_TIMEOUT)
        .limit(BUILD_OUTPUT)
        .label("build a test to debug");
      if let Some(target) = &target {
        build = build.args(["--test", target]);
      }
      let output = ws_process::run(&build, Some(cancel)).map_err(|failure| failure.to_string())?;
      if !output.success {
        return Err(format!("The test did not build: {}", output.last_line()));
      }
      let executable =
        test_executable(&output.stdout, inside, target.as_deref()).ok_or("Cargo built no test program that holds this file's tests.")?;
      Ok(rust_launch(adapter, &executable, &package, name))
    }
  }
}
