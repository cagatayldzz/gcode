//! The small tools of the computer as a paired phone uses them: running commands, the notification history and feedback.

use crate::{host, strings::tr};
use gpui_kit::*;
use serde_json::{json, Value};

/// Every terminal with foreground work, in every window.
pub(crate) fn running(cx: &App) -> Value {
  let mut rows = Vec::new();
  for (_, workspace) in host::windows(cx) {
    for (root, terminal) in workspace.read(cx).remote_running(cx) {
      let shell = terminal.read(cx);
      // The shell integration knows the command line; without it the program's name is the best there is.
      let command = shell.commands().last().filter(|record| record.status.is_none()).map(|record| record.command.clone());
      let command = command.or_else(|| shell.program().map(|name| name.to_string())).unwrap_or_else(|| shell.title().to_string());
      rows.push(json!({
        "id": terminal.entity_id().as_u64(),
        "command": command,
        "project": root.file_name().map(|name| name.to_string_lossy().into_owned()),
        "seconds": shell.idle_for().as_secs(),
        "last": shell.redacted_tail(1),
      }));
    }
  }
  json!({ "commands": rows })
}

/// Sends Ctrl+C to one listed terminal, or ends its shell.
pub(crate) fn stop(id: u64, force: bool, cx: &mut App) -> Result<Value, String> {
  let terminal = host::windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_running(cx))
    .find(|(_, terminal)| terminal.entity_id().as_u64() == id)
    .map(|(_, terminal)| terminal)
    .ok_or_else(|| tr("remoteTaskOver").to_string())?;
  if force {
    terminal.read(cx).terminate().map_err(|error| error.to_string())?;
  } else {
    terminal.read(cx).interrupt();
  }
  Ok(json!({}))
}

/// The kept notifications, newest first.
pub(crate) fn notices() -> Value {
  let notices: Vec<Value> =
    crate::notification_log::notices().into_iter().map(|notice| json!({ "time": notice.time, "message": notice.message })).collect();
  json!({ "notices": notices })
}

/// Removes the notification the phone named, or all of them without a name.
pub(crate) fn dismiss_notice(time: Option<u64>, message: Option<String>) -> Value {
  match (time, message) {
    (Some(time), Some(message)) => {
      // Looked up now, so that a newer notification does not shift which one goes.
      let at = crate::notification_log::notices().iter().position(|notice| notice.time == time && notice.message == message);
      if at.is_some() {
        crate::notification_log::dismiss(at);
      }
    }
    _ => crate::notification_log::dismiss(None),
  }
  notices()
}

/// Where feedback is written, for a build that knows its repository.
pub(crate) fn feedback() -> Result<Value, String> {
  let url = crate::feedback::feedback_url().ok_or_else(|| tr("remoteNoFeedback").to_string())?;
  Ok(json!({ "url": url }))
}
