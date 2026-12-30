//! The filter of the inbox: a column at the right of the page, opened and closed by the funnel at the end of its search field.
//! Its rows are those of the column beside the automation editor: the name of the choice at the left, what is chosen at the right.

use super::InboxPage;
use crate::{
  components::{choice_row, menu_row, row_name, rows},
  inbox_filter::{Filter, ItemState, Since},
  strings::tr,
  theme::colors,
};
use gpui_kit::component::{
  button::{Button, ButtonVariants as _},
  h_flex,
  switch::Switch,
  v_flex, Disableable as _, Icon, Sizable as _,
};
use gpui_kit::*;
use std::collections::BTreeSet;

/// The states a pick in the status row can list, in the order of its menu.
const STATES: [(ItemState, &str); 4] =
  [(ItemState::Open, "commonOpen"), (ItemState::Draft, "viewDraft"), (ItemState::Closed, "viewClosed"), (ItemState::Merged, "viewMerged")];

/// One of the two kinds of item the type row can list.
#[derive(Clone, Copy)]
enum Kind {
  Issues,
  Pulls,
}

/// What a row with several ticks says: every choice by one word, none by another, and otherwise the names of the ticked ones.
fn ticked<T>(choices: &[(T, SharedString, bool)]) -> SharedString {
  let names: Vec<&str> = choices.iter().filter(|(_, _, ticked)| *ticked).map(|(_, name, _)| name.as_ref()).collect();
  match names.len() {
    0 => tr("agentSettingsNone").into(),
    count if count == choices.len() => tr("commonAll").into(),
    _ => names.join(", ").into(),
  }
}

// The column and its rows.
impl InboxPage {
  /// Shows the filter's column, or closes it. The choices stay in force while it is closed.
  pub(super) fn toggle_filters(&mut self, cx: &mut Context<Self>) {
    self.filters_shown = !self.filters_shown;
    cx.notify();
  }

  /// A handler for a choice made in the column, which changes the filter.
  fn filter_setter<T: 'static>(cx: &mut Context<Self>, change: impl Fn(&mut Filter, T) + Clone + 'static) -> impl Fn(T, &mut App) + Clone + 'static {
    let page = cx.entity().downgrade();
    move |value, cx| {
      let change = change.clone();
      // The page may be gone by the time a menu row is chosen; there is then nothing left to filter.
      let _ = page.update(cx, |this, cx| this.choose(|filter| change(filter, value), cx));
    }
  }

  /// The column at the right of the page.
  pub(super) fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let filter = &self.filter;

    // The account is a yes or no, so it has a switch instead of a menu.
    let set_mine = Self::filter_setter(cx, |filter, value| filter.assigned_to_me = value);
    let mine = h_flex().h_9().px_2().items_center().justify_between().child(row_name("icons/user.svg", tr("viewAssignedToMe"), &palette)).child(
      Switch::new("inbox-filter-mine")
        .accessibility_label(tr("viewAssignedToMe"))
        .checked(filter.assigned_to_me)
        .on_click(move |value, _, cx| set_mine(*value, cx)),
    );

    // The age is one choice of several.
    let ages =
      [(Since::Any, "inboxAnyTime"), (Since::Day, "navigatorSessionsToday"), (Since::Week, "navLast7Days"), (Since::Month, "filterLast30Days")];
    let ages = ages.into_iter().map(|(since, words)| (since, SharedString::from(tr(words)))).collect();
    let set_since = Self::filter_setter(cx, |filter, since| filter.since = since);
    let updated = choice_row("inbox-filter-updated", "icons/calendar.svg", tr("toolUpdateCardUpdated"), ages, filter.since, &palette, set_since);

    // States, types and projects add up, so each pick in their menus ticks or unticks one.
    let states: Vec<_> = STATES.into_iter().map(|(state, words)| (state, SharedString::from(tr(words)), filter.states.contains(&state))).collect();
    let set_state = Self::filter_setter(cx, |filter, state| filter.toggle_state(state));
    let status = menu_row("inbox-filter-status", "icons/circle-dot.svg", tr("commonStatus"), ticked(&states), states, &palette, set_state);

    let kinds = vec![
      (Kind::Issues, SharedString::from(tr("commonIssues")), filter.issues),
      (Kind::Pulls, SharedString::from(tr("inboxPullRequests")), filter.pulls),
    ];
    let set_kind = Self::filter_setter(cx, |filter, kind| match kind {
      Kind::Issues => filter.issues = !filter.issues,
      Kind::Pulls => filter.pulls = !filter.pulls,
    });
    let kind = menu_row("inbox-filter-type", "icons/git-pull-request.svg", tr("viewType"), ticked(&kinds), kinds, &palette, set_kind);

    // Projects are only worth choosing between when the list holds several. A chosen one stays listed after its last item has
    // left the list, so that it can still be unticked.
    let names: BTreeSet<String> = self.entries.iter().map(|entry| entry.source.project.name()).chain(filter.projects.iter().cloned()).collect();
    let projects = (names.len() > 1 || !filter.projects.is_empty()).then(|| {
      let choices: Vec<_> = names
        .into_iter()
        .map(|name| {
          let chosen = filter.projects.contains(&name);
          (name.clone(), SharedString::from(name), chosen)
        })
        .collect();
      // Unlike the other rows, no tick at all lists every project.
      let value = match filter.projects.is_empty() {
        true => tr("commonAllProjects").into(),
        false => SharedString::from(filter.projects.join(", ")),
      };
      let set_project = Self::filter_setter(cx, |filter, name: String| filter.toggle_project(&name));
      menu_row("inbox-filter-projects", "icons/folder.svg", tr("commonProjects"), value, choices, &palette, set_project)
    });

    // The way back to the default, which has nothing to do while the filter is the default.
    let clear = Button::new("inbox-filter-clear")
      .ghost()
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/x.svg"))
      .label(tr("viewClearFilters"))
      .disabled(*filter == Filter::default())
      .on_click(cx.listener(|this, _, _, cx| this.choose(|filter| *filter = Filter::default(), cx)));

    let settings = rows(&palette).child(mine).child(updated).child(status).child(kind).children(projects);
    // As wide as the column beside the automation editor, and scrolls on its own in a short window.
    div()
      .id("inbox-filter-panel")
      .test_support()
      .w_80()
      .flex_none()
      .h_full()
      .overflow_y_scroll()
      .border_l_1()
      .border_color(palette.border)
      .child(v_flex().p_4().gap_2().child(settings).child(h_flex().justify_end().child(clear)))
  }
}
