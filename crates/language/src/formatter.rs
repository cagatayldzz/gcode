//! Whole-document formatting with a program that reads the text on its standard input and prints the result, for the files whose
//! language server cannot format (or does not exist): the project's own formatter when it has one, else `rustfmt`, `gofmt` or Biome
//! run by Bun.

use std::{
  io::{Read, Write},
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// How long a formatter may run before it is stopped; Bun may have to download Biome the first time.
const FORMAT_TIMEOUT: Duration = Duration::from_secs(30);

/// Folders searched for a program besides `PATH`, because an application started from the Dock gets a short `PATH`. A `~/`
/// prefix means the user's home folder.
const EXTRA_FOLDERS: [&str; 6] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin", "~/.cargo/bin", "~/.bun/bin", "~/go/bin"];

/// Files that make Prettier the project's formatter.
const PRETTIER_CONFIGS: [&str; 9] = [
  ".prettierrc",
  ".prettierrc.json",
  ".prettierrc.yaml",
  ".prettierrc.yml",
  ".prettierrc.js",
  ".prettierrc.cjs",
  ".prettierrc.mjs",
  "prettier.config.js",
  "prettier.config.mjs",
];

/// Extensions Biome formats when the project has no formatter of its own.
const BIOME_EXTENSIONS: [&str; 12] = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "json", "jsonc", "css", "graphql"];

/// A program that formats one file's text: it is run in `folder` with `args` and fed the text on its standard input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formatter {
  pub program: PathBuf,
  pub args: Vec<String>,
  pub folder: PathBuf,
  /// The project configured this formatter, so it goes before a language server's formatting.
  pub project: bool,
}

/// Picks the formatter for `file`. A formatter the project configures (Biome, Prettier or Bun) comes
/// first, but only inside `trusted_root`, the folder the user approved, because it is project code. Without one: `rustfmt` for
/// Rust, `gofmt` for Go, and Biome through `bun x` for JavaScript, TypeScript, JSON and CSS (also approval-gated, since Bun
/// would prefer a copy in the project). `None` when nothing fits or the program is not installed.
pub fn find_formatter(file: &Path, trusted_root: Option<&Path>) -> Option<Formatter> {
  let folder = file.parent()?.to_path_buf();
  let extension = file.extension()?.to_str()?;
  let name = file.to_string_lossy().into_owned();
  // The project's choice wins over the defaults.
  if let Some(root) = trusted_root.filter(|root| file.starts_with(root)) {
    if let Some(found) = project_formatter(file, root, &folder, &name) {
      return Some(found);
    }
  }
  match extension {
    "rs" => {
      let edition = rust_edition(file).unwrap_or_else(|| "2021".into());
      Some(Formatter {
        program: find_program("rustfmt")?,
        args: vec!["--emit".into(), "stdout".into(), "--edition".into(), edition],
        folder,
        project: false,
      })
    }
    "go" => Some(Formatter { program: find_program("gofmt")?, args: Vec::new(), folder, project: false }),
    extension if trusted_root.is_some_and(|root| file.starts_with(root)) && BIOME_EXTENSIONS.contains(&extension) => Some(Formatter {
      program: find_program("bun")?,
      args: vec!["x".into(), "@biomejs/biome".into(), "format".into(), format!("--stdin-file-path={name}")],
      folder,
      project: false,
    }),
    _ => None,
  }
}

/// Finds the nearest project formatter configuration. Biome and Prettier run from the project's `node_modules/.bin`.
fn project_formatter(file: &Path, root: &Path, folder: &Path, name: &str) -> Option<Formatter> {
  let extension = file.extension()?.to_str()?;
  for ancestor in folder.ancestors().take_while(|ancestor| ancestor.starts_with(root)) {
    let bin = ancestor.join("node_modules/.bin");
    let biome = bin.join("biome");
    if (ancestor.join("biome.json").is_file() || ancestor.join("biome.jsonc").is_file()) && biome.is_file() && BIOME_EXTENSIONS.contains(&extension) {
      return Some(Formatter {
        program: biome,
        args: vec!["format".into(), format!("--stdin-file-path={name}")],
        folder: ancestor.to_path_buf(),
        project: true,
      });
    }
    let prettier = bin.join("prettier");
    let configured = PRETTIER_CONFIGS.iter().any(|config| ancestor.join(config).is_file())
      || std::fs::read_to_string(ancestor.join("package.json")).is_ok_and(|text| text.contains("\"prettier\":"));
    if configured && prettier.is_file() {
      return Some(Formatter { program: prettier, args: vec![format!("--stdin-filepath={name}")], folder: ancestor.to_path_buf(), project: true });
    }
    // Run Bun's built-in formatter from the configuration folder so its options apply to the open buffer.
    if BIOME_EXTENSIONS.contains(&extension)
      && std::fs::read_to_string(ancestor.join("bunfig.toml"))
        .is_ok_and(|text| text.lines().any(|line| line.split('#').next().is_some_and(|line| line.trim() == "[fmt]")))
    {
      let Some(program) = find_program("bun") else { continue };
      return Some(Formatter {
        program,
        args: vec!["fmt".into(), "--no-script".into(), format!("--stdin-filepath={name}")],
        folder: ancestor.to_path_buf(),
        project: true,
      });
    }
  }
  None
}

/// The Rust edition the file's package or workspace names (`edition = "2024"`), looking in the `Cargo.toml` files above it.
fn rust_edition(file: &Path) -> Option<String> {
  file.ancestors().skip(1).find_map(|folder| {
    let manifest = std::fs::read_to_string(folder.join("Cargo.toml")).ok()?;
    let line = manifest.lines().map(str::trim).find(|line| line.starts_with("edition") && line.contains('"'))?;
    Some(line.split('"').nth(1)?.to_string())
  })
}

/// Finds an installed program on `PATH` or in the usual install folders.
pub fn find_program(name: &str) -> Option<PathBuf> {
  let home = std::env::var_os("HOME").map(PathBuf::from);
  let mut folders: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
  folders.extend(EXTRA_FOLDERS.iter().filter_map(|folder| match folder.strip_prefix("~/") {
    Some(rest) => home.as_ref().map(|home| home.join(rest)),
    None => Some(PathBuf::from(folder)),
  }));
  folders.into_iter().filter(|folder| folder.is_absolute()).map(|folder| folder.join(name)).find(|candidate| candidate.is_file())
}

impl Formatter {
  /// Formats `source` and returns the result. Blocks until the program ends or [`FORMAT_TIMEOUT`] passes, so call it off the
  /// interface thread. A program that fails (a syntax error, say) gives its own message.
  pub fn format(&self, source: &str) -> Result<String, String> {
    let mut command = Command::new(&self.program);
    // Formatting happens while typing or saving, so no console window may flash up on Windows.
    ws_process::hide_console(&mut command);
    let mut child = command
      .args(&self.args)
      .current_dir(&self.folder)
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|error| format!("Could not start {}: {error}", self.program.display()))?;
    // The text goes in and the output comes out on their own threads, so a full pipe cannot stall the program.
    let mut stdin = child.stdin.take().ok_or("The formatter has no input.")?;
    let text = source.to_string();
    let writer = std::thread::spawn(move || {
      let _ = stdin.write_all(text.as_bytes());
    });
    let mut stdout = child.stdout.take().ok_or("The formatter has no output.")?;
    let mut stderr = child.stderr.take().ok_or("The formatter has no error output.")?;
    let out = std::thread::spawn(move || {
      let mut text = String::new();
      let _ = stdout.read_to_string(&mut text);
      text
    });
    let err = std::thread::spawn(move || {
      let mut text = String::new();
      let _ = stderr.read_to_string(&mut text);
      text
    });
    let started = Instant::now();
    let status = loop {
      match child.try_wait().map_err(|error| error.to_string())? {
        Some(status) => break status,
        None if started.elapsed() > FORMAT_TIMEOUT => {
          let _ = child.kill();
          let _ = child.wait();
          return Err("The formatter took too long and was stopped.".into());
        }
        None => std::thread::sleep(Duration::from_millis(15)),
      }
    };
    let _ = writer.join();
    let (formatted, said) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
      let said = said.trim();
      return Err(if said.is_empty() { format!("{} failed.", self.program.display()) } else { said.to_string() });
    }
    Ok(formatted)
  }
}
