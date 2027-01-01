//! File selection and the index transaction around Git's native commit.

use git2::{ErrorCode, Oid, Repository};
use std::{
  collections::HashSet,
  ffi::{OsStr, OsString},
  fs::{self, File, OpenOptions},
  io,
  path::{Component, Path, PathBuf},
  process::{Output, Stdio},
};

/// Git committed successfully, but the caller may need to show a warning before any follow-up operation.
#[derive(Debug, PartialEq, Eq)]
pub struct CommitOutcome {
  pub id: String,
  pub warning: Option<String>,
}

/// Commits the selected working-tree files and preserves unrelated staged changes.
pub fn commit(path: &Path, files: &[PathBuf], summary: &str, description: &str) -> Result<CommitOutcome, String> {
  build_commit(path, files, summary, description, false, false, &mut |_| Ok(()))
}

/// Amends an unpublished, non-merge commit with the selected files or only a new message.
pub fn amend_commit(path: &Path, files: &[PathBuf], summary: &str, description: &str) -> Result<CommitOutcome, String> {
  build_commit(path, files, summary, description, true, false, &mut |_| Ok(()))
}

/// Commits the current index, including any changes staged from the terminal.
pub fn commit_staged(path: &Path, summary: &str, description: &str) -> Result<CommitOutcome, String> {
  build_commit(path, &[], summary, description, false, true, &mut |_| Ok(()))
}

/// A look at the repository that can still refuse a commit once Git's index is locked.
pub(crate) type Check<'a> = dyn FnMut(&Repository) -> Result<(), String> + 'a;

/// [`commit_staged`] that asks `check` first, while nothing else can stage.
pub(crate) fn commit_checked(path: &Path, summary: &str, description: &str, check: &mut Check) -> Result<CommitOutcome, String> {
  build_commit(path, &[], summary, description, false, true, check)
}

/// Captures the commit and reference identity used to guard an index transaction.
#[derive(PartialEq, Eq)]
pub(crate) struct Head {
  branch: Option<Vec<u8>>,
  pub(crate) tip: Option<Oid>,
}

impl Head {
  /// Snapshot HEAD before starting an operation that may update the current reference.
  pub(crate) fn read(repository: &Repository) -> Result<Self, String> {
    let reference = repository.find_reference("HEAD").map_err(message)?;
    let branch = reference.symbolic_target_bytes().map(<[u8]>::to_vec);
    let tip = match repository.head() {
      Ok(head) => Some(head.peel_to_commit().map_err(message)?.id()),
      Err(error) if error.code() == ErrorCode::UnbornBranch => None,
      Err(error) => return Err(message(error)),
    };
    Ok(Self { branch, tip })
  }
}

/// Hold Git's real index lock throughout, even when a hook fails. Git writes its own locks beside the isolated index.
struct IndexLock(PathBuf);

impl IndexLock {
  /// Acquire Git's index lock without replacing a lock owned by another process.
  fn acquire(index: &Path) -> Result<Self, String> {
    let mut name = index.as_os_str().to_os_string();
    name.push(".lock");
    let lock = PathBuf::from(name);
    OpenOptions::new().create_new(true).write(true).open(&lock).map_err(|error| {
      if error.kind() == io::ErrorKind::AlreadyExists {
        "Git's index is locked. Finish the other Git operation and retry.".to_string()
      } else {
        format!("Could not lock Git's index: {error}")
      }
    })?;
    Ok(Self(lock))
  }
}

impl Drop for IndexLock {
  /// Release the index lock on early returns and failure paths.
  fn drop(&mut self) {
    let _ = fs::remove_file(&self.0);
  }
}

/// Owns the lock and temporary indexes used to prepare index changes before publication.
pub(crate) struct IndexTransaction {
  pub(crate) scratch: tempfile::TempDir,
  pub(crate) shadow: PathBuf,
  real: PathBuf,
  _lock: IndexLock,
}

impl IndexTransaction {
  /// Lock the real index and prepare private copies for the transaction.
  pub(crate) fn open(repository: &Repository, workdir: &Path) -> Result<Self, String> {
    let real = repository.path().join("index");
    let lock = IndexLock::acquire(&real)?;
    let scratch = tempfile::Builder::new().prefix("index-").tempdir_in(repository.path()).map_err(|error| error.to_string())?;
    let shadow = scratch.path().join("index");
    match fs::copy(&real, &shadow) {
      Ok(_) => {}
      Err(error) if error.kind() == io::ErrorKind::NotFound => {
        run(workdir, &shadow, "read-tree", ["--empty"])?;
      }
      Err(error) => return Err(format!("Could not copy Git's index: {error}")),
    }
    Ok(Self { scratch, shadow, real, _lock: lock })
  }

  /// Move the prepared index into place after the repository operation succeeds.
  pub(crate) fn publish(&self) -> Result<(), String> {
    File::open(&self.shadow).and_then(|file| file.sync_all()).and_then(|()| fs::rename(&self.shadow, &self.real)).map_err(|error| error.to_string())
  }
}

/// Reject paths outside the repository before passing them to Git.
pub(crate) fn validate_paths(files: &[PathBuf]) -> Result<(), String> {
  if files.iter().any(|path| path.as_os_str().is_empty() || path.components().any(|part| !matches!(part, Component::Normal(_)))) {
    return Err("Select files inside the repository.".into());
  }
  Ok(())
}

/// The place of `file` in the working folder, refused when it would leave the repository: a path with `..` or an absolute part, or
/// one below a symbolic link, which could point anywhere. The file itself may be a link; callers look at it without following it.
pub(crate) fn confined(workdir: &Path, file: &Path) -> Result<PathBuf, String> {
  validate_paths(std::slice::from_ref(&file.to_path_buf()))?;
  let mut parent = workdir.to_path_buf();
  for part in file.parent().into_iter().flat_map(Path::components) {
    parent.push(part);
    if fs::symlink_metadata(&parent).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
      return Err(format!("{} is behind a symbolic link.", file.display()));
    }
  }
  Ok(workdir.join(file))
}

/// Prepare the requested commit in a temporary index and reconcile the real index afterward.
fn build_commit(
  path: &Path,
  files: &[PathBuf],
  summary: &str,
  description: &str,
  amend: bool,
  staged: bool,
  check: &mut Check,
) -> Result<CommitOutcome, String> {
  let summary = summary.trim();
  if summary.is_empty() {
    return Err("Write a summary for the commit.".into());
  }
  if files.is_empty() && !amend && !staged {
    return Err("Choose at least one file to commit.".into());
  }
  validate_paths(files)?;
  let repository = Repository::discover(path).map_err(message)?;
  let workdir = repository.workdir().ok_or("The repository has no working folder.")?;
  let index = IndexTransaction::open(&repository, workdir)?;
  super::operation::require_idle(&repository)?;
  // What the caller reviewed is compared under the lock.
  check(&repository)?;
  let before = Head::read(&repository)?;
  if amend {
    let last = repository.find_commit(before.tip.ok_or("There is no commit to amend.")?).map_err(message)?;
    if last.parent_count() > 1 {
      return Err("A merge commit cannot be amended here.".into());
    }
    if super::on_remote(&repository, last.id()) {
      return Err("This commit is already on the remote; amending it would rewrite published history.".into());
    }
  }
  let shadow = &index.shadow;
  let existing_stage =
    if staged { Vec::new() } else { run(workdir, shadow, "diff", ["--cached", "--name-only", "--no-renames", "-z", "--"])?.stdout };
  let saved_stage: HashSet<_> = paths(&existing_stage).collect();

  // Register new paths in the isolated index so Git's path-only commit accepts them. Git reads their actual content at commit time.
  let selected: Vec<_> = files.iter().map(|file| literal(file.as_os_str())).collect();
  if !files.is_empty() {
    let tracked = run(
      workdir,
      shadow,
      "ls-files",
      [OsStr::new("--cached"), OsStr::new("-z"), OsStr::new("--")].into_iter().chain(selected.iter().map(OsString::as_os_str)),
    )?;
    let tracked: HashSet<_> = paths(&tracked.stdout).collect();
    let mut new_paths = Vec::new();
    for (file, pathspec) in files.iter().zip(&selected) {
      let known = tracked.contains(file.as_os_str());
      match fs::symlink_metadata(workdir.join(file)) {
        Ok(metadata) if metadata.is_dir() && !known => return Err(format!("Select individual files inside {}.", file.display())),
        Ok(_) if !known => new_paths.push(pathspec.as_os_str()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not read {}: {error}", file.display())),
      }
    }
    if !new_paths.is_empty() {
      run(workdir, shadow, "add", [OsStr::new("--intent-to-add"), OsStr::new("--")].into_iter().chain(new_paths))?;
    }
  }
  let message_path = index.scratch.path().join("message");
  let description = description.trim();
  let text = if description.is_empty() { summary.to_owned() } else { format!("{summary}\n\n{description}") };
  fs::write(&message_path, text).map_err(|error| format!("Could not prepare the commit message: {error}"))?;
  super::operation::require_idle(&repository)?;
  if Head::read(&repository)? != before {
    return Err("HEAD changed while preparing the commit. Review the selection and try again.".into());
  }

  let mut arguments = vec![OsStr::new("--cleanup=verbatim"), OsStr::new("--file"), message_path.as_os_str()];
  if amend {
    arguments.push(OsStr::new("--amend"));
  }
  if !staged {
    arguments.extend([OsStr::new("--only"), OsStr::new("--")]);
    arguments.extend(selected.iter().map(OsString::as_os_str));
  }
  let output = execute(workdir, shadow, "commit", arguments)?;
  let after = Head::read(&repository);
  if !output.status.success() {
    let error = failure(&output);
    if after.as_ref().is_ok_and(|after| after == &before) {
      return Err(error);
    }
    if let Ok(Head { tip: Some(id), .. }) = after {
      return Err(format!("Git reported an error and HEAD moved to {}. Review history and staged changes before retrying. {error}", short(id)));
    }
    return Err(format!("Git reported a commit error and HEAD could not be verified. Review the repository before retrying. {error}"));
  }

  let Ok(after @ Head { tip: Some(id), .. }) = after else {
    return Ok(CommitOutcome {
      id: String::new(),
      warning: Some("Git reported success, but the new HEAD could not be read. Refresh the repository before making another commit.".into()),
    });
  };
  if after.branch != before.branch {
    return Ok(CommitOutcome {
      id: short(id),
      warning: Some("Git reported success, but the checked-out branch changed. Review the commit and index.".into()),
    });
  }
  let result = (|| {
    if !staged {
      reconcile_index(workdir, shadow, before.tip, id, selected, &saved_stage)?;
    }
    if Head::read(&repository)? != after {
      return Err("HEAD moved again before the index could be published.".into());
    }
    index.publish()
  })();
  Ok(CommitOutcome {
    id: short(id),
    warning: result
      .err()
      .map(|error| format!("Committed {}, but could not update the index. Review staged changes before the next commit. {error}", short(id))),
  })
}

/// Rebuild the post-commit index while preserving stage entries outside the committed selection.
fn reconcile_index(
  workdir: &Path,
  shadow: &Path,
  old: Option<Oid>,
  id: Oid,
  mut reset: Vec<OsString>,
  saved_stage: &HashSet<&OsStr>,
) -> Result<(), String> {
  let tip = id.to_string();
  let mut diff = vec!["--root", "--no-commit-id", "--name-only", "--no-renames", "-r", "-z"];
  let previous = old.map(|id| id.to_string());
  diff.extend(previous.as_deref());
  diff.push(&tip);
  let changes = run(workdir, shadow, "diff-tree", diff)?;
  // The hook may stage a fix or add a generated file. Align newly committed paths unless they had unrelated staging.
  for path in paths(&changes.stdout) {
    if !saved_stage.contains(path) {
      let path = literal(path);
      if !reset.contains(&path) {
        reset.push(path);
      }
    }
  }
  if !reset.is_empty() {
    run(
      workdir,
      shadow,
      "reset",
      [OsStr::new("--quiet"), OsStr::new(&tip), OsStr::new("--")].into_iter().chain(reset.iter().map(OsString::as_os_str)),
    )?;
  }
  Ok(())
}

/// Pass a repository path to Git without interpreting it as a pattern.
pub(crate) fn literal(path: &OsStr) -> OsString {
  let mut spec = OsString::from(":(top,literal)");
  spec.push(path);
  spec
}

/// Read NUL-delimited Git output using the platform path encoding.
pub(crate) fn paths(output: &[u8]) -> impl Iterator<Item = &OsStr> {
  output.split(|byte| *byte == 0).filter(|path| !path.is_empty()).filter_map(git_path)
}

/// Preserve native path bytes from Git on Unix.
#[cfg(unix)]
pub(crate) fn git_path(bytes: &[u8]) -> Option<&OsStr> {
  use std::os::unix::ffi::OsStrExt as _;

  Some(OsStr::from_bytes(bytes))
}

/// Decode the UTF-8 paths emitted by Git for Windows.
#[cfg(windows)]
pub(crate) fn git_path(bytes: &[u8]) -> Option<&OsStr> {
  std::str::from_utf8(bytes).ok().map(OsStr::new)
}

/// Produce the abbreviated commit identity reported to the interface.
fn short(id: Oid) -> String {
  id.to_string()[..7].to_owned()
}

fn message(error: git2::Error) -> String {
  error.message().to_owned()
}

/// Extract the Git diagnostic to display when a commit command fails.
fn failure(output: &Output) -> String {
  let mut lines: Vec<String> = [output.stderr.as_slice(), output.stdout.as_slice()]
    .into_iter()
    .flat_map(|bytes| String::from_utf8_lossy(bytes).lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect::<Vec<_>>())
    .collect();
  lines.truncate(12);
  if lines.is_empty() {
    format!("Git exited with {}.", output.status)
  } else {
    lines.join("\n").chars().take(3000).collect()
  }
}

/// Run a Git command with the transaction's temporary index and check its exit status.
pub(crate) fn run(workdir: &Path, index: &Path, command: &str, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output, String> {
  let output = execute(workdir, index, command, args)?;
  if output.status.success() {
    Ok(output)
  } else {
    Err(failure(&output))
  }
}

/// Runs a command keeping only the start and the end of what it and its hooks print, both channels together, as its `stderr`.
fn bounded_output(mut command: std::process::Command) -> std::io::Result<Output> {
  use std::io::Read as _;
  let (mut output, writer) = std::io::pipe()?;
  let mut child = command.stdout(writer.try_clone()?).stderr(writer).spawn()?;
  // The command still holds the writing ends, and the output ends only once every one of them is closed.
  drop(command);
  let (mut kept, mut buffer) = (super::OutputTail::default(), [0u8; 4096]);
  loop {
    match output.read(&mut buffer)? {
      0 => break,
      read => kept.push(&buffer[..read], &mut |_| {}),
    }
  }
  Ok(Output { status: child.wait()?, stdout: Vec::new(), stderr: kept.finish(&mut |_| {}).into_bytes() })
}

/// Point Git at the supplied index so its writes remain isolated until publication.
fn execute(workdir: &Path, index: &Path, command: &str, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output, String> {
  ws_activity::timed(
    "git",
    || super::describe_git(workdir, &[command]),
    || {
      let mut git = super::guard::git_command(workdir)?;
      git
        .arg(command)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_LITERAL_PATHSPECS")
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS")
        .env_remove("GIT_ICASE_PATHSPECS")
        .env("GIT_INDEX_FILE", index)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null());
      // A commit runs the repository's hooks, whose output has no end in sight. Other commands answer with data read as a whole.
      if command == "commit" { bounded_output(git) } else { git.output() }.map_err(|error| format!("Could not run git {command}: {error}"))
    },
    super::describe_output,
  )
}
