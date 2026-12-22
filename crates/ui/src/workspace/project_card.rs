//! What the card beside a conversation lists about its project, and what its rows do.

use super::*;
use crate::components::CardRequest;

/// How often the local servers are looked for while a card is on screen.
const LOOK_EVERY: Duration = Duration::from_secs(3);

impl Workspace {
  /// The project of the card on screen: that of the open conversation, or of the one being written.
  fn card_project(&self, cx: &App) -> Option<PathBuf> {
    match (&self.shown_chat, &self.composer) {
      (Some(chat), _) => Some(chat.read(cx).conversation.project.clone()),
      (None, Some(composer)) => Some(composer.project.clone()),
      (None, None) => None,
    }
    .filter(|project| self.projects.projects.iter().any(|entry| entry.path == *project))
  }

  /// Hands the open conversation the actions and servers its card lists.
  pub(super) fn sync_card(&mut self, cx: &mut Context<Self>) {
    let Some(chat) = self.shown_chat.clone() else { return };
    let actions = self.card_project(cx).map_or_else(Vec::new, |project| self.actions_of(&project).to_vec());
    let servers = self.servers.clone();
    let entry = self.card_project(cx).and_then(|path| self.projects.projects.iter().find(|entry| entry.path == path)).cloned();
    chat.update(cx, |chat, cx| {
      if chat.project != entry {
        chat.project = entry;
        cx.notify();
      }
      if chat.actions != actions || chat.servers != servers {
        (chat.actions, chat.servers) = (actions, servers);
        cx.notify();
      }
    });
  }

  /// Keeps looking for the local servers of the project whose card is on screen. The look itself is off the interface thread.
  pub(super) fn watch_servers(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(LOOK_EVERY).await;
      let Ok(project) = this.update(cx, |this, cx| this.card_project(cx)) else { return };
      let servers = match project {
        Some(project) => cx.background_executor().spawn(async move { ws_process::listening(&project) }).await,
        None => Vec::new(),
      };
      let shown = this.update(cx, |this, cx| {
        if this.servers != servers {
          this.servers = servers;
          this.sync_card(cx);
          cx.notify();
        }
      });
      if shown.is_err() {
        return;
      }
    })
  }

  /// Does what a row of the card asked, for the project of that card.
  pub(super) fn card_request(&mut self, project: PathBuf, request: CardRequest, window: &mut Window, cx: &mut Context<Self>) {
    // Actions and their terminals belong to the open project, so the card's project is opened first; the page stays.
    self.open_chat_project(project.clone(), window, cx);
    match request {
      CardRequest::Run(index) => self.run_project_action(project, index, window, cx),
      CardRequest::Edit(index) => self.edit_project_action(Some(index), window, cx),
      CardRequest::Add => self.edit_project_action(None, window, cx),
      CardRequest::Delete(index) => self.change_actions(
        &project,
        |actions| {
          if index < actions.len() {
            actions.remove(index);
          }
        },
        cx,
      ),
      CardRequest::Open(port) => self.open_browser(format!("http://localhost:{port}/"), window, cx),
    }
  }
}
