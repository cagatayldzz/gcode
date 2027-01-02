//! The debugger as a paired phone uses it: the session is the window's own, so that it goes on at the computer or on the phone, and
//! the breakpoints are the editors'.

use crate::{
  debug_marks::{update_marks, DebugMarks},
  host,
  strings::tr,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use ws_remote::DebugAction;

/// Answers a request about the debugger of a listed project with how it stands afterwards.
pub(crate) fn debug(project: &str, action: &DebugAction, cx: &mut App) -> Result<Value, String> {
  crate::remote_views::listed(project, cx)?;
  let root = PathBuf::from(project);
  if let DebugAction::Breakpoint { file, line } = action {
    let file = Path::new(file);
    if !file.components().all(|part| matches!(part, Component::Normal(_))) || !root.join(file).is_file() {
      return Err(tr("remoteNoProject").to_string());
    }
    let path = root.join(file);
    update_marks(cx, |marks| {
      marks.breakpoints.toggle(&path, *line);
    });
  } else if *action != DebugAction::Look {
    let windows = host::windows(cx);
    // The window that debugs the project answers; a new session goes into the first window that lists it.
    let debugging = windows.iter().find(|(_, workspace)| workspace.read(cx).remote_debug_state(&root).is_some());
    let listing = windows.iter().find(|(_, workspace)| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project));
    let (window, workspace) = debugging.or(listing).cloned().ok_or_else(|| tr("remoteNoProject").to_string())?;
    let target = root.clone();
    window
      .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_debug(target, action, window, cx)))
      .map_err(|_| tr("remoteNoProject").to_string())??;
  }
  Ok(state(&root, cx))
}

/// The session of the project in whichever window debugs it, with the project's breakpoints.
fn state(root: &Path, cx: &App) -> Value {
  let mut state = host::windows(cx)
    .into_iter()
    .find_map(|(_, workspace)| workspace.read(cx).remote_debug_state(root))
    .unwrap_or_else(|| json!({ "status": "idle", "frames": [], "rows": [], "output": "" }));
  let marked = cx.try_global::<DebugMarks>().into_iter().flat_map(|marks| marks.breakpoints.files());
  let breakpoints: Vec<Value> = marked
    .filter_map(|(path, lines)| path.strip_prefix(root).ok().map(|path| (path.to_string_lossy().into_owned(), lines)))
    .flat_map(|(file, lines)| lines.iter().map(move |line| json!({ "file": file, "line": line })))
    .collect();
  state["breakpoints"] = json!(breakpoints);
  state
}
