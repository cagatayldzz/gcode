//! Which language server serves a file: the known adapters, what the user configured, and where each program and project
//! root is found. Nothing here runs a program.

use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

/// How to start a language server: a program, its arguments and the project folder it serves. Files that share a root
/// share one server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
  pub program: PathBuf,
  pub args: Vec<String>,
  pub root: PathBuf,
  /// Which language family the server speaks (an [`Adapter::family`]). Two servers of different families can share a root.
  pub family: &'static str,
}

/// What tells the servers of one project apart: where they work and which language they speak.
pub type ServerKey = (PathBuf, &'static str);

impl Server {
  /// The key under which the server's session is kept.
  pub fn key(&self) -> ServerKey {
    (self.root.clone(), self.family)
  }
}

/// A language family the editor can start a server for.
#[derive(Debug, PartialEq, Eq)]
pub struct Adapter {
  pub family: &'static str,
  /// The name shown to the user.
  pub label: &'static str,
  /// The server programs with their arguments, in the order they are tried.
  pub programs: &'static [(&'static str, &'static [&'static str])],
  /// The command that installs the usual server, for the user to run themselves.
  pub install: &'static str,
}

/// Every family with a server, in the order they are listed to the user.
pub const ADAPTERS: &[Adapter] = &[
  Adapter {
    family: "typescript",
    label: "TypeScript and JavaScript",
    programs: &[("typescript-language-server", &["--stdio"])],
    install: "npm install -g typescript-language-server typescript",
  },
  Adapter { family: "rust", label: "Rust", programs: &[("rust-analyzer", &[])], install: "rustup component add rust-analyzer" },
  Adapter {
    family: "python",
    label: "Python",
    programs: &[("pyright-langserver", &["--stdio"]), ("basedpyright-langserver", &["--stdio"]), ("pylsp", &[])],
    install: "npm install -g pyright",
  },
  Adapter { family: "go", label: "Go", programs: &[("gopls", &[])], install: "go install golang.org/x/tools/gopls@latest" },
  Adapter { family: "swift", label: "Swift", programs: &[("sourcekit-lsp", &[])], install: "xcode-select --install" },
  Adapter { family: "cpp", label: "C, C++ and Objective-C", programs: &[("clangd", &[])], install: "brew install llvm" },
];

/// What the user changed about the servers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSettings {
  /// Families whose server is never started.
  pub disabled: BTreeSet<String>,
  /// A program chosen for a family, used instead of the one that would be found. It is started with the arguments of the
  /// family's program of the same name, else of its first program.
  pub programs: BTreeMap<String, PathBuf>,
}

impl ServerSettings {
  /// The chosen program of a family, when it is an absolute path to a file.
  fn chosen(&self, family: &str) -> Option<(PathBuf, Vec<String>)> {
    let program = self.programs.get(family).filter(|program| program.is_absolute() && program.is_file())?;
    let adapter = ADAPTERS.iter().find(|adapter| adapter.family == family)?;
    let name = program.file_stem().and_then(|name| name.to_str()).unwrap_or_default();
    let (_, args) = adapter.programs.iter().find(|(known, _)| *known == name).or_else(|| adapter.programs.first())?;
    Some((program.clone(), arguments(args)))
  }
}

/// The language the protocol calls a file, or `None` for files no server here handles.
pub fn language_id(path: &Path) -> Option<&'static str> {
  match path.extension()?.to_str()? {
    "ts" | "mts" | "cts" => Some("typescript"),
    "tsx" => Some("typescriptreact"),
    "js" | "mjs" | "cjs" => Some("javascript"),
    "jsx" => Some("javascriptreact"),
    "rs" => Some("rust"),
    "py" | "pyi" => Some("python"),
    "go" => Some("go"),
    "swift" => Some("swift"),
    "c" | "h" => Some("c"),
    "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Some("cpp"),
    "m" => Some("objective-c"),
    "mm" => Some("objective-cpp"),
    _ => None,
  }
}

/// The adapter family that serves a protocol language.
pub fn family_of(language: &str) -> &'static str {
  match language {
    "rust" => "rust",
    "python" => "python",
    "go" => "go",
    "swift" => "swift",
    "c" | "cpp" | "objective-c" | "objective-cpp" => "cpp",
    _ => "typescript",
  }
}

/// [`find_server_with`] with nothing configured.
pub fn find_server(file: &Path, trusted_root: Option<&Path>) -> Option<Server> {
  find_server_with(file, trusted_root, &ServerSettings::default())
}

/// The server for a file: the chosen program, else one of the project, the bundled one, or an installed one. Discovery
/// requires the canonical workspace root approved by the user and a file inside it.
pub fn find_server_with(file: &Path, trusted_root: Option<&Path>, settings: &ServerSettings) -> Option<Server> {
  let family = family_of(language_id(file)?);
  if settings.disabled.contains(family) {
    return None;
  }
  let trusted_root = trusted_root?;
  let file = file.canonicalize().ok()?;
  let parent = file.parent().filter(|parent| parent.starts_with(trusted_root))?;
  let ancestors: Vec<&Path> = parent.ancestors().take_while(|folder| folder.starts_with(trusted_root)).collect();
  let root = project_root(family, parent, &ancestors)?;
  let server = |program: PathBuf, args: Vec<String>, root: &Path| Some(Server { program, args, root: root.to_path_buf(), family });
  if let Some((program, args)) = settings.chosen(family) {
    return server(program, args, root);
  }
  match family {
    "typescript" => find_typescript_server(&ancestors, root),
    "python" => {
      // The project's own environment comes before one installed for the user.
      let environment = if cfg!(windows) { "Scripts" } else { "bin" };
      let mut folders: Vec<PathBuf> =
        ancestors.iter().flat_map(|folder| [folder.join(".venv").join(environment), folder.join("venv").join(environment)]).collect();
      folders.extend(tool_folders());
      find_program(family, &folders).and_then(|(program, args)| server(program, args, root))
    }
    _ => find_program(family, &tool_folders()).and_then(|(program, args)| server(program, args, root)),
  }
}

/// The program a family would be served by outside any project, for the settings page: the chosen one, else an installed one.
pub fn installed_program(family: &str, settings: &ServerSettings) -> Option<PathBuf> {
  settings.chosen(family).or_else(|| find_program(family, &tool_folders())).map(|(program, _)| program)
}

/// The folder a family's server works in, or `None` when the file belongs to no project the server understands.
fn project_root<'a>(family: &str, parent: &'a Path, ancestors: &[&'a Path]) -> Option<&'a Path> {
  let holds = |folder: &&&Path, markers: &[&str]| markers.iter().any(|marker| folder.join(marker).exists());
  let nearest = |markers: &[&str]| ancestors.iter().find(|folder| holds(folder, markers)).copied();
  let outermost = |markers: &[&str]| ancestors.iter().rfind(|folder| holds(folder, markers)).copied();
  match family {
    // The outermost Cargo project inside the trusted root is the workspace; a lone file has none to analyze.
    "rust" => outermost(&["Cargo.toml"]),
    "go" => Some(outermost(&["go.work"]).or_else(|| nearest(&["go.mod", ".git"])).unwrap_or(parent)),
    "swift" => Some(nearest(&["Package.swift", ".git"]).unwrap_or(parent)),
    "cpp" => Some(nearest(&["compile_commands.json", "compile_flags.txt", "CMakeLists.txt", ".clangd", "Makefile", ".git"]).unwrap_or(parent)),
    "python" => Some(nearest(&["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt", ".git"]).unwrap_or(parent)),
    _ => Some(nearest(&["tsconfig.json", "jsconfig.json", "package.json", ".git"]).unwrap_or(parent)),
  }
}

/// The TypeScript server: the project's own, then the bundled one, then an installed one.
fn find_typescript_server(ancestors: &[&Path], fallback_root: &Path) -> Option<Server> {
  let platform = format!(
    "typescript-{}-{}",
    match std::env::consts::OS {
      "macos" => "darwin",
      "windows" => "win32",
      other => other,
    },
    match std::env::consts::ARCH {
      "aarch64" => "arm64",
      "x86_64" => "x64",
      other => other,
    }
  );
  let executable = |name: &str| if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
  // Package managers install the server as a `.cmd` launcher on Windows.
  let launcher = if cfg!(windows) { "typescript-language-server.cmd" } else { "typescript-language-server" };
  let found =
    |program: PathBuf, args: &[&str], root: &Path| Some(Server { program, args: arguments(args), root: root.to_path_buf(), family: "typescript" });
  for folder in ancestors {
    let native = folder.join("node_modules/@typescript").join(&platform).join("lib").join(executable("tsc"));
    if native.is_file() {
      return found(native, &["--lsp", "--stdio"], folder);
    }
    let local = folder.join("node_modules/.bin").join(launcher);
    if local.is_file() {
      return found(local, &["--stdio"], folder);
    }
  }
  // A packaged editor can start TypeScript without requiring Node or a separate server installation.
  #[cfg(target_os = "macos")]
  if let Some(program) = bundled_typescript() {
    return found(program, &["--lsp", "--stdio"], fallback_root);
  }
  let program = tool_folders().into_iter().map(|folder| folder.join(launcher)).find(|candidate| candidate.is_file())?;
  found(program, &["--stdio"], fallback_root)
}

/// The folders programs are looked for in: `PATH`, then the places toolchains install to that a desktop launch may not have on it.
fn tool_folders() -> Vec<PathBuf> {
  let mut folders: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
  if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
    folders.push(std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from).join("bin"));
    folders.push(std::env::var_os("GOPATH").map_or_else(|| home.join("go"), PathBuf::from).join("bin"));
    folders.push(home.join(".local/bin"));
  }
  folders.extend(["/opt/homebrew/bin", "/opt/homebrew/opt/llvm/bin", "/usr/local/bin"].map(PathBuf::from));
  folders.into_iter().filter(|folder| folder.is_absolute()).collect()
}

/// The first of a family's programs found in the folders, with the arguments it is started with.
fn find_program(family: &str, folders: &[PathBuf]) -> Option<(PathBuf, Vec<String>)> {
  let adapter = ADAPTERS.iter().find(|adapter| adapter.family == family)?;
  let suffix = if cfg!(windows) { ".exe" } else { "" };
  adapter.programs.iter().find_map(|(name, args)| {
    let program = folders.iter().map(|folder| folder.join(format!("{name}{suffix}"))).find(|candidate| candidate.is_file())?;
    Some((program, arguments(args)))
  })
}

/// Owned copies of an adapter's arguments.
fn arguments(args: &[&str]) -> Vec<String> {
  args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Locate the signed compiler and language server in the running macOS application's resources.
#[cfg(target_os = "macos")]
fn bundled_typescript() -> Option<PathBuf> {
  let executable = std::env::current_exe().ok()?;
  let contents = executable.parent()?.parent()?;
  if executable.parent()?.file_name()? != "MacOS" || contents.file_name()? != "Contents" {
    return None;
  }
  let program = contents.join("Resources/TypeScript/lib/tsc");
  program.is_file().then_some(program)
}
