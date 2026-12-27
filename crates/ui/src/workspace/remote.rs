//! What a window holds for the paired phone: its projects and conversations, and the start of a new conversation. `ws_remote` turns
//! them into what is sent.

use super::*;
use crate::assistants::{chosen, default_mode, named, unrestricted, Choice};
use crate::strings::tr;
use ws_conversation::Conversation;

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
