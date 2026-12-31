//! The Inbox in the window: its rail button, when its items are looked for, and what the page asks the window to do.

use super::*;
use crate::{
  inbox::{InboxEvent, InboxPage},
  strings::tr,
};
use std::{collections::HashMap, time::Duration};

/// How long after the window opens the first look is taken, so that it does not compete with the start.
const FIRST_LOOK: Duration = Duration::from_secs(15);

/// How often new items are looked for after that.
const EVERY: Duration = Duration::from_secs(300);

// The window's side of the page.
impl Workspace {
  /// Looks for new items for as long as the window is open, so that the rail can mark them.
  pub(super) fn watch_inbox(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
      let mut wait = FIRST_LOOK;
      loop {
        cx.background_executor().timer(wait).await;
        wait = EVERY;
        let looked = this.update_in(cx, |this, window, cx| {
          // A simulated run asks no service, and without an account there is none to ask.
          if ws_simulations::is_active(cx) || this.settings.read(cx).accounts.items.is_empty() {
            return;
          }
          this.refresh_inbox(window, cx);
        });
        if looked.is_err() {
          return;
        }
      }
    })
  }

  /// The conversation of each issue and pull request that has one, by the item's address. An active conversation goes before an
  /// archived one, and among equals the one changed last.
  pub(crate) fn linked_chats(&self, cx: &App) -> HashMap<String, Entity<crate::chat::Chat>> {
    let mut chats: Vec<_> = self.chats.iter().collect();
    // The preferred one comes last, so that it replaces the others of its item.
    chats.sort_by_key(|chat| {
      let conversation = &chat.read(cx).conversation;
      (!conversation.archived, conversation.updated)
    });
    let linked = chats.into_iter().flat_map(|chat| {
      let addresses = ws_conversation::linked_addresses(chat.read(cx).conversation.items.opening());
      addresses.map(move |address| (address.to_string(), chat.clone()))
    });
    linked.collect()
  }

  /// The projects whose repositories the inbox lists.
  fn inbox_projects(&self) -> Vec<Project> {
    self.navigator_projects().into_iter().cloned().collect()
  }

  /// The page, made the first time it is needed.
  fn inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InboxPage> {
    if let Some(page) = &self.inbox_page {
      return page.clone();
    }
    let (settings, file) = (self.settings.clone(), self.profile.dir().join("inbox.json"));
    let workspace = cx.weak_entity();
    let page = cx.new(|cx| InboxPage::new(settings, workspace, file, window, cx));
    self._inbox = vec![
      cx.observe(&page, |_, _, cx| cx.notify()),
      cx.subscribe_in(&page, window, |this, _, event: &InboxEvent, window, cx| match event {
        InboxEvent::Compose { project, context } => this.compose_about(project.clone(), context.clone(), window, cx),
        InboxEvent::Open(chat) => this.show_chat(chat, window, cx),
        InboxEvent::Accounts => this.open_settings_page("Git accounts", window, cx),
        InboxEvent::Refresh => this.refresh_inbox(window, cx),
        InboxEvent::Listed(repositories) => this.log_repositories(repositories, cx),
        InboxEvent::StartEach(items) => this.start_each_about(items.clone(), window, cx),
      }),
    ];
    self.inbox_page = Some(page.clone());
    page
  }

  /// Lists the projects' repositories again.
  fn refresh_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let projects = self.inbox_projects();
    self.inbox(window, cx).update(cx, |page, cx| page.refresh(projects, cx));
  }

  /// Gives the main area to the Inbox.
  pub(super) fn show_inbox(&mut self, _: &crate::ShowInbox, window: &mut Window, cx: &mut Context<Self>) {
    self.leave_settings();
    self.inbox_open = true;
    let projects = self.inbox_projects();
    self.inbox(window, cx).update(cx, |page, cx| page.refresh_if_stale(projects, cx));
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// The rail button of the Inbox, under Git, with a dot while something is unread.
  pub(super) fn render_inbox_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let chosen = self.inbox_open && self.composer.is_none() && self.shown_chat.is_none();
    // The command starts at the window's own focus handle, so it arrives wherever the keyboard is.
    let focus = self.focus_handle.clone();
    let button = activity_tab("inbox-view", Icon::empty().path("icons/circle-dot.svg"), tr("inboxTitle"), chosen, &palette, move |_, window, cx| {
      focus.dispatch_action(&crate::ShowInbox, window, cx)
    });
    let unread = self.inbox_page.as_ref().is_some_and(|page| page.read(cx).unread());
    div().relative().size_9().flex_none().child(button).children(unread.then(|| activity_corner_dot(cx.theme().primary, cx)))
  }
}
