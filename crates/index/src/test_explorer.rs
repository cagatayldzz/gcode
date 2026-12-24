//! Finds a project's tests by reading its source files, and says which command runs one. Nothing is built or started to find
//! them, so the list is what the files declare: Rust `#[test]` functions, `test`/`it` calls in JavaScript and TypeScript test
//! files, Go `Test` functions and Python `test_` functions.

use std::{
  fs,
  path::{Path, PathBuf},
};

/// A file larger than this is not searched for tests.
const MAX_FILE_BYTES: u64 = 512 * 1024;

/// One declared test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCase {
  /// The file, below the project folder.
  pub file: PathBuf,
  /// The name the test runner knows it by; a Python method carries its class (`TestX::test_y`).
  pub name: String,
  /// The line of the declaration, counted from 0.
  pub line: usize,
}

/// The languages whose tests are recognized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
  Rust,
  Script,
  Go,
  Python,
}

/// Which language's tests `file` may hold; a JavaScript, Go or Python file only counts when its name says it is a test.
fn kind(file: &Path) -> Option<Kind> {
  let name = file.file_name()?.to_str()?;
  let (stem, extension) = name.rsplit_once('.')?;
  match extension {
    "rs" => Some(Kind::Rust),
    "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" if stem.ends_with(".test") || stem.ends_with(".spec") => Some(Kind::Script),
    "go" if stem.ends_with("_test") => Some(Kind::Go),
    "py" if stem.starts_with("test_") || stem.ends_with("_test") => Some(Kind::Python),
    _ => None,
  }
}

/// The identifier `text` starts with.
fn identifier(text: &str) -> &str {
  let end = text.find(|character: char| !(character.is_alphanumeric() || character == '_')).unwrap_or(text.len());
  &text[..end]
}

/// The name of the function a line of Rust declares.
fn rust_function(line: &str) -> Option<&str> {
  let at = line.find("fn ")?;
  // Only modifiers may stand before `fn`: a call or a string that mentions it is not a declaration.
  let before = line[..at].split_whitespace().all(|word| matches!(word, "pub" | "async" | "unsafe" | "const") || word.starts_with("pub("));
  before.then(|| identifier(&line[at + 3..])).filter(|name| !name.is_empty())
}

/// The quoted first argument of `test(…)` or `it(…)` on a line, also with `.only`, `.skip` and `.concurrent`.
fn script_test(line: &str) -> Option<&str> {
  let rest = line.strip_prefix("test").or_else(|| line.strip_prefix("it"))?;
  let rest = [".only", ".skip", ".concurrent"].iter().find_map(|modifier| rest.strip_prefix(modifier)).unwrap_or(rest);
  let rest = rest.strip_prefix('(')?.trim_start();
  let quote = rest.chars().next().filter(|character| matches!(character, '"' | '\'' | '`'))?;
  let rest = &rest[1..];
  let name = &rest[..rest.find(quote)?];
  // A name built at run time cannot be chosen by its text.
  (!name.is_empty() && !(quote == '`' && name.contains("${"))).then_some(name)
}

/// The tests that `text`, the contents of `file`, declares, in the order they are written.
pub fn find_tests(file: &Path, text: &str) -> Vec<TestCase> {
  let Some(kind) = kind(file) else { return Vec::new() };
  let mut found = Vec::new();
  let mut marked = false;
  let mut class: Option<(usize, String)> = None;
  for (number, line) in text.lines().enumerate() {
    let trimmed = line.trim_start();
    let name = match kind {
      Kind::Rust => {
        if let Some(attribute) = trimmed.strip_prefix("#[") {
          // `#[test]`, `#[tokio::test]`, `#[gpui::test(iterations = 3)]`; not `#[cfg(test)]`.
          let path = attribute.split(['(', ']']).next().unwrap_or_default();
          marked |= path == "test" || path.ends_with("::test");
          rust_function(trimmed.split_once(']').map_or("", |(_, rest)| rest)).filter(|_| marked).map(str::to_string)
        } else if trimmed.is_empty() || trimmed.starts_with("//") {
          None
        } else {
          let name = rust_function(trimmed).filter(|_| marked).map(str::to_string);
          marked = false;
          name
        }
      }
      Kind::Script => script_test(trimmed).map(str::to_string),
      Kind::Go => line.strip_prefix("func ").map(identifier).filter(|name| name.starts_with("Test") && *name != "TestMain").map(str::to_string),
      Kind::Python => {
        let indent = line.len() - trimmed.len();
        if let Some(rest) = trimmed.strip_prefix("class ") {
          class = Some((indent, identifier(rest).to_string()));
        } else if !trimmed.is_empty() && class.as_ref().is_some_and(|(at, _)| indent <= *at) && !trimmed.starts_with('#') {
          class = None;
        }
        let function = trimmed.strip_prefix("async ").unwrap_or(trimmed).strip_prefix("def ").map(identifier);
        function.filter(|name| name.starts_with("test_")).map(|name| match &class {
          Some((_, class)) => format!("{class}::{name}"),
          None => name.to_string(),
        })
      }
    };
    if let Some(name) = name {
      found.push(TestCase { file: file.to_path_buf(), name, line: number });
      marked = false;
    }
  }
  found
}

/// The test the cursor on `line` is in: the last one declared at or above it.
pub fn test_at(tests: &[TestCase], line: usize) -> Option<&TestCase> {
  // An attribute or decorator stands a line or two above the name it marks.
  tests.iter().rev().find(|test| test.line <= line + 2)
}

/// The tests of the listed files below `root`, at most `limit`. Returns them and whether there were more.
pub fn discover(root: &Path, files: impl IntoIterator<Item = PathBuf>, limit: usize) -> (Vec<TestCase>, bool) {
  let mut found = Vec::new();
  for file in files {
    if kind(&file).is_none() {
      continue;
    }
    let path = root.join(&file);
    if !fs::metadata(&path).is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_FILE_BYTES) {
      continue;
    }
    let Ok(text) = fs::read_to_string(&path) else { continue };
    found.extend(find_tests(&file, &text));
    if found.len() > limit {
      found.truncate(limit);
      return (found, true);
    }
  }
  (found, false)
}

/// The nearest folder at or above the file's, down to the project folder, that holds `manifest`.
fn package_of(root: &Path, file: &Path, manifest: &str) -> PathBuf {
  file.ancestors().skip(1).find(|folder| root.join(folder).join(manifest).is_file()).unwrap_or(Path::new("")).to_path_buf()
}

/// The package folder of a Rust file, below the project folder, and the name of the integration test it belongs to, if any.
pub fn rust_target(root: &Path, file: &Path) -> (PathBuf, Option<String>) {
  let package = package_of(root, file, "Cargo.toml");
  // A file directly in `tests/` is a target of its own, as is each folder there.
  let inside = file.strip_prefix(&package).unwrap_or(file);
  let mut parts = inside.components().map(|part| Path::new(part.as_os_str()));
  let target = (parts.next() == Some(Path::new("tests")))
    .then(|| parts.next().and_then(Path::file_stem))
    .flatten()
    .map(|stem| stem.to_string_lossy().into_owned());
  (package, target)
}

/// A path as a command names it, with forward slashes.
fn slashed(path: &Path) -> String {
  path.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// One literal word of a shell line. `cmd.exe` has no single quotes; there the characters it cannot hold are left out.
fn quote(word: &str, windows: bool) -> String {
  if !word.is_empty() && word.chars().all(|character| character.is_ascii_alphanumeric() || "-_./:".contains(character)) {
    word.to_string()
  } else if windows {
    format!("\"{}\"", word.replace(['"', '%'], ""))
  } else {
    format!("'{}'", word.replace('\'', "'\\''"))
  }
}

/// A test name as a pattern that matches only those letters.
fn literal_pattern(name: &str) -> String {
  name.chars().fold(String::new(), |mut pattern, character| {
    if "\\^$.|?*+()[]{}".contains(character) {
      pattern.push('\\');
    }
    pattern.push(character);
    pattern
  })
}

/// The command line that runs one test of the project at `root`, started in the project folder.
pub fn command(root: &Path, test: &TestCase, windows: bool) -> Option<String> {
  let file = &test.file;
  Some(match kind(file)? {
    Kind::Rust => {
      let (package, target) = rust_target(root, file);
      let manifest = slashed(&package.join("Cargo.toml"));
      let target = target.map(|stem| format!(" --test {}", quote(&stem, windows)));
      format!("cargo test --manifest-path {}{} -- {}", quote(&manifest, windows), target.unwrap_or_default(), quote(&test.name, windows))
    }
    Kind::Go => {
      let folder = file.parent().map(slashed).filter(|folder| !folder.is_empty()).map_or(".".to_string(), |folder| format!("./{folder}"));
      format!("go test {} -run {}", quote(&folder, windows), quote(&format!("^{}$", test.name), windows))
    }
    Kind::Python => format!("python -m pytest {}", quote(&format!("{}::{}", slashed(file), test.name), windows)),
    Kind::Script => {
      let package = package_of(root, file, "package.json");
      let manifest = fs::read_to_string(root.join(&package).join("package.json")).unwrap_or_default();
      let inside = quote(&slashed(file.strip_prefix(&package).unwrap_or(file)), windows);
      let name = quote(&literal_pattern(&test.name), windows);
      let bun = [&package, Path::new("")].iter().any(|folder| ["bun.lock", "bun.lockb"].iter().any(|lock| root.join(folder).join(lock).is_file()));
      // The runner the package names wins over the package manager's own.
      let run = if manifest.contains("\"vitest\"") {
        format!("npx vitest run {inside} -t {name}")
      } else if manifest.contains("\"jest\"") {
        format!("npx jest {inside} -t {name}")
      } else if bun {
        format!("bun test {inside} -t {name}")
      } else {
        format!("node --test --test-name-pattern={name} {inside}")
      };
      if package.as_os_str().is_empty() {
        run
      } else {
        format!("cd {} && {run}", quote(&slashed(&package), windows))
      }
    }
  })
}
