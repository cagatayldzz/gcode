//! Brings back the terminals the session host kept for a project. Every wait for the host happens on the background executor,
//! and the results come back to the window that asked.

use super::*;
#[cfg(unix)]
use crate::strings::trf;

/// The pauses before asking again a host that did not answer. A visit asks once more than there are pauses and then gives up
/// until the next one.
#[cfg(unix)]
const RETRY_PAUSES: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// A search for the kept terminals of one project that has not finished.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) struct KeptDiscovery {
  /// Set when a shell was wanted meanwhile, with what had the keyboard then. It is started only if nothing was kept.
  wants_shell: Option<Option<FocusHandle>>,
  /// Dropping it abandons the search, and with it whatever it has attached and not shown.
  _task: Task<()>,
}

/// How a search ended.
#[cfg(unix)]
enum Found {
  /// The host answered and what it kept for the project is shown; the window does not ask again.
  All,
  /// No host runs; a later visit looks again, as one may run by then.
  NoHost,
  /// The host did not answer or a terminal could not be attached, however often it was tried.
  Failed(String),
}

impl Workspace {
  /// Starts a shell in `root` if it has no terminal, once it is known that none was kept for it: a shell started while the host
  /// is still being asked would stand in for the one that is about to come back.
  pub(super) fn ensure_shell_in(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.adopt_kept_terminals(&root, window, cx);
    if !self.terminal_tabs.get(&root).is_none_or(Arrangement::is_empty) {
      return;
    }
    if let Some(discovery) = self.kept_discoveries.get_mut(&root) {
      discovery.wants_shell = Some(window.focused(cx));
      return;
    }
    // No search is under way: there is no host to ask, or it has answered already.
    if let Some(terminal) = self.start_terminal(root.clone(), window, cx) {
      self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal);
    }
  }

  /// Looks for the terminals the session host kept for `root` and shows each in a tab. One search runs at a time, and once the
  /// host has answered the window does not look again. Nothing is started: a shell that ended while the app was closed is
  /// forgotten, and one another window shows stays there.
  pub(super) fn adopt_kept_terminals(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    #[cfg(unix)]
    {
      let Some(host) = crate::session_host::host_to_adopt_from() else { return };
      if self.adopted_terminals.contains(root) || self.kept_discoveries.contains_key(root) {
        return;
      }
      let project = root.to_path_buf();
      let task = cx.spawn_in(window, async move |this, cx| {
        let mut pauses = RETRY_PAUSES.into_iter();
        let found = loop {
          let error = match Self::attach_kept(&this, &host, &project, cx).await {
            Ok(found) => break found,
            Err(error) => error,
          };
          let Some(pause) = pauses.next() else { break Found::Failed(error.to_string()) };
          cx.background_executor().timer(pause).await;
        };
        let _ = this.update_in(cx, |this, window, cx| this.finish_discovery(project, found, window, cx));
      });
      self.kept_discoveries.insert(root.to_path_buf(), KeptDiscovery { wants_shell: None, _task: task });
    }
    #[cfg(not(unix))]
    {
      let _ = (root, window, cx);
    }
  }

  /// Asks the host once and attaches what is free. What an earlier attempt attached is in use by now, so no terminal gets a
  /// second tab.
  #[cfg(unix)]
  async fn attach_kept(
    this: &WeakEntity<Self>,
    host: &crate::session_host::SessionHost,
    root: &Path,
    cx: &mut AsyncWindowContext,
  ) -> std::io::Result<Found> {
    let asked = host.clone();
    let Some(terminals) = cx.background_spawn(async move { asked.kept() }).await? else { return Ok(Found::NoHost) };
    let mut failed = None;
    for kept in terminals.into_iter().filter(|kept| kept.owner == root && !kept.in_use) {
      if kept.ended {
        let host = host.clone();
        cx.background_spawn(async move { host.discard(kept.id) }).await;
        continue;
      }
      // The window or the project's room may have changed while the host was asked.
      let Ok(starter) = this.update(cx, |this, cx| {
        // What does not fit stays in the host and comes back at the next start.
        this.tab_room(root).ok()?;
        let launch = Launch { project: root.to_path_buf(), kind: ProcessKind::Shell };
        // The variables are not given to the running shell; they name what an export of its output must leave out.
        let (_, environment) = this.launch_parts(None, &launch, cx);
        let scrollback = this.settings.read(cx).preferences.terminal_scrollback as usize;
        let owner = crate::session_host::Owner::Kept { host: host.clone(), id: kept.id };
        Some(Terminal::starter(root.to_path_buf(), None, environment, scrollback, None, owner, cx))
      }) else {
        break;
      };
      let Some(starter) = starter else { break };
      let attached = cx
        .background_spawn(async move {
          // Until it has a view, dropping it (the project was removed, the window closed) leaves the program in the host.
          starter().inspect(|started| started.leave_running_on_release(true))
        })
        .await;
      match attached {
        Ok(started) => {
          let _ = this.update_in(cx, |this, window, cx| this.show_kept(started, root, window, cx));
        }
        // The others are still worth attaching.
        Err(error) => failed = Some(error),
      }
    }
    failed.map_or(Ok(Found::All), Err)
  }

  /// Puts an attached terminal in a tab of its own, behind the one the user may have opened meanwhile.
  #[cfg(unix)]
  fn show_kept(&mut self, started: crate::terminal::Started, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    // The room may have been taken while the host attached it; dropping it leaves it in the host.
    if self.tab_room(root).is_err() {
      return;
    }
    started.leave_running_on_release(false);
    let terminal = self.wire_terminal(started, root.to_path_buf(), window, cx);
    terminal.read(cx).refresh_directory();
    self.terminal_tabs.entry(root.to_path_buf()).or_insert_with(Arrangement::new).add_tab_behind(terminal);
    cx.notify();
  }

  /// Records how the search for `root` ended and does what waited for it.
  #[cfg(unix)]
  fn finish_discovery(&mut self, root: PathBuf, found: Found, window: &mut Window, cx: &mut Context<Self>) {
    let wanted = self.kept_discoveries.remove(&root).and_then(|discovery| discovery.wants_shell);
    let failed = match found {
      Found::All => {
        self.adopted_terminals.insert(root.clone());
        false
      }
      Found::NoHost => false,
      Found::Failed(error) => {
        window.push_notification(crate::failure(trf("terminalsReattachTerminalFailed", &[&error])), cx);
        true
      }
    };
    // A shell is only still wanted if the terminals of this project are the ones on screen.
    let Some(focused) = wanted else { return };
    if self.terminal_root().as_ref() != Some(&root) || !(self.terminal_visible() || self.drawer_shown()) {
      return;
    }
    if self.terminal_tabs.get(&root).is_none_or(Arrangement::is_empty) {
      // After a failure the kept shell may still be running, so none is started in its place; the user can open one.
      if failed || !root.is_dir() {
        return;
      }
      let Some(terminal) = self.start_terminal(root.clone(), window, cx) else { return };
      self.terminal_tabs.entry(root).or_insert_with(Arrangement::new).add_tab(terminal);
    }
    // The keyboard goes to the shell only if the user has not put it somewhere else while waiting.
    if window.focused(cx) == focused {
      self.focus_terminal(window, cx);
    }
    cx.notify();
  }
}
