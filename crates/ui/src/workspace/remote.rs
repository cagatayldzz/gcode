//! What a window holds for the paired phone: its projects and conversations, and the start of a new conversation. `ws_remote` turns
//! them into what is sent.

use super::*;

/// What a window knows about usage, gathered on the interface thread for the work off it.
pub(crate) struct RemoteUsage {
  /// Each sign-in with what is known of its limits, and whether new conversations use it.
  pub accounts: Vec<(crate::usage_window::Assistant, Option<crate::usage_window::Answer>, bool)>,
  /// The log folders, each with its added account.
  pub homes: Vec<(ws_conversation::Agent, Option<String>, PathBuf)>,
  pub logs: std::sync::Arc<std::sync::Mutex<ws_conversation::Cache>>,
}

// What a window holds, for the phone.
impl Workspace {
  /// The name a conversation's project goes by.
  pub(crate) fn remote_project_name(&self, path: &Path) -> String {
    if path == super::navigator::threads_dir() {
      return String::new();
    }
    let chosen = self.projects.projects.iter().find(|project| project.path == path).and_then(|project| project.name.clone());
    chosen.unwrap_or_else(|| path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
  }

  /// The projects the window lists, as path and name.
  pub(crate) fn remote_projects(&self) -> Vec<(String, String)> {
    let listed = self.projects.projects.iter().filter(|project| project.listed && project.path.is_dir());
    listed.map(|project| (project.path.to_string_lossy().into_owned(), self.remote_project_name(&project.path))).collect()
  }

  /// The commits the user starred in this project.
  pub(crate) fn remote_bookmarks(&self, project: &Path) -> Vec<String> {
    self.projects.bookmarks(project).to_vec()
  }

  /// Asks the assistants for their limits and reads whose each account is, as opening the Usage page does.
  pub(crate) fn remote_ask_usage(&mut self, cx: &mut Context<Self>) {
    self.read_account_names(cx);
    self.refresh_usage(cx);
  }

  /// The limit windows of one account as they are known, for the meter under the phone's message box. Nobody is asked: the
  /// computer asks about the account in use by itself.
  pub(crate) fn remote_limits(&self, key: &(String, Option<String>), cx: &App) -> Vec<ws_remote::LimitWindow> {
    ws_remote::limit_windows(&self.known_usage(key, cx), crate::usage_window::now())
  }

  /// What the phone's usage summary is made of: the sign-ins with their limits, the folders of their logs, and the cache the
  /// logs are read through, which the Usage page shares.
  pub(crate) fn remote_usage(&self, cx: &App) -> RemoteUsage {
    let mut answers = self.usage_answers(cx);
    let chosen = self.global_account(cx);
    let accounts = self.usage_assistants(cx).into_iter().map(|assistant| {
      let key = (assistant.id.clone(), assistant.account.clone());
      let chosen = chosen.as_ref() == Some(&key);
      (assistant, answers.remove(&key), chosen)
    });
    RemoteUsage { accounts: accounts.collect(), homes: self.usage_homes(cx), logs: self.usage_logs.clone() }
  }

  /// The hosting accounts connected in this window's profile.
  pub(crate) fn remote_accounts(&self, cx: &App) -> ws_hosting::Accounts {
    self.settings.read(cx).accounts.clone()
  }

  /// The settings of the window's profile, whose trust and server files a phone's requests about tool servers follow.
  pub(crate) fn remote_settings(&self) -> &Entity<crate::settings::SettingsModel> {
    &self.settings
  }

  /// The settings in force in this window. They are not all safe to send; the caller picks what is.
  pub(crate) fn remote_preferences<'a>(&self, cx: &'a App) -> &'a ws_storage::Preferences {
    &self.settings.read(cx).preferences
  }

  /// What this window's editors know about a file a paired phone opens or saves: unsaved text, the settings that apply to it
  /// and the history a save adds to.
  pub(crate) fn remote_file(&self, path: &Path, cx: &App) -> (Option<String>, ws_storage::ProjectEditorSettings, Option<ws_storage::LocalHistory>) {
    // A link and the file it leads to are one buffer to the phone.
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let unsaved = self.editor_panels().find_map(|panel| panel.read(cx).unsaved_text(&target, cx));
    let editor = self.editor_panel.read(cx);
    (unsaved, editor.editor_preferences(path), editor.local_history())
  }

  /// The first of these files, by their real paths, that an editor of this window has unsaved changes to.
  pub(crate) fn remote_unsaved_among(&self, targets: &[PathBuf], cx: &App) -> Option<PathBuf> {
    self.editor_panels().find_map(|panel| panel.read(cx).unsaved_among(targets))
  }

  /// Whether an editor holds unsaved text of any file below `folder`.
  pub(crate) fn remote_unsaved_within(&self, folder: &Path, cx: &App) -> bool {
    self.editor_panels().any(|panel| panel.read(cx).unsaved_within(folder))
  }

  /// Where extensions keep the data of this window's profile.
  pub(crate) fn remote_data_root(&self) -> PathBuf {
    self.profile.dir().join("extension-data")
  }

  /// Has the view of an extension read its data again after a paired phone changed it.
  pub(crate) fn remote_refresh_extension(&mut self, extension: &str, cx: &mut Context<Self>) {
    let prefix = crate::settings::contributed_id(extension, "");
    for contributed in self.contributed.iter().filter(|contributed| contributed.id.starts_with(&prefix)) {
      contributed.view.update(cx, |view, cx| view.refresh(cx));
    }
  }

  /// Lists a project a paired phone added, without leaving what the window shows. With no project open yet, it opens.
  pub(crate) fn remote_add_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    if self.projects.active.is_none() {
      self.switch_project(window, cx, move |projects| projects.add(path));
    } else {
      // Known already but not shown: it is shown again.
      if self.projects.add_all([path.clone()]) == 0 {
        if let Some(project) = self.projects.projects.iter_mut().find(|project| project.path == path) {
          project.listed = true;
        }
      }
      self.persist_projects(cx);
    }
    cx.notify();
  }

  /// The starred projects, by path.
  pub(crate) fn remote_favorites(&self) -> Vec<String> {
    self.projects.favorites().map(|project| project.path.to_string_lossy().into_owned()).collect()
  }

  /// Stars or unstars a project this window has.
  pub(crate) fn remote_set_favorite(&mut self, path: &Path, favorite: bool, cx: &mut Context<Self>) {
    self.projects.set_favorite(path, favorite);
    self.persist_projects(cx);
    cx.notify();
  }

  /// Whether the user trusts the project, which only they can decide, on the computer.
  pub(crate) fn remote_trusted(&self, path: &Path, cx: &App) -> bool {
    self.project_trusted(path, cx)
  }

  /// The id of the profile the window belongs to.
  pub(crate) fn remote_profile(&self) -> String {
    self.profile.id.clone()
  }

  /// The actions the user saved for a project. Those shared in its config folder are read by the caller.
  pub(crate) fn remote_saved_actions(&self, root: &Path) -> Vec<ws_storage::ProjectAction> {
    self.saved_actions_of(root).to_vec()
  }

  /// The conversations of the window.
  pub(crate) fn remote_chats(&self) -> &[Entity<crate::chat::Chat>] {
    &self.chats
  }
}

// What the settings pages of a paired phone need from a window.
impl Workspace {
  /// The project folders this window's profile trusts.
  pub(crate) fn remote_trust_list(&self, cx: &App) -> Vec<std::path::PathBuf> {
    self.settings.read(cx).trust.projects.to_vec()
  }

  /// The project list as the exported file holds it.
  pub(crate) fn remote_export_workspace(&self) -> String {
    let home = std::env::home_dir().unwrap_or_default();
    ws_storage::export_workspace(&self.projects, &home)
  }

  /// Adds the categories and projects of an imported list that are not here yet, and returns how many projects were added.
  pub(crate) fn remote_import_projects(&mut self, imported: ws_storage::Imported, cx: &mut Context<Self>) -> usize {
    let before = self.projects.projects.len();
    for category in imported.list.categories {
      if !self.projects.categories.iter().any(|known| known.id == category.id) {
        self.projects.categories.push(category);
      }
    }
    for project in imported.list.projects {
      if !self.projects.projects.iter().any(|known| known.path == project.path) {
        self.projects.projects.push(project);
      }
    }
    self.persist_projects(cx);
    cx.notify();
    self.projects.projects.len() - before
  }
}

// What the account screens of a paired phone need from a window.
impl Workspace {
  /// The terminal of the home folder in front, where sign-ins and downloads run.
  pub(crate) fn remote_computer_terminal(&self, _: &App) -> Option<Entity<crate::terminal::Terminal>> {
    let tabs = self.terminal_tabs.get(&std::env::home_dir()?)?;
    tabs.tabs.get(tabs.active).and_then(|tab| tab.panes().first().cloned().cloned())
  }

  /// This window's Spotify player.
  pub(crate) fn remote_spotify(&self) -> Entity<ws_spotify::Spotify> {
    self.spotify.clone()
  }
}
