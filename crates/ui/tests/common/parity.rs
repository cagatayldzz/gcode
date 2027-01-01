//! What the cost parity tests share: a window on a conversation whose assistant is recorded by `parity_tap.sh`, the record of its
//! runs, and what the direct program would have been started with. See `docs/cost-parity.md`.

use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use serde_json::Value;
use std::{
  fs,
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard},
  time::{Duration, Instant},
};
use ws_storage::Profile;

/// The environment belongs to the whole process, so every test takes its turn here.
static TURN: Mutex<()> = Mutex::new(());

/// The options the app adds to the direct program's for Claude Code with the settings of a first start; each is followed by its
/// value.
pub const ADDED_OPTIONS: [&str; 1] = ["--append-system-prompt"];

/// The option that brings the app's tool servers, only there for who turned them on.
pub const TOOLS_OPTION: &str = "--mcp-config";

/// The instructions the app appends, which are the whole of the text it adds to a conversation's prompt.
pub const ADDED_INSTRUCTIONS: &str = include_str!("../../assets/shared_folder.md");

/// A file of `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// The entry of the app's assistant list for one assistant.
pub fn assistant(id: &str) -> Value {
  let list: Value = serde_json::from_str(include_str!("../../assets/assistants.json")).expect("read the assistant list");
  list.as_array().into_iter().flatten().find(|assistant| assistant["id"] == id).expect("a known assistant").clone()
}

/// The strings of a list in an assistant's entry.
pub fn words(list: &Value) -> Vec<String> {
  list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// One run of the assistant program.
#[derive(Debug)]
pub struct Run {
  pub arguments: Vec<String>,
  pub input: String,
  // Only the paired run reads what the program said.
  #[allow(dead_code)]
  pub output: String,
}

impl Run {
  /// The lines it was given, read as JSON.
  pub fn given(&self) -> Vec<Value> {
    self.input.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
  }

  /// The messages of the user it was given, in either protocol: each one is a model request that someone pays for.
  pub fn messages(&self) -> Vec<String> {
    self
      .given()
      .iter()
      .filter_map(|line| {
        if line["type"] == "user" {
          Some(line["message"]["content"].as_str().map_or_else(|| line["message"]["content"].to_string(), str::to_owned))
        } else if line["method"] == "turn/start" {
          Some(line["params"]["input"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect())
        } else {
          None
        }
      })
      .collect()
  }
}

/// A scratch data directory with one trusted project and a window on a new conversation.
pub struct Desk {
  pub handle: AnyWindowHandle,
  dir: tempfile::TempDir,
  _turn: MutexGuard<'static, ()>,
}

impl Desk {
  /// Opens it for the assistant `id`, played by `program` behind the recorder, with the settings of a first start. The app's
  /// tool servers can run, as in the app. `variables` are set for the runs.
  pub fn open(cx: &mut TestAppContext, id: &str, program: &Path, variables: &[(&str, String)]) -> Self {
    Self::open_with(cx, id, program, variables, |_| {})
  }

  /// The same with settings the user would have changed.
  pub fn open_with(
    cx: &mut TestAppContext,
    id: &str,
    program: &Path,
    variables: &[(&str, String)],
    change: impl FnOnce(&mut ws_storage::Preferences),
  ) -> Self {
    let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().expect("create a data directory");
    let root = dir.path();
    let (project, log) = (root.join("project"), root.join("runs"));
    fs::create_dir(&project).expect("create the project");
    fs::create_dir(&log).expect("create the record");
    std::env::set_var(ws_product::env_name("DATA_DIR"), root);
    std::env::set_var("PARITY_LOG", &log);
    std::env::set_var("PARITY_PROGRAM", program);
    for (name, value) in variables {
      std::env::set_var(name, value);
    }
    fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
    // Nothing that costs is turned on here: these are the settings the app starts with.
    let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
    preferences.agents.default_agent = id.into();
    for other in ["claude", "codex"] {
      let provider = ws_storage::AgentProvider { disabled: other != id, ..Default::default() };
      preferences.agents.providers.insert(other.into(), provider);
    }
    preferences.agents.providers.get_mut(id).expect("a known assistant").command = fixture("parity_tap.sh").display().to_string();
    change(&mut preferences);
    preferences.save(&root.join("preferences.json")).unwrap();
    let mut trust = ws_storage::Trust::default();
    trust.trust(&project.canonicalize().unwrap());
    trust.save(&root.join("trust.json")).unwrap();
    // The assistant runs as a program of its own, outside the test's scheduler.
    cx.executor().allow_parking();
    cx.update(|cx| {
      gpui_kit::init(cx);
      ws_ui::init(cx);
      ws_ui::enable_app_tools(cx);
      ws_ui::open_window(Profile::default_profile(), cx);
    });
    draw(cx);
    let handle = cx.windows()[0];
    let desk = Self { handle, dir, _turn: turn };
    desk.new_thread(cx);
    desk
  }

  /// The folder the conversations work in.
  pub fn project(&self) -> PathBuf {
    self.dir.path().join("project")
  }

  /// Starts another conversation.
  pub fn new_thread(&self, cx: &mut TestAppContext) {
    cx.dispatch_action(self.handle, ws_ui::NewThread);
    draw(cx);
  }

  /// Writes a message into the box and presses Enter.
  pub fn say(&self, cx: &mut TestAppContext, message: &str) {
    cx.simulate_input(self.handle, message);
    self.send(cx);
  }

  /// Pastes a message into the box and presses Enter; a long one is folded into a mark while it is in the box.
  pub fn paste(&self, cx: &mut TestAppContext, message: &str) {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(message.to_string()));
    cx.simulate_keystrokes(self.handle, "secondary-v");
    draw(cx);
    self.send(cx);
  }

  /// Pastes a text into the box and types words after it, then presses Enter, as one asks about a log. Only the paired run does.
  #[allow(dead_code)]
  pub fn paste_and_say(&self, cx: &mut TestAppContext, pasted: &str, words: &str) {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(pasted.to_string()));
    cx.simulate_keystrokes(self.handle, "secondary-v");
    draw(cx);
    cx.simulate_input(self.handle, words);
    self.send(cx);
  }

  /// Presses Enter.
  fn send(&self, cx: &mut TestAppContext) {
    draw(cx);
    cx.simulate_keystrokes(self.handle, "enter");
    draw(cx);
  }

  /// Every run of the program so far, in no particular order.
  pub fn runs(&self) -> Vec<Run> {
    let log = self.dir.path().join("runs");
    let text = |path: PathBuf| fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let mut names: Vec<PathBuf> = fs::read_dir(&log).expect("read the record").filter_map(|entry| Some(entry.ok()?.path())).collect();
    // The file without an ending after its name stands for the run.
    names.retain(|path| !matches!(path.extension().and_then(|ending| ending.to_str()), Some("args" | "in" | "out")));
    names
      .into_iter()
      .map(|path| {
        let part = |ending: &str| {
          let mut name = path.clone().into_os_string();
          name.push(ending);
          text(name.into())
        };
        let arguments = part(".args").split_terminator('\0').map(str::to_owned).collect();
        Run { arguments, input: part(".in"), output: part(".out") }
      })
      .collect()
  }

  /// Every message of the user that any run of the program was given, sorted, since runs have no order.
  pub fn messages(&self) -> Vec<String> {
    let mut messages: Vec<String> = self.runs().iter().flat_map(Run::messages).collect();
    messages.sort();
    messages
  }
}

/// Draws every window and lets the work that follows from it run.
pub fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Draws until `done`, for what the program does in its own time.
pub fn wait(cx: &mut TestAppContext, what: &str, patience: Duration, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let deadline = Instant::now() + patience;
  while !done(cx) {
    assert!(Instant::now() < deadline, "timed out waiting for {what}");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  draw(cx);
}

/// Waits until the turn is over: the button that stops it has given way to the one that sends.
pub fn wait_for_the_turn_to_end(cx: &mut TestAppContext, handle: AnyWindowHandle, patience: Duration) {
  use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
  wait(cx, "the turn to end", patience, |cx| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      !window.elements().iter().any(|element| format!("{:?}", element.path()).contains("chat-stop"))
    })
    .unwrap()
  });
}
