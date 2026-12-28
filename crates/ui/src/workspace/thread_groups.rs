//! The groups of the thread list (pinned, working, recent and the days of the finished ones): the row above each one, which folds
//! it, and the menu on that row. What is folded is kept in the preferences, so that the list comes back as it was left.

use super::activity::{Session, Target};
use super::*;
use crate::activity_state::SessionState;
use crate::chat::Chat;
use crate::components::KeyboardStop as _;
use crate::menu::MenuButton as _;
use crate::strings::tr;
use gpui_kit::component::menu::PopupMenuItem;

/// One stretch of the thread list, in no particular order; the list's own sorting decides where each stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ThreadGroup {
  Pinned,
  Working,
  Recent,
  Today,
  Yesterday,
  LastWeek,
  Older,
}

// What a group is called, on screen and in the preferences, and what may be done with all of it.
impl ThreadGroup {
  /// The name saved in the preferences; it does not change with the language of the interface.
  pub(super) fn key(self) -> &'static str {
    match self {
      Self::Pinned => "pinned",
      Self::Working => "working",
      Self::Recent => "recent",
      Self::Today => "today",
      Self::Yesterday => "yesterday",
      Self::LastWeek => "last-week",
      Self::Older => "older",
    }
  }

  /// The heading shown above the group.
  fn title(self) -> &'static str {
    match self {
      Self::Pinned => tr("navPinned"),
      Self::Working => tr("commonWorkingNow"),
      Self::Recent => tr("navRecent"),
      Self::Today => tr("navigatorSessionsToday"),
      Self::Yesterday => tr("navYesterday"),
      Self::LastWeek => tr("navLast7Days"),
      Self::Older => tr("commonOlder"),
    }
  }

  /// Whether the group holds only finished work, which can be set aside as a whole. Pinned, running and unfinished threads are
  /// still wanted, so they are archived one by one.
  fn finished(self) -> bool {
    matches!(self, Self::Today | Self::Yesterday | Self::LastWeek | Self::Older)
  }
}

// Folding the groups and acting on all the threads of one.
impl Workspace {
  /// Whether the group's threads are hidden. A search shows its matches wherever they are, without changing what is folded.
  pub(super) fn thread_group_folded(&self, group: ThreadGroup, cx: &App) -> bool {
    self.navigator_query(cx).is_empty() && self.settings.read(cx).preferences.collapsed_thread_groups.iter().any(|key| key == group.key())
  }

  /// Changes which groups are folded, saves that for the next start and draws the list again.
  fn change_folded_groups(&mut self, change: impl FnOnce(&mut Vec<String>), cx: &mut Context<Self>) {
    crate::settings::Store(self.settings.clone()).update(cx, |preferences| change(&mut preferences.collapsed_thread_groups));
    cx.notify();
  }

  /// Folds a group, or opens it again.
  fn toggle_thread_group(&mut self, group: ThreadGroup, cx: &mut Context<Self>) {
    self.change_folded_groups(
      |folded| match folded.iter().position(|key| key == group.key()) {
        Some(at) => {
          folded.remove(at);
        }
        None => folded.push(group.key().to_owned()),
      },
      cx,
    );
  }

  /// Marks the unread conversations among `chats` as read, and saves that.
  fn read_threads(&mut self, chats: &[Entity<Chat>], cx: &mut Context<Self>) {
    for chat in chats {
      chat.update(cx, |chat, cx| {
        if std::mem::take(&mut chat.conversation.unseen) {
          chat.changed(cx);
        }
      });
    }
    cx.notify();
  }

  /// The row above a group's threads: folding it, and a menu for the group. `shown` names every group of the list, for folding
  /// them all.
  pub(super) fn thread_group_row(&self, group: ThreadGroup, sessions: &[Session], shown: Vec<ThreadGroup>, cx: &Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let folded = self.thread_group_folded(group, cx);
    let workspace = cx.entity();
    // The menu is about the threads the filters leave in this group, which is what the user sees under the heading.
    let chats: Vec<Entity<Chat>> = sessions
      .iter()
      .filter_map(|session| match &session.target {
        Target::Chat(chat) => Some(chat.clone()),
        _ => None,
      })
      .collect();
    let unread: Vec<Entity<Chat>> = sessions
      .iter()
      .filter(|session| session.state == SessionState::Done)
      .filter_map(|session| match &session.target {
        Target::Chat(chat) => Some(chat.clone()),
        _ => None,
      })
      .collect();
    // In the archive the same entry brings the group back instead.
    let restoring = self.navigator_archived;
    let archivable = group.finished() && !chats.is_empty();
    let menu = Button::new(SharedString::from(format!("thread-group-menu-{}", group.key())))
      .ghost()
      .xsmall()
      .icon(IconName::Ellipsis)
      .tooltip(tr("threadGroupsActions"))
      .native_dropdown_menu(move |mut menu, _, _| {
        if !unread.is_empty() {
          let (reading, unread) = (workspace.clone(), unread.clone());
          menu = menu.item(
            PopupMenuItem::new(tr("threadGroupsMarkRead")).on_click(move |_, _, cx| reading.update(cx, |this, cx| this.read_threads(&unread, cx))),
          );
        }
        if archivable {
          let (archiving, chats) = (workspace.clone(), chats.clone());
          let label = if restoring { tr("threadGroupsRestoreAll") } else { tr("threadGroupsArchiveAll") };
          menu = menu.item(
            PopupMenuItem::new(label)
              .icon(Icon::empty().path(if restoring { "icons/archive-restore.svg" } else { "icons/archive.svg" }))
              .on_click(move |_, window, cx| archiving.update(cx, |this, cx| this.archive_chats(&chats, !restoring, window, cx))),
          );
        }
        if !unread.is_empty() || archivable {
          menu = menu.separator();
        }
        let (folding, opening, all) = (workspace.clone(), workspace.clone(), shown.clone());
        menu
          .item(PopupMenuItem::new(tr("threadGroupsCollapseAll")).on_click(move |_, _, cx| {
            folding.update(cx, |this, cx| {
              this.change_folded_groups(
                |folded| {
                  for group in &all {
                    if !folded.iter().any(|key| key == group.key()) {
                      folded.push(group.key().to_owned());
                    }
                  }
                },
                cx,
              )
            })
          }))
          .item(
            PopupMenuItem::new(tr("threadGroupsExpandAll"))
              .on_click(move |_, _, cx| opening.update(cx, |this, cx| this.change_folded_groups(Vec::clear, cx))),
          )
      });
    let row = h_flex()
      .id(SharedString::from(format!("thread-group-{}", group.key())))
      .test_support()
      .keyboard_row(cx)
      .aria_label(group.title())
      .flex_none()
      .w_full()
      .gap_1()
      .px_3()
      .py_1()
      .items_center()
      .cursor_pointer()
      .text_xs()
      .text_color(muted)
      .child(Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall())
      .child(Label::new(group.title()).flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD))
      // A press on the menu button must not fold the group as well.
      .child(div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu))
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_thread_group(group, cx)));
    // A folded group has no card under it to draw the line that parts it from the next heading.
    row.when(folded, |row| row.border_b_1().border_color(crate::theme::row_divider(&colors(cx)))).into_any_element()
  }
}
