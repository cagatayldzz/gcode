//! Keeping the computer from going to sleep by itself, as a profile's settings ask: the whole time, or while an assistant works or phones
//! can connect. macOS does it through its `caffeinate` program, which is run for as long as any open window wants it.

use crate::strings::trf;
use crate::workspace::Workspace;
use gpui_kit::{App, Global, Task};
use std::{
  process::{Child, Command, Stdio},
  time::Duration,
};

/// Whether the system offers a way to do it here.
pub(crate) const SUPPORTED: bool = cfg!(target_os = "macos");

/// How often the windows are asked again; an assistant's turn starts and ends in any of them.
const INTERVAL: Duration = Duration::from_secs(3);

/// The program that holds the computer awake, while it runs.
#[derive(Default)]
struct KeepingAwake {
  program: Option<Child>,
  /// It could not be started; not tried again until no window wants it, so that the failure is said once.
  failed: bool,
  /// The recurring look at the windows.
  _watch: Option<Task<()>>,
}

impl Global for KeepingAwake {}

/// Starts following what the open windows ask for.
pub(crate) fn init(cx: &mut App) {
  if !SUPPORTED {
    return;
  }
  cx.set_global(KeepingAwake::default());
  let watch = cx.spawn(async move |cx| loop {
    cx.background_executor().timer(INTERVAL).await;
    cx.update(refresh);
  });
  cx.global_mut::<KeepingAwake>()._watch = Some(watch);
}

/// Whether the computer is being held awake now.
pub(crate) fn active(cx: &App) -> bool {
  cx.try_global::<KeepingAwake>().is_some_and(|state| state.program.is_some())
}

/// Starts or ends the program to match what the windows want now. Not to be called while a window is being updated: that window
/// cannot be asked then.
pub(crate) fn refresh(cx: &mut App) {
  if !cx.has_global::<KeepingAwake>() {
    return;
  }
  let wanted = cx.windows().into_iter().any(|handle| {
    let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { return false };
    let Ok(root) = root.read(cx) else { return false };
    let Ok(workspace) = root.view().clone().downcast::<Workspace>() else { return false };
    workspace.read(cx).wants_awake(cx)
  });
  let state = cx.global_mut::<KeepingAwake>();
  // A program that ended by itself holds nothing any more.
  if state.program.as_mut().is_some_and(|program| !matches!(program.try_wait(), Ok(None))) {
    state.program = None;
  }
  if !wanted {
    state.failed = false;
  }
  if wanted == state.program.is_some() || state.failed {
    return;
  }
  let failure = match state.program.take() {
    Some(mut program) => {
      // Both only fail when the program is gone already, which is what is wanted.
      let _ = program.kill();
      let _ = program.wait();
      None
    }
    None => {
      // `-i` keeps an idle computer from sleeping; `-w` ends the program with the app, also after a crash.
      let started = Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
      match started {
        Ok(program) => {
          state.program = Some(program);
          None
        }
        Err(error) => {
          state.failed = true;
          Some(error)
        }
      }
    }
  };
  if let Some(error) = failure {
    crate::failures::report(trf("generalKeepAwakeFailed", &[&error]), cx);
  }
  // The General page says whether the computer is being held awake.
  cx.refresh_windows();
}
