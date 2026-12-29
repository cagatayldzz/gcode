//! The groups of the thread list (pinned, working, recent and the days of the finished ones) and the heading above each one.

use super::*;
use crate::strings::tr;
use gpui_kit::component::separator::Separator;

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

// What a group is called, on screen and in element ids.
impl ThreadGroup {
  /// The name in the id of the heading; it does not change with the language of the interface.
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
}

// The heading is a plain label over a line: the groups are always open and have no actions of their own.
impl Workspace {
  /// The heading above a group's threads, parted from them by a line.
  pub(super) fn thread_group_row(&self, group: ThreadGroup, cx: &Context<Self>) -> AnyElement {
    v_flex()
      .id(SharedString::from(format!("thread-group-{}", group.key())))
      .test_support()
      .flex_none()
      .w_full()
      .px_3()
      .py_1p5()
      .gap_1p5()
      .text_xs()
      .text_color(cx.theme().muted_foreground)
      .child(Label::new(group.title()).truncate().font_weight(FontWeight::SEMIBOLD))
      .child(Separator::horizontal())
      .into_any_element()
  }
}
