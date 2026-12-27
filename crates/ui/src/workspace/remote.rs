//! What a window holds for the paired phone: its projects and conversations, and the start of a new conversation. `ws_remote` turns
//! them into what is sent.

use super::*;
use crate::assistants::{chosen, default_mode, named, unrestricted, Choice};
use crate::strings::tr;
use ws_conversation::Conversation;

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

  /// Asks the assistants for their limits and reads whose each account is, as opening the Usage page does.
  pub(crate) fn remote_ask_usage(&mut self, cx: &mut Context<Self>) {
    self.read_account_names(cx);
    self.refresh_usage(cx);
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

  /// The settings in force in this window. They are not all safe to send; the caller picks what is.
  pub(crate) fn remote_preferences<'a>(&self, cx: &'a App) -> &'a ws_storage::Preferences {
    &self.settings.read(cx).preferences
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

  /// The conversations of the window.
  pub(crate) fn remote_chats(&self) -> &[Entity<crate::chat::Chat>] {
    &self.chats
  }

  /// Starts a conversation with the assistant chosen for the app, without changing what the window shows. Returns its id.
  pub(crate) fn remote_start(&mut self, project: PathBuf, message: String, window: &mut Window, cx: &mut Context<Self>) -> Result<String, String> {
    let agents = self.settings.read(cx).preferences.agents.clone();
    let assistant = chosen(&agents).filter(|(assistant, _)| agents.chat && !assistant.chat.is_empty());
    let Some((assistant, account)) = assistant else { return Err(tr("remoteNoAssistant").to_string()) };
    let provider = agents.provider(&assistant.id);
    let name_of = |choices: &[Choice], name: &str| named(choices, name).map(|at| choices[at].name.clone());
    let mut conversation = Conversation::new(project.clone(), project.clone(), &assistant.id);
    conversation.model = name_of(&assistant.models, &provider.model);
    conversation.effort = name_of(&assistant.efforts, &provider.effort);
    conversation.mode = default_mode(&assistant, &agents).map(|at| assistant.modes[at].name.clone());
    conversation.account = account;
    // Nobody may be at the computer, so what was not agreed to is reported instead of asked for.
    let unrestricted = unrestricted(&assistant.modes, conversation.mode.as_deref());
    if crate::trust_gate::needed(&self.settings.read(cx).trust, &project, &project, unrestricted).is_some() {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    let id = conversation.id.clone();
    let chat = self.add_chat(conversation, window, cx);
    chat.update(cx, |chat, cx| chat.send(message.clone(), cx));
    self.name_chat(&chat, message, cx);
    cx.notify();
    Ok(id)
  }
}
