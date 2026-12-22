//! Newer versions of the assistant programs: they are looked for now and then, offered at the foot of the thread column, and
//! installed with the program's own update command.

use crate::{
  assistants::{assistants, Assistant},
  settings::SettingsModel,
};
use gpui_kit::{
  component::{notification::Notification, WindowExt as _},
  *,
};
use std::{collections::HashMap, time::Duration};
use ws_conversation::Start;

/// How long after a check the next one is made.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The longest an update may take; a download is part of it.
const UPDATE_LIMIT: Duration = Duration::from_secs(600);

/// Set by the application: tests and other hosts of the interface never ask the network or run the programs.
struct Enabled;

impl Global for Enabled {}

/// An assistant program with a newer version published.
pub(crate) struct ToolUpdate {
  pub id: String,
  pub name: String,
  pub icon: Option<String>,
  pub version: String,
  pub updating: bool,
}

/// What is known about the programs, shared by the windows of a profile.
#[derive(Default)]
pub(crate) struct ToolState {
  pub available: Vec<ToolUpdate>,
  /// How often each program was updated while the app ran: a conversation started before an update starts its program anew.
  pub installed: HashMap<String, u64>,
  watch: Option<Task<()>>,
}

/// Lets the windows look for newer versions of the assistant programs.
pub fn enable_tool_updates(cx: &mut App) {
  cx.set_global(Enabled);
}

/// The first run of digits and dots in what a program says of its version.
pub(crate) fn version_in(said: &str) -> Option<&str> {
  said
    .split_whitespace()
    .map(|word| word.trim_start_matches('v'))
    .find(|word| word.contains('.') && word.chars().all(|letter| letter.is_ascii_digit() || letter == '.'))
}

/// Runs the program through the login shell, which knows where it is installed, and gives what it printed.
fn run(program: &str, arguments: &[String], limit: Duration) -> Result<String, String> {
  let (shell, words) = Start::login_shell(program, arguments);
  let invocation = ws_process::Invocation::new(&shell).args(words.iter().map(String::as_str)).timeout(limit);
  let output = ws_process::run(&invocation, None).map_err(|failure| failure.detail().to_string())?;
  if output.success {
    Ok(output.stdout)
  } else {
    Err(format!("{}{}", output.stdout, output.stderr).trim().chars().take(400).collect())
  }
}

/// The newer version of an assistant's program; `None` when it is current, not installed or the answer cannot be had.
fn newer(assistant: &Assistant) -> Option<ToolUpdate> {
  let source = assistant.update.as_ref()?;
  let said = run(&assistant.program, &["--version".to_string()], Duration::from_secs(30)).ok()?;
  let installed = version_in(&said)?;
  let published = ws_updater::published_version(&source.latest).ok()?;
  ws_version::is_newer(&published, installed).then(|| ToolUpdate {
    id: assistant.id.clone(),
    name: assistant.name.clone(),
    icon: assistant.icon.clone(),
    version: published,
    updating: false,
  })
}

impl SettingsModel {
  /// Looks for newer programs now and again every few hours, if the application asked for that.
  pub(crate) fn watch_tools(&mut self, cx: &mut Context<Self>) {
    if !cx.has_global::<Enabled>() {
      return;
    }
    self.tools.watch = Some(cx.spawn(async move |this, cx| loop {
      let found = cx.background_spawn(async { assistants().iter().filter_map(newer).collect::<Vec<_>>() }).await;
      let alive = this.update(cx, |this, cx| {
        // An update under way keeps its row.
        if !this.tools.available.iter().any(|tool| tool.updating) {
          this.tools.available = found;
          cx.notify();
        }
      });
      if alive.is_err() {
        break;
      }
      cx.background_executor().timer(CHECK_EVERY).await;
    }));
  }

  /// Installs the newer version with the program's own command, then has the conversations and the list of models use it.
  pub(crate) fn update_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(assistant) = assistants().into_iter().find(|assistant| assistant.id == id) else { return };
    let Some(source) = assistant.update.clone() else { return };
    let Some(tool) = self.tools.available.iter_mut().find(|tool| tool.id == id && !tool.updating) else { return };
    tool.updating = true;
    cx.notify();
    let program = assistant.program.clone();
    let work = cx.background_spawn(async move { run(&program, &source.args, UPDATE_LIMIT) });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        match result {
          Ok(_) => {
            this.tools.available.retain(|tool| tool.id != assistant.id);
            *this.tools.installed.entry(assistant.id.clone()).or_default() += 1;
            crate::model_discovery::refresh(&this.preferences.agents, cx);
            window.push_notification(Notification::success(format!("{} was updated. New messages use the new version.", assistant.name)), cx);
          }
          Err(error) => {
            if let Some(tool) = this.tools.available.iter_mut().find(|tool| tool.id == assistant.id) {
              tool.updating = false;
            }
            window.push_notification(crate::failure(format!("{} could not be updated: {error}", assistant.name)), cx);
          }
        }
        cx.notify();
      });
    })
    .detach();
  }
}
