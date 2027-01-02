//! The filters of the inbox, over its table: the tabs of states at the left and, at the right, the search field with a funnel
//! at its end, whose panel is the one the thread column has.

use super::InboxPage;
use crate::{
  components::soft_input,
  filter_panel::{filter_choice, filter_heading, filter_popover},
  inbox_filter::{Filter, ItemState, Since},
  strings::tr,
  theme::colors,
};
use gpui_kit::component::{h_flex, ActiveTheme as _, Icon};
use gpui_kit::*;
use std::collections::BTreeSet;

/// The states the status group lists, in its order, each with its words, the id of its row and its icon.
const STATES: [(ItemState, &str, &str, &str); 4] = [
  (ItemState::Open, "commonOpen", "inbox-filter-status-open", "icons/circle-dot.svg"),
  (ItemState::Draft, "viewDraft", "inbox-filter-status-draft", "icons/git-pull-request-draft.svg"),
  (ItemState::Closed, "viewClosed", "inbox-filter-status-closed", "icons/circle-check.svg"),
  (ItemState::Merged, "viewMerged", "inbox-filter-status-merged", "icons/git-merge.svg"),
];

/// The ages the updated group offers, with the words, the id and the icon of each row.
const AGES: [(Since, &str, &str, &str); 4] = [
  (Since::Any, "inboxAnyTime", "inbox-filter-updated-any", "icons/infinity.svg"),
  (Since::Day, "navigatorSessionsToday", "inbox-filter-updated-day", "icons/sun.svg"),
  (Since::Week, "navLast7Days", "inbox-filter-updated-week", "icons/calendar-days.svg"),
  (Since::Month, "filterLast30Days", "inbox-filter-updated-month", "icons/calendar.svg"),
];

/// The tabs over the table, each with the states it lists.
const TABS: [(&str, &[ItemState]); 3] = [
  ("commonOpen", &[ItemState::Open, ItemState::Draft]),
  ("viewClosed", &[ItemState::Closed, ItemState::Merged]),
  ("commonAll", &[ItemState::Open, ItemState::Draft, ItemState::Closed, ItemState::Merged]),
];

// The row of tabs and search over the table, and the panel behind its funnel.
impl InboxPage {
  /// The tabs, and the search field with the funnel.
  pub(super) fn render_filter_bar(&self, cx: &mut Context<Self>) -> Div {
    let search = soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg").size_4()).suffix(self.render_funnel(cx));
    h_flex().gap_3().items_center().child(div().flex_1().min_w_0().child(self.render_tabs(cx))).child(div().w_64().flex_none().child(search))
  }

  /// The tabs that list open items, finished ones or both. A pick of states no tab stands for, made in the status group,
  /// leaves every tab unmarked.
  fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

  /// The funnel and its panel. The funnel is tinted while the choices differ from the ones the page opens with.
  fn render_funnel(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let page = cx.entity();
    let rows = move |cx: &mut App| page.update(cx, |this, cx| this.filter_rows(cx));
    filter_popover("inbox-filter-popover", "inbox-filter", "inbox-filter-menu", self.narrowed(), rows, cx)
  }

  /// Whether a choice of the panel differs from the default.
  fn narrowed(&self) -> bool {
    self.filter != Filter::default() || self.provider.is_some()
  }

  /// One row of the panel, which changes the page when it is pressed.
  fn filter_row(
    id: impl Into<SharedString>,
    icon: Icon,
    words: impl Into<SharedString>,
    chosen: bool,
    press: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let page = cx.entity().downgrade();
    let press = move |cx: &mut App| {
      let _ = page.update(cx, |this, cx| press(this, cx));
    };
    filter_choice(id, icon, words, chosen, press, cx)
  }

  /// With several connected services, a row for all of them and one for each; with fewer there is nothing to choose.
  fn service_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let connected = self.connected(cx);
    if connected.len() < 2 {
      return Vec::new();
    }
    let muted = cx.theme().muted_foreground;
    let all = std::iter::once((None, SharedString::from(tr("commonAll")), "icons/inbox.svg"));
    let each =
      connected.into_iter().map(|provider| (Some(provider), SharedString::from(provider.label()), crate::connections::provider_icon(provider)));
    let mut rows = vec![filter_heading(tr("filterProvider"), cx)];
    for (provider, words, icon) in all.chain(each) {
      let id = format!("inbox-filter-service-{words}");
      let pick = move |this: &mut Self, cx: &mut Context<Self>| {
        this.provider = provider;
        this.first_page();
        cx.notify();
      };
      rows.push(Self::filter_row(id, Icon::empty().path(icon).text_color(muted), words, self.provider == provider, pick, cx));
    }
    rows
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
    let muted = cx.theme().muted_foreground;
    let folder = move || Icon::empty().path("icons/folder.svg").text_color(muted);
    // Unlike the other groups, no project ticked lists every one, so the first row stands for that.
    let every = Self::filter_row(
      "inbox-filter-projects-all",
      folder(),
      tr("commonAllProjects"),
      chosen.is_empty(),
      |this, cx| this.choose(|filter| filter.projects.clear(), cx),
      cx,
    );
    let mut rows = vec![filter_heading(tr("commonProjects"), cx), every];
    for name in names {
      let ticked = self.filter.projects.contains(&name);
      let id = format!("inbox-filter-project-{name}");
      let words = SharedString::from(name.clone());
      let toggle = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.toggle_project(&name), cx);
      rows.push(Self::filter_row(id, folder(), words, ticked, toggle, cx));
    }
    rows
  }

  /// The rows of the panel, group by group, with the way back to the default at the end.
  fn filter_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let muted = cx.theme().muted_foreground;
    // An icon that says nothing by its color is quiet, like the headings.
    let plain = move |path: &'static str| Icon::empty().path(path).text_color(muted);
    let mut rows = vec![Self::filter_row(
      "inbox-filter-mine",
      plain("icons/user.svg"),
      tr("viewAssignedToMe"),
      self.filter.assigned_to_me,
      |this, cx| this.choose(|filter| filter.assigned_to_me = !filter.assigned_to_me, cx),
      cx,
    )];
    rows.extend(self.service_rows(cx));
    rows.push(filter_heading(tr("commonStatus"), cx));
    // Each state carries the color its items have in the table.
    let theme = cx.theme();
    let tints = [theme.success, muted, theme.danger, colors(cx).renamed];
    for ((state, words, id, icon), tint) in STATES.into_iter().zip(tints) {
      let chosen = self.filter.states.contains(&state);
      let toggle = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.toggle_state(state), cx);
      rows.push(Self::filter_row(id, Icon::empty().path(icon).text_color(tint), tr(words), chosen, toggle, cx));
    }
    rows.push(filter_heading(tr("toolUpdateCardUpdated"), cx));
    for (since, words, id, icon) in AGES {
      let chosen = self.filter.since == since;
      let pick = move |this: &mut Self, cx: &mut Context<Self>| this.choose(|filter| filter.since = since, cx);
      rows.push(Self::filter_row(id, plain(icon), tr(words), chosen, pick, cx));
    }
    rows.push(filter_heading(tr("viewType"), cx));
    rows.push(Self::filter_row(
      "inbox-filter-type-issues",
      plain("icons/circle-dot.svg"),
      tr("commonIssues"),
      self.filter.issues,
      |this, cx| this.choose(|filter| filter.issues = !filter.issues, cx),
      cx,
    ));
    rows.push(Self::filter_row(
      "inbox-filter-type-pulls",
      plain("icons/git-pull-request.svg"),
      tr("inboxPullRequests"),
      self.filter.pulls,
      |this, cx| this.choose(|filter| filter.pulls = !filter.pulls, cx),
      cx,
    ));
    rows.extend(self.project_rows(cx));
    // Only offered while there is something to take back.
    if self.narrowed() {
      rows.push(gpui_kit::component::separator::Separator::horizontal().my_1().into_any_element());
      let clear = |this: &mut Self, cx: &mut Context<Self>| {
        this.provider = None;
        this.choose(|filter| *filter = Filter::default(), cx);
      };
      rows.push(Self::filter_row("inbox-filter-clear", plain("icons/x.svg"), tr("viewClearFilters"), false, clear, cx));
    }
    rows
  }
}
