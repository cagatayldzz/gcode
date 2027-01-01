//! The frame profile: a native window on scratch data that records how frames and input are delivered while an assistant streams,
//! a terminal prints a build log and text is typed and scrolled. Only built with the `frame-profile` feature.

use anyhow::{bail, Context as _, Result};
use std::{
  ffi::OsString,
  path::{Path, PathBuf},
  time::Duration,
};

// The figures of a Metal trace, which the script records around a run.
pub mod gpu_times;

/// The stand-in for the assistant, written into the scratch folder and configured as the assistant's program.
const REPLAY_ASSISTANT: &str = include_str!("frame_profile/replay_assistant.sh");

/// The stand-in for a build, run in the profile's terminal.
const BUILD_LOG: &str = include_str!("frame_profile/build_log.sh");

/// How many lines the file that is typed into and scrolled starts with.
const SOURCE_LINES: usize = 3000;

/// What the window shows while it is measured. Each arrangement has its own set of controls, so that a load is only compared with
/// runs that draw the same views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Layout {
  /// The editor with the terminal under it; the conversation goes on out of sight.
  Editor,
  /// The conversation with the terminal drawer under it; typing goes into the message box.
  Chat,
}

/// Which of the three loads run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Load {
  pub assistant: bool,
  pub terminal: bool,
  pub input: bool,
}

// The names the command line and the reports use.
impl Load {
  /// The load of this name.
  fn named(name: &str) -> Option<Self> {
    let (assistant, terminal, input) = match name {
      "idle" => (false, false, false),
      "assistant" => (true, false, false),
      "terminal" => (false, true, false),
      "input" => (false, false, true),
      "all" => (true, true, true),
      _ => return None,
    };
    Some(Self { assistant, terminal, input })
  }
}

/// One run of the profile.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
  pub layout: Layout,
  pub load: Load,
  pub name: String,
  /// How long frames are recorded.
  pub window: Duration,
  /// Where the traces are written.
  pub out: PathBuf,
}

/// Reads the arguments `--layout editor|chat --load idle|assistant|terminal|input|all --out DIR [--seconds N]`.
fn plan(arguments: impl IntoIterator<Item = OsString>) -> Result<Plan> {
  let mut arguments = arguments.into_iter().skip(1);
  let (mut layout, mut load, mut out, mut seconds) = (None, None, None, 20);
  while let Some(flag) = arguments.next() {
    let value = arguments.next().context("every option takes a value")?;
    let text = value.to_string_lossy().into_owned();
    match flag.to_str() {
      Some("--layout") => {
        layout = Some(match text.as_str() {
          "editor" => (Layout::Editor, text),
          "chat" => (Layout::Chat, text),
          _ => bail!("unknown layout {text}"),
        })
      }
      Some("--load") => load = Some((Load::named(&text).with_context(|| format!("unknown load {text}"))?, text)),
      Some("--out") => out = Some(PathBuf::from(value)),
      Some("--seconds") => seconds = text.parse().context("--seconds takes a number")?,
      _ => bail!("unknown option {}", flag.to_string_lossy()),
    }
  }
  let ((layout, layout_name), (load, load_name)) = (layout.context("--layout is required")?, load.context("--load is required")?);
  // The stand-ins are written to last a little longer than the longest window.
  if !(1..=20).contains(&seconds) {
    bail!("--seconds must be between 1 and 20");
  }
  let out = std::path::absolute(out.context("--out is required")?)?;
  Ok(Plan { layout, load, name: format!("{layout_name}-{load_name}"), window: Duration::from_secs(seconds), out })
}

/// Fills `data` as the data directory of a profile with one trusted project, and returns the project's folder.
fn prepare(data: &Path) -> Result<PathBuf> {
  use std::os::unix::fs::PermissionsExt as _;

  let project = data.join("project");
  std::fs::create_dir_all(&project)?;
  // The canonical folder, which trust is recorded under.
  let project = project.canonicalize()?;
  let assistant = data.join("replay-assistant");
  std::fs::write(&assistant, REPLAY_ASSISTANT)?;
  std::fs::set_permissions(&assistant, std::fs::Permissions::from_mode(0o700))?;
  std::fs::write(project.join("build-log.sh"), BUILD_LOG)?;
  // No line has the letter that is typed, so that every keystroke can be counted in the saved file.
  let source: String = (0..SOURCE_LINES).map(|line| format!("pub fn value_{line}(seed: u64) -> u64 {{ seed.wrapping_add({line}) }}\n")).collect();
  std::fs::write(project.join("typed.rs"), source)?;

  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let replay = ws_storage::AgentProvider { command: assistant.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), replay);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.join("preferences.json"))?;
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.join("projects.json"))?;
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project);
  trust.save(&data.join("trust.json"))?;
  Ok(project)
}

/// Runs one profile and ends the process: with 0 when every keystroke, output line and permission request arrived. With
/// `gpu-times` first, it only summarizes the tables of a Metal trace.
pub fn run(arguments: impl IntoIterator<Item = OsString> + Clone) {
  // The assistant's relay is this executable too, and it opens no window.
  if crate::run_relay(arguments.clone().into_iter()) {
    return;
  }
  // The same executable reads the tables of a Metal trace, so the script needs no other program for it.
  let words: Vec<OsString> = arguments.clone().into_iter().skip(1).collect();
  let result = match words.split_first() {
    Some((first, rest)) if first == "gpu-times" => gpu_times::print(rest),
    _ => profile(arguments),
  };
  let code = match result {
    Ok(()) => 0,
    Err(error) => {
      eprintln!("frame profile: {error:#}");
      1
    }
  };
  std::process::exit(code);
}

/// Sets up scratch data and runs the application on it until the window has been measured.
fn profile(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
  let plan = plan(arguments)?;
  std::fs::create_dir_all(&plan.out)?;
  let data = tempfile::tempdir()?;
  let project = prepare(data.path())?;
  // Set before any thread starts. The plain shell keeps a personal prompt and its hooks out of the measurement.
  std::env::set_var(ws_product::env_name("DATA_DIR"), data.path());
  std::env::set_var("SHELL", "/bin/sh");
  crate::forget_inherited_accounts();

  let outcome = std::rc::Rc::new(std::cell::RefCell::new(None));
  let reported = outcome.clone();
  gpui_kit::application().with_assets(crate::Assets).run(move |cx| {
    gpui_kit::init(cx);
    cx.activate(true);
    crate::init(cx);
    crate::enable_background_chats(cx);
    crate::open_window(ws_storage::Profile::default_profile(), cx);
    cx.spawn(async move |cx| {
      let result = crate::workspace::frame_profile::drive(plan, project, cx).await;
      reported.replace(Some(result));
      cx.update(|cx| cx.quit());
    })
    .detach();
  });
  let result = outcome.borrow_mut().take();
  result.context("the application ended before the window was measured")?
}
