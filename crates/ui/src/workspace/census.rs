//! Counts what a window still owns, so that a test can tell whether closing a project or a conversation released it.

use super::*;
use gpui_kit::base::Root;

/// What a window owns right now. Caches with a limit of their own (highlighting, diffs) are not listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceCensus {
  /// Terminal panes, in the drawer and in the panels at the right.
  pub terminals: usize,
  /// The subscriptions that follow those panes.
  pub terminal_subscriptions: usize,
  /// File buffers held by the editor groups.
  pub editor_buffers: usize,
  /// Projects that are not shown whose tabs the editor groups remember.
  pub editor_projects: usize,
  /// Bytes of text the editor groups keep for their Markdown previews.
  pub markdown_preview_bytes: usize,
  /// Projects that are not shown whose view the window remembers.
  pub retained_views: usize,
  /// Listed conversations.
  pub conversations: usize,
  /// What listens to single conversations.
  pub conversation_listeners: usize,
  /// Conversations whose turn runs.
  pub working: usize,
  /// Conversations that hold an assistant process.
  pub assistants: usize,
  /// Tasks of the listed conversations that have not ended.
  pub conversation_tasks: usize,
  /// Bytes of messages and assistant events that wait to be taken in.
  pub queued_bytes: usize,
  /// Listed conversations whose history is in memory.
  pub loaded_histories: usize,
}

/// The census of the window behind `handle`; `None` when it is not a workspace window.
pub fn resource_census(handle: AnyWindowHandle, cx: &mut App) -> Option<ResourceCensus> {
  let root = handle.downcast::<Root>()?;
  let workspace = root.read(cx).ok()?.view().clone().downcast::<Workspace>().ok()?;
  Some(workspace.read(cx).census(cx))
}

impl Workspace {
  /// Count what this window holds.
  fn census(&self, cx: &App) -> ResourceCensus {
    let mut census = ResourceCensus {
      terminals: self.terminal_tabs.values().map(|tabs| tabs.panes().len()).sum::<usize>() + self.side_shells.len(),
      terminal_subscriptions: self.terminal_subscriptions.values().map(Vec::len).sum(),
      retained_views: self.retained.len(),
      conversations: self.chats.len(),
      conversation_listeners: self.chat_listeners.values().map(|listeners| listeners.len()).sum(),
      ..ResourceCensus::default()
    };
    // Only what a listed conversation holds is counted here; one that outlives the list shows as a leaked entity.
    for chat in &self.chats {
      let chat = chat.read(cx);
      census.working += usize::from(chat.conversation.working);
      census.assistants += usize::from(chat.process_id().is_some());
      census.conversation_tasks += chat.pending_tasks();
      census.queued_bytes += chat.queued_bytes();
      census.loaded_histories += usize::from(chat.conversation.items.is_loaded() && !chat.conversation.items.is_empty());
    }
    for panel in self.editor_panels() {
      let (buffers, projects) = panel.read(cx).held();
      census.editor_buffers += buffers;
      census.editor_projects += projects;
      census.markdown_preview_bytes += panel.read(cx).preview_bytes();
    }
    census
  }
}
