//! The filter of the inbox, behind the funnel at the end of its search field. It is a panel like that of the thread column, so
//! it stays open while several choices are made. Its groups fold like the categories of the project menu, which keeps it short
//! however many choices and projects there are.

use super::InboxPage;
use crate::{
  components::{avatar_look, KeyboardStop as _},
  inbox_filter::{Filter, ItemState, Since},
  strings::tr,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
  workspace::MENU_GAP,
};
use gpui_kit::component::{
  button::Button, h_flex, label::Label, popover::Popover, scroll::ScrollableElement as _, separator::Separator, v_flex, ActiveTheme as _, Icon,
  IconName, Sizable as _,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{collections::BTreeMap, rc::Rc};
use ws_storage::Project;

/// How wide the filter's panel is, as that of the thread column: its rows are an icon, a short name and a tick.
const FILTER_WIDTH: Pixels = px(216.);

/// The height of the window that the panel cannot use: what is above it, down to the funnel under the title band, and the margin
/// under it. A panel taller than the rest would be moved up as a whole by the popover, under the pointer that unfolded a group.
const FILTER_CLEARANCE: Pixels = px(100.);

/// A group of choices that can be unfolded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Group {
  Updated,
  Status,
  Type,
  Projects,
}

// The panel and its rows.
impl InboxPage {
  /// The funnel and its panel.
  pub(super) fn filter_menu(&self, trigger: Button, cx: &mut Context<Self>) -> impl IntoElement {
    let page = cx.entity();
    // The Kit's popover keeps whether it is open and closes on a click outside and on Escape. Its right edge is the funnel's,
    // since the funnel ends the column's search field.
    Popover::new("inbox-filter-popover").appearance(false).anchor(Anchor::TopRight).trigger(trigger).content(move |_, window, cx| {
      // The content is rebuilt with each frame, so the ticks and the folding follow every press while it is open.
      // It ends inside the window, so unfolding a group grows it downwards only.
      let room = window.viewport_size().height - FILTER_CLEARANCE;
      let rows = page.update(cx, |this, cx| this.filter_rows(cx));
      div()
        .id("inbox-filter-panel")
        .test_support()
        .occlude()
        .mt(MENU_GAP)
        .w(FILTER_WIDTH)
        .bg(colors(cx).background)
        .border_1()
        .border_color(cx.theme().border)
        .rounded_md()
        .shadow_lg()
        .overflow_hidden()
        // A short window scrolls the rows instead of cutting them off.
        .child(div().id("inbox-filter-list").max_h(room).overflow_y_scrollbar().child(v_flex().py_1().children(rows)))
    })
  }

  /// Unfolds the group, or folds it again. The page remembers this while it lives.
  fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
    if !self.open_groups.remove(&group) {
      self.open_groups.insert(group);
    }
    cx.notify();
  }

  /// The rows of the panel: the single choice for the account, then the groups and the way back to the default.
  fn filter_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let page = cx.entity().downgrade();
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // A row that changes the filter when it is pressed: its mark, its name and, at the right end, a tick while it is chosen.
    let choice = |id: String, mark: AnyElement, words: SharedString, chosen: bool, change: Rc<dyn Fn(&mut Filter)>, cx: &App| {
      let page = page.clone();
      // A chosen row and the row under the pointer share one neutral fill, and the tick tells them apart. The rows of an unfolded
      // group lie on its band, which needs a fill of its own, as inside a project category.
      let grouped = !matches!(id.as_str(), "inbox-filter-mine" | "inbox-filter-clear");
      let fill = if grouped { palette.rail_item_hover } else { palette.hover };
      h_flex()
        .id(SharedString::from(id))
        .test_support()
        .keyboard_row(cx)
        .aria_label(words.clone())
        .h_7()
        .gap_2()
        .px_2p5()
        .items_center()
        .text_size(FONT_SIZE)
        .cursor_pointer()
        .when(chosen, |row| row.bg(fill))
        .hover(move |row| row.bg(fill))
        .child(mark)
        .child(Label::new(words).flex_1().min_w_0().truncate())
        .when(chosen, |row| row.child(Icon::new(IconName::Check).size_3p5().flex_none()))
        .on_click(move |_, _, cx| {
          let _ = page.update(cx, |this, cx| this.choose(|filter| change(filter), cx));
        })
        .into_any_element()
    };
    // An icon that says nothing by its color is quiet, like the headings.
    let plain = |path: &'static str| Icon::empty().path(path).size_3p5().flex_none().text_color(muted).into_any_element();
    // The head of a group, which folds and unfolds it, with the chevron of the project menu's categories.
    let head = |group: Group, words: &'static str, cx: &mut Context<Self>| {
      let open = self.open_groups.contains(&group);
      h_flex()
        .id(SharedString::from(format!("inbox-filter-group-{group:?}")))
        .test_support()
        .keyboard_row(cx)
        .aria_label(words)
        .h_7()
        .gap_1()
        .px_2p5()
        .items_center()
        .cursor_pointer()
        .text_size(FONT_SIZE_SM)
        .text_color(muted)
        .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall())
        .child(Label::new(words).flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(group, cx)))
        .into_any_element()
    };
    let line = || Separator::horizontal().my_1().into_any_element();
    // An unfolded group, its head and its choices, lies on a band of its own from one side of the panel to the other.
    let band = |rows: &mut Vec<AnyElement>, from: usize, open: bool| {
      if open {
        let group = rows.split_off(from);
        rows.push(v_flex().bg(palette.rail_hover).children(group).into_any_element());
      }
    };
    let filter = &self.filter;

    let mut rows = vec![
      choice(
        "inbox-filter-mine".into(),
        plain("icons/user.svg"),
        tr("viewAssignedToMe").into(),
        filter.assigned_to_me,
        Rc::new(|filter| filter.assigned_to_me = !filter.assigned_to_me),
        cx,
      ),
      line(),
    ];
    // The age is one choice of several.
    let from = rows.len();
    rows.push(head(Group::Updated, tr("toolUpdateCardUpdated"), cx));
    if self.open_groups.contains(&Group::Updated) {
      for (since, words, icon) in [
        (Since::Any, tr("inboxAnyTime"), "icons/infinity.svg"),
        (Since::Day, tr("navigatorSessionsToday"), "icons/sun.svg"),
        (Since::Week, tr("navLast7Days"), "icons/calendar-days.svg"),
        (Since::Month, tr("filterLast30Days"), "icons/calendar.svg"),
      ] {
        let pick = Rc::new(move |filter: &mut Filter| filter.since = since);
        rows.push(choice(format!("inbox-filter-since-{since:?}"), plain(icon), words.into(), filter.since == since, pick, cx));
      }
    }
    band(&mut rows, from, self.open_groups.contains(&Group::Updated));
    // A line sets each group apart from the one above it, folded or not.
    rows.push(line());
    // States, types and projects add up.
    let from = rows.len();
    rows.push(head(Group::Status, tr("commonStatus"), cx));
    if self.open_groups.contains(&Group::Status) {
      for (state, words, icon) in [
        (ItemState::Open, tr("commonOpen"), "icons/circle-dot.svg"),
        (ItemState::Draft, tr("viewDraft"), "icons/git-pull-request-draft.svg"),
        (ItemState::Closed, tr("viewClosed"), "icons/circle-check.svg"),
        (ItemState::Merged, tr("viewMerged"), "icons/git-merge.svg"),
      ] {
        let toggle = Rc::new(move |filter: &mut Filter| filter.toggle_state(state));
        rows.push(choice(format!("inbox-filter-state-{state:?}"), plain(icon), words.into(), filter.states.contains(&state), toggle, cx));
      }
    }
    band(&mut rows, from, self.open_groups.contains(&Group::Status));
    rows.push(line());
    let from = rows.len();
    rows.push(head(Group::Type, tr("viewType"), cx));
    if self.open_groups.contains(&Group::Type) {
      rows.push(choice(
        "inbox-filter-issues".into(),
        plain("icons/circle-dot.svg"),
        tr("commonIssues").into(),
        filter.issues,
        Rc::new(|filter| filter.issues = !filter.issues),
        cx,
      ));
      rows.push(choice(
        "inbox-filter-pulls".into(),
        plain("icons/git-pull-request.svg"),
        tr("inboxPullRequests").into(),
        filter.pulls,
        Rc::new(|filter| filter.pulls = !filter.pulls),
        cx,
      ));
    }
    band(&mut rows, from, self.open_groups.contains(&Group::Type));
    // Projects are only worth choosing between when the list holds several.
    let projects: BTreeMap<String, &Project> = self.entries.iter().map(|entry| (entry.source.project.name(), &entry.source.project)).collect();
    if projects.len() > 1 {
      rows.push(line());
      let from = rows.len();
      rows.push(head(Group::Projects, tr("commonProjects"), cx));
      if self.open_groups.contains(&Group::Projects) {
        for (name, project) in projects {
          // The project's avatar, as in the project menu.
          let look = avatar_look(project, false, cx);
          let avatar = div()
            .flex_none()
            .size_4()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(crate::theme::raised(palette.surface_alt, cx))
            .text_color(look.text)
            .when_some(look.fill, |avatar, fill| avatar.bg(fill))
            .child(match look.icon {
              Some(icon) => Icon::empty().path(icon).size_3p5().into_any_element(),
              None => div().text_size(FONT_SIZE_SM).child(look.letter).into_any_element(),
            })
            .into_any_element();
          let chosen = filter.projects.contains(&name);
          let id = format!("inbox-filter-project-{name}");
          let words = SharedString::from(name.clone());
          let toggle = Rc::new(move |filter: &mut Filter| filter.toggle_project(&name));
          rows.push(choice(id, avatar, words, chosen, toggle, cx));
        }
      }
      band(&mut rows, from, self.open_groups.contains(&Group::Projects));
    }
    rows.push(line());
    rows.push(choice(
      "inbox-filter-clear".into(),
      plain("icons/x.svg"),
      tr("viewClearFilters").into(),
      false,
      Rc::new(|filter| *filter = Filter::default()),
      cx,
    ));
    rows
  }
}
