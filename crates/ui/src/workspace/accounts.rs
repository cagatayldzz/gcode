//! Menus, settings pages and Git hosting accounts.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::FocusTrapElement as _;

/// The share of the window's width the Settings modal takes.
const MODAL_SHARE_WIDTH: f32 = 0.9;
/// The share of the window's height the modal takes.
const MODAL_SHARE_HEIGHT: f32 = 0.88;

/// The widest the Settings modal gets on a large screen.
const MODAL_MAX_WIDTH: Rems = Rems(80.);

impl Workspace {
  /// The page of the open project's repository on the service that hosts it, and the service's name.
  pub(super) fn web_repository(&self, cx: &App) -> Option<ws_hosting::WebRepository> {
    let url = self.git.as_ref()?.sync.as_ref()?.url.clone();
    ws_hosting::web_repository(&url, &self.settings.read(cx).accounts.items)
  }

  /// Puts the service of the open project's remote in the Repository menu ("View on GitHub"). Menus belong to the application,
  /// so only the window in front sets them: always when it comes to the front, else only when the service changed.
  pub(super) fn sync_menus(&mut self, always: bool, cx: &mut Context<Self>) {
    if !self.window_active {
      return;
    }
    let host = self.web_repository(cx).map(|found| found.service);
    let profiles = crate::profiles::profile_list(cx).profiles;
    if always || host != self.menu_host || profiles != self.menu_profiles {
      cx.set_menus(crate::menus(host.as_deref(), &profiles, &self.profile.id));
      self.menu_host = host;
      self.menu_profiles = profiles;
    }
  }

  /// Repository → View on GitHub, GitLab or Azure DevOps: opens the repository's page in the browser.
  pub fn view_on_host(&mut self, _: &ViewOnHost, window: &mut Window, cx: &mut Context<Self>) {
    match self.web_repository(cx) {
      Some(found) => cx.open_url(&found.url),
      None => window.push_notification(crate::failure(tr("commonProjectNoRemote")), cx),
    }
  }

  /// Opens the Settings. When they are open already they stay as they are: only their close button and Escape close them.
  pub fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
    // Settings opened from the welcome screen must be visible, not toggled closed behind it.
    if std::mem::take(&mut self.welcome_open) {
      cx.notify();
    }
    // Keep the page that is shown rather than going back to General.
    if self.app_settings.is_none() {
      self.open_settings_page("General", window, cx);
    }
  }

  /// Closes the settings and gives the keyboard back to the window.
  pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let previous = self.app_settings.take().and_then(|settings| settings.read(cx).previous_focus());
    match previous {
      Some(previous) => window.focus(&previous, cx),
      None => self.focus_handle.focus(window, cx),
    }
    cx.notify();
  }

  /// Escape and the close button close Settings.
  pub(super) fn dismiss_settings(&mut self, _: &crate::CloseSettings, window: &mut Window, cx: &mut Context<Self>) {
    self.close_settings(window, cx);
  }

  /// Settings as a large modal over the whole window. It is drawn inside the workspace, so the commands keep reaching it, and the
  /// Kit's dialogs that a setting opens stack above it.
  pub(super) fn render_settings_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let settings = self.app_settings.clone()?;
    let palette = colors(cx);
    let focus = settings.read(cx).focus_handle();
    let panel = v_flex()
      .w(relative(MODAL_SHARE_WIDTH))
      .h(relative(MODAL_SHARE_HEIGHT))
      .max_w(MODAL_MAX_WIDTH)
      .rounded_xl()
      .border_1()
      .border_color(palette.border)
      .bg(crate::theme::modal_fill().unwrap_or(palette.background))
      .shadow_lg()
      .overflow_hidden()
      // A press inside must not reach the backdrop, which keeps presses from moving the keyboard.
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .child(settings)
      .focus_trap("settings-focus", &focus);
    Some(
      div()
        .id("settings-view")
        .test_support()
        .key_context("SettingsModal")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().overlay)
        // A press beside the modal does nothing: it neither closes Settings nor takes the keyboard out of them, so Escape
        // keeps working.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
          window.prevent_default();
          cx.stop_propagation();
        })
        .child(panel)
        .into_any_element(),
    )
  }

  /// Puts the keyboard in the search of Settings; elsewhere the key goes on to whatever else uses it.
  pub fn focus_settings_search(&mut self, _: &crate::FocusSettingsSearch, window: &mut Window, cx: &mut Context<Self>) {
    match &self.app_settings {
      Some(settings) => settings.update(cx, |settings, cx| settings.focus_search(window, cx)),
      None => cx.propagate(),
    }
  }

  /// Opens Settings on the General page, where updates are, and looks for a newer release.
  pub fn check_for_updates(&mut self, _: &CheckForUpdates, window: &mut Window, cx: &mut Context<Self>) {
    self.open_settings_page("General", window, cx);
    self.settings.update(cx, |model, cx| model.check_update(cx));
  }

  /// Marks the account that serves `url` as having a permission problem, because the host refused its token: a warning shows by
  /// Settings until a check finds it fixed. `pull_requests` says which permission was refused.
  pub(super) fn flag_account_issue(&mut self, url: &str, kind: IssueKind, cx: &mut Context<Self>) {
    self.settings.update(cx, |model, cx| {
      let Some(account) = model.accounts.items.iter_mut().find(|account| RepoRef::for_account(account, url).is_some()) else { return };
      let (action, permission) = match kind {
        IssueKind::PullRequests => (tr("accountsOpeningPull"), account.provider.pull_request_permission().to_string()),
        IssueKind::Push => (tr("accountsPushingOr"), account.provider.push_permission().to_string()),
        IssueKind::Workflows => (tr("accountsPushingCommits"), trf("accountsClassicToken", &[&ws_git::WORKFLOWS_REFUSED])),
      };
      account.issue = Some(trf("accountsActionRefused", &[&action, &permission]));
      if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
        crate::failures::save_failed(tr("commonTheAccounts"), error, cx);
      }
      cx.notify();
    });
  }

  /// Shows a failed push, pull or fetch. When connecting the account again would fix it, the notification has a **Reconnect
  /// account** button that opens Settings on Git accounts and, over it, the connect dialog for the account that serves `url` (or an
  /// empty one when none does).
  pub(super) fn push_remote_failure(&mut self, message: String, url: &str, window: &mut Window, cx: &mut Context<Self>) {
    let notification = self.remote_failure(message, url, cx);
    window.push_notification(notification(), cx);
  }

  /// Records such a failure and returns what makes its notification, as often as it has to be shown.
  pub(super) fn remote_failure(&self, message: String, url: &str, cx: &mut Context<Self>) -> impl Fn() -> Notification + 'static {
    // Only the record is wanted here, so that showing the notification again does not record it again.
    let _ = crate::failure(message.clone());
    let account = self.settings.read(cx).accounts.items.iter().find(|account| RepoRef::for_account(account, url).is_some()).cloned();
    let workspace = cx.entity().downgrade();
    move || remote_failure_notification(message.clone(), account.clone(), workspace.clone())
  }

  /// Sets or clears what is wrong with an account's token.
  pub(super) fn set_account_issue(&mut self, key: &str, issue: Option<String>, cx: &mut Context<Self>) {
    self.settings.update(cx, |model, cx| {
      if let Some(account) = model.accounts.items.iter_mut().find(|account| account.key() == key) {
        account.issue = issue;
      }
      if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
        crate::failures::save_failed(tr("commonTheAccounts"), error, cx);
      }
      cx.notify();
    });
  }

  /// Asks the service what the account's token may do (see `ws_hosting::verify_permissions`; nothing is changed) in the open
  /// project's repository if the account serves it, else in the account's first repository. A fixed account loses its warning.
  pub(crate) fn recheck_account(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
    let Some(account) = self.settings.read(cx).accounts.items.iter().find(|account| account.key() == key).cloned() else { return };
    if self.settings.read(cx).rechecking.contains(&key) {
      return;
    }
    self.settings.update(cx, |model, cx| {
      model.rechecking.push(key.clone());
      cx.notify();
    });
    let remote = self.projects.active.as_ref().and_then(|root| ws_git::remote_url(root));
    let keychain = self.settings.read(cx).accounts.keychain();
    let work = cx.background_executor().spawn({
      let account = account.clone();
      async move {
        let token = keychain.get(&account.key()).ok_or(tr("accountsTokenNot").to_string())?;
        let connection = Connection { account: account.clone(), token };
        // The user asked to check again: what was read before is asked again.
        connection.expire();
        let own = remote.and_then(|url| RepoRef::for_account(&account, &url).map(|repository| (repository, url)));
        let (repository, url) = match own {
          Some(found) => found,
          None => {
            let first = ws_hosting::repository_page(&connection, None)?.items.into_iter().next().ok_or(tr("accountsAccountNo"))?;
            let repository = RepoRef::for_account(&account, &first.clone_url).ok_or(tr("accountsTellRepositoryFailed"))?;
            (repository, first.clone_url)
          }
        };
        let report = ws_hosting::verify_permissions(&connection, &repository, &url);
        let confirmed = report.push.is_some() || report.pull_requests.is_some();
        let problems = if confirmed { report.missing(account.provider) } else { ws_hosting::check_access(&connection).warnings(account.provider) };
        Ok::<_, String>((problems, confirmed, repository.full_name()))
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.settings.update(cx, |model, cx| {
          model.rechecking.retain(|checking| checking != &key);
          cx.notify();
        });
        let label = describe(&account);
        match result {
          Ok((problems, true, repository)) if problems.is_empty() => {
            this.set_account_issue(&key, None, cx);
            // Issue moves the account was refused can go now.
            this.retry_issue_moves(window, cx);
            window.push_notification(Notification::info(trf("accountsLabelNo", &[&label, &repository])), cx);
          }
          Ok((problems, _, _)) if !problems.is_empty() => {
            let issue = trf("accountsStillMissing", &[&(problems.join("; "))]);
            this.set_account_issue(&key, Some(issue.clone()), cx);
            window.push_notification(Notification::warning(trf("accountsLabelIssue", &[&label, &issue])), cx);
          }
          Ok(_) => window.push_notification(Notification::warning(trf("accountsLabelService", &[&label])), cx),
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
      });
    })
    .detach();
  }

  /// Opens Settings on one of its pages ("General", "Accounts", …) in a modal; if it is open already, the page changes.
  pub(crate) fn open_settings_page(&mut self, page: &'static str, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(settings) = &self.app_settings {
      settings.update(cx, |settings, cx| settings.show_page(page, cx));
      return;
    }
    let fallback = self.new_project_dir(cx);
    let workspace = cx.entity();
    let profiles = cx.new({
      let workspace = workspace.clone();
      |cx| ProfileManager::new(workspace, cx)
    });
    let accounts = cx.new({
      let (settings, workspace) = (self.settings.clone(), workspace.clone());
      |cx| AccountsList::new(settings, workspace, cx)
    });
    let updates = cx.new({
      let settings = self.settings.clone();
      |cx| UpdatePanel::new(settings, cx)
    });
    let settings = self.settings.clone();
    let view = cx.new(|cx| SettingsWindow::new(settings, workspace, fallback, profiles, accounts, updates, page, window, cx));
    // What was on screen stays as it is under the modal.
    self.app_settings = Some(view);
    cx.notify();
  }
}

// The accounts of the assistants, added here so that the footer and the settings page do it alike.
impl Workspace {
  /// Adds an account of an agent and starts its sign-in.
  pub(crate) fn add_agent_account(&mut self, assistant: crate::assistants::Assistant, window: &mut Window, cx: &mut Context<Self>) {
    let store = crate::settings::Store(self.settings.clone());
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos()).to_string();
    let count = store.preferences(cx).agents.accounts.iter().filter(|account| account.agent == assistant.id).count();
    let account = ws_storage::AgentAccount { id, agent: assistant.id.clone(), name: trf("agentAccountsAccount", &[&(count + 2)]) };
    if let Err(error) = std::fs::create_dir_all(account.folder()) {
      window.push_notification(crate::failure(trf("accountMakeAccountsFailed", &[&error])), cx);
      return;
    }
    crate::agent_settings::update_agents(&store, cx, |agents| agents.accounts.push(account.clone()));
    self.sign_agent_account(&assistant, Some(&account), true, window, cx);
  }

  /// Runs the agent's sign-in or sign-out command for an account in the computer's terminal.
  pub(crate) fn sign_agent_account(
    &mut self,
    assistant: &crate::assistants::Assistant,
    account: Option<&ws_storage::AgentAccount>,
    sign_in: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(commands) = assistant.account.clone() else { return };
    let arguments = if sign_in { &commands.login } else { &commands.logout };
    // The terminal carries the account in use, so the built-in sign-in has to set it aside.
    let mut line = match account {
      Some(account) => format!("{}={} ", commands.variable, crate::assistants::quoted(&account.folder().to_string_lossy())),
      None => crate::agent_settings::own_sign_in_prefix(
        &crate::settings::Store(self.settings.clone()).preferences(cx).agents,
        &assistant.id,
        &commands.variable,
      ),
    };
    line.push_str(&assistant.program);
    for word in arguments {
      line.push(' ');
      line.push_str(word);
    }
    self.run_in_computer_terminal(line, window, cx);
  }
}

/// The notification of a failed push, pull or fetch, with the button that gets past it where there is one.
fn remote_failure_notification(message: String, account: Option<ws_hosting::Account>, workspace: WeakEntity<Workspace>) -> Notification {
  let mut notification = Notification::error(message.clone());
  if needs_reconnect(&message) {
    let workspace = workspace.clone();
    // As content, the button sits under the message (an action would stand beside it and squeeze the text); it keeps the
    // notification open, as an action does.
    notification = notification.autohide(false).content(move |_, _, cx| {
      let (workspace, account) = (workspace.clone(), account.clone());
      h_flex()
        .pt_2()
        .child(Button::new("reconnect-account").label(tr("accountsReconnectAccount")).small().primary().on_click(cx.listener(
          move |this, _, window, cx| {
            this.dismiss(window, cx);
            let account = account.clone();
            let _ = workspace.update(cx, |workspace, cx| {
              // The settings stay behind the dialog, so the accounts are at hand once it closes.
              workspace.open_settings_page("Git accounts", window, cx);
              workspace.open_connect_account(account, window, cx);
            });
          },
        )))
        .into_any_element()
    });
  }
  if message.contains(ws_git::LOCAL_CHANGES_IN_THE_WAY) {
    let workspace = workspace.clone();
    notification = notification.autohide(false).content(move |_, _, cx| {
      let workspace = workspace.clone();
      h_flex()
        .pt_2()
        .child(Button::new("stash-and-pull").label(tr("accountsStashAndPull")).small().primary().on_click(cx.listener(move |this, _, window, cx| {
          this.dismiss(window, cx);
          let _ = workspace.update(cx, |workspace, cx| workspace.sync_remote_with(true, window, cx));
        })))
        .into_any_element()
    });
  }
  // The remote has commits the branch lacks: git says to fetch first, so the notification offers it.
  if message.contains(ws_git::FETCH_FIRST) {
    let workspace = workspace.clone();
    notification = notification.autohide(false).content(move |_, _, cx| {
      let workspace = workspace.clone();
      h_flex()
        .pt_2()
        .child(Button::new("fetch-first").label(tr("accountsFetchOrigin")).small().primary().on_click(cx.listener(move |this, _, window, cx| {
          this.dismiss(window, cx);
          let _ = workspace.update(cx, |workspace, cx| workspace.fetch_remote(window, cx));
        })))
        .into_any_element()
    });
  }
  notification
}
