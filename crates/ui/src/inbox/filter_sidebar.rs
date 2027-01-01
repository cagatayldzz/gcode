//! The filters of the inbox, in a menu column at the left of its table: the search field, then a group of rows for each filter,
//! so that every choice is on screen and one click away.

use super::InboxPage;
use crate::{
  components::{section_heading, soft_input, KeyboardStop as _},
  inbox_filter::{Filter, ItemState, Since},
  strings::tr,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::component::{
  button::{Button, ButtonVariants as _},
  h_flex,
  label::Label,
  v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeSet;

/// The states the status group lists, in its order, each with its words, the id of its row and its icon.
const STATES: [(ItemState, &str, &str, &str); 4] = [
  (ItemState::Open, "commonOpen", "inbox-filter-status-open", "icons/circle-dot.svg"),
  (ItemState::Draft, "viewDraft", "inbox-filter-status-draft", "icons/git-pull-request-draft.svg"),
  (ItemState::Closed, "viewClosed", "inbox-filter-status-closed", "icons/circle-check.svg"),
  (ItemState::Merged, "viewMerged", "inbox-filter-status-merged", "icons/git-merge.svg"),
];

/// The ages the updated group offers, with the words and the id of each row.
const AGES: [(Since, &str, &str); 4] = [
  (Since::Any, "inboxAnyTime", "inbox-filter-updated-any"),
  (Since::Day, "navigatorSessionsToday", "inbox-filter-updated-day"),
  (Since::Week, "navLast7Days", "inbox-filter-updated-week"),
  (Since::Month, "filterLast30Days", "inbox-filter-updated-month"),
];

/// The tabs over the table, each with the states it lists.
const TABS: [(&str, &[ItemState]); 3] = [
  ("commonOpen", &[ItemState::Open, ItemState::Draft]),
  ("viewClosed", &[ItemState::Closed, ItemState::Merged]),
  ("commonAll", &[ItemState::Open, ItemState::Draft, ItemState::Closed, ItemState::Merged]),
];

// The tabs over the table and the menu column beside it.
impl InboxPage {
  /// The tabs that list open items, finished ones or both. A pick of states no tab stands for, made in the status group,
  /// leaves every tab unmarked.
  pub(super) fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
    use gpui_kit::component::tab::{Tab, TabBar};
    let states = &self.filter.states;
    let selected = TABS.iter().position(|(_, listed)| listed.len() == states.len() && listed.iter().all(|state| states.contains(state)));
    TabBar::new("inbox-states")
      .underline()
      .selected_index(selected.unwrap_or(TABS.len()))
      .on_click(cx.listener(|this, at: &usize, _, cx| {
        if let Some((_, states)) = TABS.get(*at) {
          this.choose(|filter| filter.states = states.to_vec(), cx);
        }
      }))
      .children(TABS.map(|(words, _)| Tab::new().cursor_pointer().label(tr(words))))
  }

  /// One row of the column: its icon, its name, how many items it would list when that is said, and a tick while it is chosen.
  fn filter_row(
    id: impl Into<SharedString>,
    icon: &'static str,
    words: impl Into<SharedString>,
    count: Option<usize>,
    chosen: bool,
    press: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let words: SharedString = words.into();
    h_flex()
      .id(id.into())
      .test_support()
      .keyboard_row(cx)
      .aria_label(words.clone())
      .h_8()
      .mx_1p5()
      .px_1p5()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(chosen, |row| row.bg(palette.selected))
      .hover(move |row| row.bg(if chosen { palette.selected_hover } else { palette.hover }))
      .child(Icon::empty().path(icon).size_3p5().flex_none().text_color(muted))
      .child(Label::new(words).flex_1().min_w_0().truncate())
      .children(count.map(|count| Label::new(count.to_string()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
      // The tick's room is kept while it is absent, so that the counts of a group stay in one line.
      .child(div().size_3p5().flex_none().when(chosen, |mark| mark.child(Icon::new(IconName::Check).size_3p5())))
      .on_click(cx.listener(move |this, _, _, cx| press(this, cx)))
      .into_any_element()
  }

  /// Whose items are listed: everyone's, which says how many there are, or the user's own.
  fn scope_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let total = self.count_for_everyone(cx);
    let mine = self.filter.assigned_to_me;
    let everyone = Self::filter_row(
      "inbox-filter-everyone",
      "icons/inbox.svg",
      tr("commonAll"),
      Some(total),
      !mine,
      |this, cx| this.choose(|filter| filter.assigned_to_me = false, cx),
      cx,
    );
    let own = Self::filter_row(
      "inbox-filter-mine",
      "icons/user.svg",
      tr("viewAssignedToMe"),
      None,
      mine,
      |this, cx| this.choose(|filter| filter.assigned_to_me = true, cx),
      cx,
    );
    vec![everyone, own]
  }

  /// With several connected services, a row for all of them and one for each; with fewer there is nothing to choose.
  fn service_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let connected = self.connected(cx);
    if connected.len() < 2 {
      return Vec::new();
    }
    let all = std::iter::once((None, SharedString::from(tr("commonAll")), "icons/inbox.svg"));
    let each =
      connected.into_iter().map(|provider| (Some(provider), SharedString::from(provider.label()), crate::connections::provider_icon(provider)));
    all
      .chain(each)
      .map(|(provider, words, icon)| {
        let id = format!("inbox-filter-service-{words}");
        let pick = move |this: &mut Self, cx: &mut Context<Self>| {
          this.provider = provider;
          this.first_page();
          cx.notify();
        };
        Self::filter_row(id, icon, words, None, self.provider == provider, pick, cx)
      })
      .collect()
  }

  /// A row for every project and one for each. States, types and projects add up, so a second press takes a choice out again.
  fn project_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    // Projects are only worth choosing between when the list holds several. A chosen one stays listed after its last item has
    // left the list, so that it can still be unticked.
    let chosen = &self.filter.projects;
    let names: BTreeSet<String> = self.entries.iter().map(|entry| entry.source.project.name()).chain(chosen.iter().cloned()).collect();
    if names.len() < 2 && chosen.is_empty() {
      return Vec::new();
    }
    // Unlike the other groups, no project ticked lists every one, so the first row stands for that.
    let every = Self::filter_row(
      "inbox-filter-projects-all",
      "icons/folder.svg",
      tr("commonAllProjects"),
      None,
      chosen.is_empty(),
      |this, cx| this.choose(|filter| filter.projects.clear(), cx),
      cx,
    );
    let mut rows = vec![every];
    for name in names {
      let ticked = self.filter.projects.contains(&name);
      let id = format!("inbox-filter-project-{name}");
      let words = SharedString::from(name.clone());
      let toggle = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.toggle_project(&name), cx);
      rows.push(Self::filter_row(id, "icons/folder.svg", words, None, ticked, toggle, cx));
    }
    rows
  }

  /// The column at the left of the table, as wide as the window's other left columns. Its rows scroll on their own.
  pub(super) fn render_filter_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let width = crate::settings::sidebar_width(&self.settings, cx);
    let search = soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg").size_4());

    let scope = self.scope_rows(cx);
    let services = self.service_rows(cx);
    let ages: Vec<AnyElement> = AGES
      .into_iter()
      .map(|(since, words, id)| {
        let chosen = self.filter.since == since;
        let pick = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.since = since, cx);
        Self::filter_row(id, "icons/calendar.svg", tr(words), None, chosen, pick, cx)
      })
      .collect();
    let states: Vec<AnyElement> = STATES
      .into_iter()
      .map(|(state, words, id, icon)| {
        let chosen = self.filter.states.contains(&state);
        let toggle = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.toggle_state(state), cx);
        Self::filter_row(id, icon, tr(words), None, chosen, toggle, cx)
      })
      .collect();
    let issues = Self::filter_row(
      "inbox-filter-type-issues",
      "icons/circle-dot.svg",
      tr("commonIssues"),
      None,
      self.filter.issues,
      |this, cx| this.choose(|filter| filter.issues = !filter.issues, cx),
      cx,
    );
    let pulls = Self::filter_row(
      "inbox-filter-type-pulls",
      "icons/git-pull-request.svg",
      tr("inboxPullRequests"),
      None,
      self.filter.pulls,
      |this, cx| this.choose(|filter| filter.pulls = !filter.pulls, cx),
      cx,
    );
    let projects = self.project_rows(cx);

    // A group without rows has no heading either.
    let group = |title: &'static str, rows: Vec<AnyElement>| {
      (!rows.is_empty()).then(|| v_flex().gap_0p5().child(section_heading(tr(title), None, &palette)).children(rows))
    };
    let groups = v_flex()
      .id("inbox-filter-list")
      .flex_1()
      .min_h_0()
      .overflow_y_scroll()
      .pb_3()
      .children(group("inboxColumnAssignee", scope))
      .children(group("filterProvider", services))
      .children(group("toolUpdateCardUpdated", ages))
      .children(group("commonStatus", states))
      .children(group("viewType", vec![issues, pulls]))
      .children(group("commonProjects", projects));

    // The way back to the default, which has nothing to do while every filter is at it.
    let clear = Button::new("inbox-filter-clear")
      .ghost()
      .small()
      .w_full()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/x.svg"))
      .label(tr("viewClearFilters"))
      .disabled(self.filter == Filter::default() && self.provider.is_none())
      .on_click(cx.listener(|this, _, _, cx| {
        this.provider = None;
        this.choose(|filter| *filter = Filter::default(), cx);
      }));

    v_flex()
      .id("inbox-filter-sidebar")
      .test_support()
      .w(width)
      .flex_none()
      .h_full()
      .min_h_0()
      .border_r_1()
      .border_color(palette.border)
      .child(div().flex_none().p_3().pb_0().child(search))
      .child(groups)
      .child(div().flex_none().p_2().border_t_1().border_color(palette.border).child(clear))
  }
}
