//! What a repository may run, and where a stored login may go, before and after it is trusted.

mod common;

use std::{
  fs,
  io::{Read as _, Write as _},
  net::TcpListener,
  os::unix::fs::PermissionsExt as _,
  path::{Path, PathBuf},
  process::Command,
  sync::{Arc, Mutex},
};
use ws_git::{Credentials, StageSide};

/// The program the tests install wherever a repository can name one.
const RECORD: &str = include_str!("fixtures/record.sh");

// Run Git in the disposable repository and fail the test when it fails.
fn git(path: &Path, arguments: &[&str]) {
  let output = Command::new("git").arg("-C").arg(path).args(arguments).output().unwrap();
  assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository with one commit, a bare remote beside it, and a changed file.
struct Fixture {
  root: tempfile::TempDir,
  work: PathBuf,
}

// Building the repository and reading what ran in it.
impl Fixture {
  fn new() -> Self {
    let root = tempfile::tempdir().unwrap();
    let work = root.path().join("work");
    fs::create_dir(&work).unwrap();
    git(root.path(), &["init", "-q", "--bare", "remote.git"]);
    git(&work, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
      git(&work, &["config", key, value]);
    }
    fs::write(work.join("a.txt"), "one\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "first"]);
    git(&work, &["remote", "add", "origin", root.path().join("remote.git").to_str().unwrap()]);
    Self { root, work }
  }

  /// Puts the recording program at `path`.
  fn install(&self, path: &Path) {
    fs::write(path, RECORD).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
  }

  /// Names a recording program in the repository's own settings and returns it.
  fn program(&self, name: &str) -> PathBuf {
    let path = self.root.path().join(name);
    self.install(&path);
    path
  }

  /// What the program at `path` noted, or nothing when it never ran.
  fn ran(path: &Path) -> String {
    fs::read_to_string(format!("{}.ran", path.display())).unwrap_or_default()
  }
}

// The settings the diff of a changed file would run: a file system monitor and a filter.
fn plant_diff_programs(fixture: &Fixture) -> (PathBuf, PathBuf) {
  let (monitor, filter) = (fixture.program("monitor"), fixture.program("filter"));
  git(&fixture.work, &["config", "core.fsmonitor", monitor.to_str().unwrap()]);
  // The name holds `=`, which a `-c` option could not express.
  git(&fixture.work, &["config", "filter.a=b.clean", filter.to_str().unwrap()]);
  git(&fixture.work, &["config", "filter.a=b.required", "true"]);
  fs::write(fixture.work.join(".git/info/attributes"), "*.txt filter=a=b\n").unwrap();
  fs::write(fixture.work.join("a.txt"), "two\n").unwrap();
  (monitor, filter)
}

#[test]
fn an_untrusted_repository_runs_none_of_its_programs_when_a_change_is_shown() {
  let fixture = Fixture::new();
  let (monitor, filter) = plant_diff_programs(&fixture);

  ws_git::staging_diff(&fixture.work, &[PathBuf::from("a.txt")], StageSide::Unstaged).unwrap();

  assert_eq!(Fixture::ran(&monitor), "");
  assert_eq!(Fixture::ran(&filter), "");
}

#[test]
fn a_trusted_repository_runs_its_own_programs() {
  let fixture = Fixture::new();
  let (monitor, filter) = plant_diff_programs(&fixture);
  common::trust(&fixture.work);

  ws_git::staging_diff(&fixture.work, &[PathBuf::from("a.txt")], StageSide::Unstaged).unwrap();

  assert!(!Fixture::ran(&monitor).is_empty());
  assert!(!Fixture::ran(&filter).is_empty());
}

#[test]
fn an_untrusted_repository_runs_no_hooks_on_commit_or_push_and_no_transport_program() {
  let fixture = Fixture::new();
  let hooks = [fixture.work.join(".git/hooks/pre-commit"), fixture.work.join(".git/hooks/pre-push")];
  hooks.iter().for_each(|hook| fixture.install(hook));
  let receive = fixture.program("receive");
  git(&fixture.work, &["config", "remote.origin.receivepack", receive.to_str().unwrap()]);
  fs::write(fixture.work.join("a.txt"), "two\n").unwrap();

  ws_git::commit(&fixture.work, &[PathBuf::from("a.txt")], "second", "").unwrap();
  ws_git::push(&fixture.work, None, |_| {}).unwrap();

  for program in hooks.iter().chain([&receive]) {
    assert_eq!(Fixture::ran(program), "", "{}", program.display());
  }
}

/// A server that asks for a login, records each one it is sent and refuses it.
fn login_recorder() -> (String, Arc<Mutex<Vec<String>>>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let address = format!("http://{}", listener.local_addr().unwrap());
  let seen = Arc::new(Mutex::new(Vec::new()));
  let record = seen.clone();
  std::thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let mut buffer = [0u8; 4096];
      let length = stream.read(&mut buffer).unwrap_or(0);
      let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
      let login = request.lines().find(|line| line.to_ascii_lowercase().starts_with("authorization:"));
      let status = match login {
        Some(line) => {
          record.lock().unwrap().push(line.to_owned());
          "403 Forbidden"
        }
        None => "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"",
      };
      let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
    }
  });
  (address, seen)
}

#[test]
fn a_stored_login_is_not_sent_to_a_push_address_on_another_server() {
  let fixture = Fixture::new();
  common::trust(&fixture.work);
  let (elsewhere, seen) = login_recorder();
  git(&fixture.work, &["remote", "set-url", "origin", "https://example.invalid/owner/repo.git"]);
  git(&fixture.work, &["config", "remote.origin.pushurl", &format!("{elsewhere}/owner/repo.git")]);
  // The user's own helpers are out of the picture: only the app's login could reach the server.
  git(&fixture.work, &["config", "credential.helper", ""]);
  let login = Credentials::for_url("https://example.invalid/owner/repo.git", "me".into(), "secret".into()).unwrap();

  ws_git::push(&fixture.work, Some(&login), |_| {}).unwrap_err();

  assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());
}

#[test]
fn a_stored_login_is_held_back_until_the_repository_is_trusted() {
  let fixture = Fixture::new();
  let (server, seen) = login_recorder();
  let url = format!("{server}/owner/repo.git");
  git(&fixture.work, &["remote", "set-url", "origin", &url]);
  git(&fixture.work, &["config", "credential.helper", ""]);
  let login = Credentials::for_url(&url, "me".into(), "secret".into()).unwrap();

  let error = ws_git::push(&fixture.work, Some(&login), |_| {}).unwrap_err();
  assert!(error.contains(ws_git::UNTRUSTED_LOGIN), "{error}");
  assert!(seen.lock().unwrap().is_empty());

  common::trust(&fixture.work);
  ws_git::push(&fixture.work, Some(&login), |_| {}).unwrap_err();
  assert!(!seen.lock().unwrap().is_empty(), "the trusted repository sends the login to its own server");
}

#[test]
fn submodules_wait_for_trust() {
  let fixture = Fixture::new();

  let error = ws_git::update_submodules(&fixture.work).unwrap_err();

  assert!(error.contains("Trust This Project"), "{error}");
}

#[test]
fn a_login_is_made_only_for_http_addresses() {
  let login = |url| Credentials::for_url(url, "me".into(), "secret".into());
  assert!(login("https://me@example.com:8443/owner/repo.git").is_some());
  assert!(login("git@example.com:owner/repo.git").is_none());
  assert!(login("ssh://example.com/owner/repo.git").is_none());
  assert!(!format!("{:?}", login("https://example.com/a.git")).contains("secret"));
}
