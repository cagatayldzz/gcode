//! The left column of the inbox: the connected services, the search field with its menus, and one card for each item.

use super::{data::Entry, InboxEvent, InboxPage};
use crate::{
  chat::Chat,
  components::{avatar_look, soft_input},
  inbox_filter::{Filter, ItemState, Since},
  menu::MenuButton as _,
  strings::{tr, trf},
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader},
    h_flex,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Selectable as _, Sizable as _,
  },
  *,
};
use std::{collections::BTreeSet, sync::Arc};
use ws_hosting::Provider;

/// How many seconds ago a service's date was; `None` when it cannot be read.
pub(super) fn age_of(date: &str, now: i64) -> Option<u64> {
  let then: jiff::Timestamp = date.parse().ok()?;
  u64::try_from(now - then.as_second()).ok()
}

/// A service's date as how long ago it was; empty when it cannot be read.
pub(super) fn ago(date: &str) -> String {
  let Some(seconds) = age_of(date, jiff::Timestamp::now().as_second()) else { return String::new() };
  match seconds / 60 {
    0 => tr("commonJustNow").to_string(),
    minutes @ 1..60 => trf("commonMinutesAgo", &[&minutes]),
    minutes @ 60..1440 => trf("commonHoursAgo", &[&(minutes / 60)]),
    minutes => trf("helpersDaysAgo", &[&(minutes / 1440)]),
  }
}

/// The icon of an item's kind and state, in the state's color.
pub(super) fn state_mark(entry: &Entry, cx: &App) -> (Icon, Hsla) {
  let theme = cx.theme();
  let state = ItemState::of(&entry.issue);
  let color = match state {
    ItemState::Open => theme.success,
    ItemState::Draft => theme.muted_foreground,
    ItemState::Closed => theme.danger,
    ItemState::Merged => colors(cx).renamed,
  };
  let path = match (&entry.issue.pull, state) {
    (None, ItemState::Open) => "icons/circle-dot.svg",
    (None, _) => "icons/circle-check.svg",
    (Some(_), ItemState::Draft) => "icons/git-pull-request-draft.svg",
    (Some(_), ItemState::Closed) => "icons/git-pull-request-closed.svg",
    (Some(_), ItemState::Merged) => "icons/git-merge.svg",
    (Some(_), ItemState::Open) => "icons/git-pull-request.svg",
  };
  (Icon::empty().path(path).size_3p5().text_color(color), color)
}

/// A label as a small chip, with the dot in the color the repository gives it.
pub(super) fn label_chip(name: &str, entry: &Entry, cx: &App) -> Div {
  let palette = colors(cx);
  let color = entry.colors.get(name).and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok());
  h_flex()
    .max_w_24()
    .gap_1()
    .px_1p5()
    .items_center()
    .rounded_md()
    .bg(crate::theme::raised(palette.surface_alt, cx))
    .text_size(FONT_SIZE_SM)
    .text_color(palette.text_secondary)
    // The color is the repository's own data, not a color of the app.
    .children(color.map(|color| div().flex_none().size_1p5().rounded_full().bg(rgb(color))))
    .child(div().min_w_0().truncate().child(name.to_string()))
}

// The drawing of the left column.
impl InboxPage {
  /// The whole left column.
  pub(super) fn render_list(&mut self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let visible = Arc::new(self.visible(cx));
    let loading = self._load.is_some();
    let empty = visible.is_empty().then(|| {
      let words = match (loading, self.settings.read(cx).accounts.items.is_empty()) {
        (true, _) => tr("commonLoading"),
        (false, true) => tr("inboxConnectAccount"),
        (false, false) => tr("inboxNothing"),
      };
      Empty::new().flex_1().child(EmptyHeader::new().description(EmptyDescription::new().child(words)))
    });
    // Collected before the parts that need the context to themselves.
    let danger = cx.theme().danger;
    let failures: Vec<Div> =
      self.failures.iter().map(|failure| div().px_3().py_1().text_size(FONT_SIZE_SM).text_color(danger).child(failure.clone())).collect();
    v_flex()
      .size_full()
      .min_h_0()
      .border_r_1()
      .border_color(palette.border)
      .child(self.render_connections(cx))
      .child(self.render_search(loading, cx))
      .children(failures)
      .children(empty)
      .when(!visible.is_empty(), |column| {
        let count = visible.len();
        let cards = uniform_list(
          "inbox-list",
          count,
          cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            // Looked up once for all the cards of this frame.
            let linked = this.linked(cx);
            let shown = range.filter_map(|at| visible.get(at));
            shown.map(|entry| this.render_card(entry, linked.get(&entry.issue.url).cloned(), cx)).collect::<Vec<_>>()
          }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        // The bar lies over the list, which keeps its full width.
        column.child(
          div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(cards)
            .child(div().id("inbox-list-scrollbar").absolute().inset_0().vertical_scrollbar(&self.scroll)),
        )
      })
  }

  /// A button for each connected service, which narrows the list to it, and the menu that leads to connecting one.
  fn render_connections(&self, cx: &mut Context<Self>) -> Div {
    let accounts = &self.settings.read(cx).accounts.items;
    let connected: Vec<Provider> = [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps]
      .into_iter()
      .filter(|provider| accounts.iter().any(|account| account.provider == *provider))
      .collect();
    let chips = connected.clone().into_iter().map(|provider| {
      Button::new(SharedString::from(format!("inbox-service-{}", provider.label())))
        .ghost()
        .small()
        .cursor_pointer()
        .selected(self.provider == Some(provider))
        .icon(Icon::empty().path(crate::connections::provider_icon(provider)))
        .label(provider.label())
        .on_click(cx.listener(move |this, _, _, cx| {
          this.provider = (this.provider != Some(provider)).then_some(provider);
          cx.notify();
        }))
    });
    let page = cx.entity().downgrade();
    let add = Button::new("inbox-add-connection")
      .ghost()
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/plus.svg"))
      .label(tr("inboxAddConnection"))
      .native_dropdown_menu(move |menu, _, _| {
        let connected = connected.clone();
        [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps].into_iter().fold(menu.label(tr("settingsNameConnections")), |menu, provider| {
          let key = if connected.contains(&provider) { "inboxManageService" } else { "inboxConnectService" };
          let page = page.clone();
          menu.item(
            PopupMenuItem::new(trf(key, &[&provider.label()])).icon(Icon::empty().path(crate::connections::provider_icon(provider))).on_click(
              move |_, _, cx| {
                let _ = page.update(cx, |_, cx| cx.emit(InboxEvent::Accounts));
              },
            ),
          )
        })
      });
    h_flex().flex_none().flex_wrap().p_2().gap_1().border_b_1().border_color(colors(cx).border).children(chips).child(add)
  }

  /// The search field, the filter menu, the button that marks all as read and the one that asks again.
  fn render_search(&self, loading: bool, cx: &mut Context<Self>) -> Div {
    let filtered = self.filter != Filter::default();
    let button = |id: &'static str, icon: &'static str, tooltip: &'static str| {
      Button::new(id).ghost().small().cursor_pointer().icon(Icon::empty().path(icon)).tooltip(tooltip).accessibility_label(tooltip)
    };
    let refresh = match loading {
      true => div().px_2().child(Spinner::new().small()).into_any_element(),
      false => button("inbox-refresh", "icons/refresh-cw.svg", tr("commonRefresh"))
        .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx)))
        .into_any_element(),
    };
    h_flex()
      .flex_none()
      .px_2()
      .py_1()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(colors(cx).border)
      .child(div().flex_1().min_w_0().child(soft_input(&self.search, cx)))
      .child(self.filter_menu(button("inbox-filter-menu", "icons/list-filter.svg", tr("commonFilter")).selected(filtered), cx))
      .child(button("inbox-mark-read", "icons/check-check.svg", tr("inboxMarkRead")).on_click(cx.listener(|this, _, _, cx| this.mark_all(cx))))
      .child(refresh)
  }

  /// Asks the window for the projects again, which lists them anew.
  fn ask_again(&mut self, cx: &mut Context<Self>) {
    cx.emit(InboxEvent::Refresh);
  }

  /// Changes the filter. Closed items are only asked of the service once they are listed, so that may take a new request.
  fn choose(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
    let closed = self.filter.wants_closed();
    change(&mut self.filter);
    if !closed && self.filter.wants_closed() {
      self.ask_again(cx);
    }
    cx.notify();
  }

  /// The menu of the filter button.
  fn filter_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement {
    let page = cx.entity().downgrade();
    let filter = self.filter.clone();
    let projects: BTreeSet<String> = self.entries.iter().map(|entry| entry.source.project.name()).collect();
    button.native_dropdown_menu(move |menu, _, _| {
      let item = |words: SharedString, chosen: bool, change: Arc<dyn Fn(&mut Filter)>| {
        let page = page.clone();
        PopupMenuItem::new(words).checked(chosen).on_click(move |_, _, cx| {
          let _ = page.update(cx, |this, cx| this.choose(|filter| change(filter), cx));
        })
      };
      let mut menu = menu.label(tr("inboxFilter")).item(item(
        tr("viewAssignedToMe").into(),
        filter.assigned_to_me,
        Arc::new(|filter| filter.assigned_to_me = !filter.assigned_to_me),
      ));
      menu = menu.separator().label(tr("toolUpdateCardUpdated"));
      for (since, words) in [
        (Since::Any, tr("inboxAnyTime")),
        (Since::Day, tr("navigatorSessionsToday")),
        (Since::Week, tr("navLast7Days")),
        (Since::Month, tr("filterLast30Days")),
      ] {
        menu = menu.item(item(words.into(), filter.since == since, Arc::new(move |filter| filter.since = since)));
      }
      menu = menu.separator().label(tr("commonStatus"));
      for (state, words) in [
        (ItemState::Open, tr("commonOpen")),
        (ItemState::Draft, tr("viewDraft")),
        (ItemState::Closed, tr("viewClosed")),
        (ItemState::Merged, tr("viewMerged")),
      ] {
        menu = menu.item(item(words.into(), filter.states.contains(&state), Arc::new(move |filter| filter.toggle_state(state))));
      }
      menu = menu
        .separator()
        .label(tr("viewType"))
        .item(item(tr("commonIssues").into(), filter.issues, Arc::new(|filter| filter.issues = !filter.issues)))
        .item(item(tr("inboxPullRequests").into(), filter.pulls, Arc::new(|filter| filter.pulls = !filter.pulls)));
      if projects.len() > 1 {
        menu = menu.separator().label(tr("commonProjects"));
        for project in &projects {
          let name = project.clone();
          menu = menu.item(item(project.clone().into(), filter.projects.contains(project), Arc::new(move |filter| filter.toggle_project(&name))));
        }
      }
      menu.separator().item(item(tr("viewClearFilters").into(), false, Arc::new(|filter| *filter = Filter::default())))
    })
  }

  /// One item of the list.
  fn render_card(&self, entry: &Arc<Entry>, linked: Option<Entity<Chat>>, cx: &mut Context<Self>) -> Stateful<Div> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let issue = &entry.issue;
    let chosen = self.selected.as_ref().is_some_and(|selected| selected.key == entry.key);
    let unread = issue.open && self.read.unread(&entry.key, &issue.updated);
    let kind = if issue.pull.is_some() { "inboxPullRequestNumber" } else { "inboxIssueNumber" };
    let look = avatar_look(&entry.source.project, false, cx);
    let avatar = div()
      .flex_none()
      .size_4()
      .flex()
      .items_center()
      .justify_center()
      .rounded_sm()
      .text_color(look.text)
      .when_some(look.fill, |mark, fill| mark.bg(fill))
      .child(match look.icon {
        Some(icon) => Icon::empty().path(icon).size_3p5().into_any_element(),
        None => div().text_size(FONT_SIZE_SM).child(look.letter).into_any_element(),
      });
    // The way to its conversation, without choosing the item first.
    let session = linked.map(|chat| {
      Button::new("inbox-card-session")
        .ghost()
        .xsmall()
        .flex_none()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/bot.svg"))
        .tooltip(tr("inboxShowSession"))
        .on_click(cx.listener(move |_, _, _, cx| {
          // The card under the button would choose the item as well.
          cx.stop_propagation();
          cx.emit(InboxEvent::Open(chat.clone()));
        }))
    });
    let hover = palette.hover;
    let entry_for_click = entry.clone();
    div().id(SharedString::from(entry.key.clone())).w_full().px_2().py_0p5().child(
      v_flex()
        .id("inbox-card")
        .w_full()
        .p_2()
        .gap_1()
        .rounded_md()
        .cursor_pointer()
        .when(chosen, |card| card.bg(palette.explorer_selected))
        .when(!chosen, |card| card.hover(move |card| card.bg(hover)))
        .on_click(cx.listener(move |this, _, window, cx| this.select(entry_for_click.clone(), window, cx)))
        .child(
          h_flex()
            .gap_1p5()
            .items_center()
            .text_size(FONT_SIZE_SM)
            .text_color(muted)
            .child(Icon::empty().path(crate::connections::provider_icon(entry.source.provider())).size_3p5())
            .child(state_mark(entry, cx).0)
            .child(trf(kind, &[&issue.number]))
            .child(div().flex_1())
            .when(issue.comments > 0, |row| {
              row.child(
                h_flex().gap_1().items_center().child(Icon::empty().path("icons/message-square.svg").size_3()).child(issue.comments.to_string()),
              )
            })
            .child(ago(&issue.updated))
            .when(unread, |row| row.child(div().flex_none().size_2().rounded_full().bg(cx.theme().primary))),
        )
        .child(div().w_full().truncate().text_size(FONT_SIZE).font_weight(FontWeight::SEMIBOLD).child(issue.title.clone()))
        .child(
          h_flex()
            .h_5()
            .gap_1p5()
            .items_center()
            .child(avatar)
            .child(div().flex_1().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(entry.source.name.clone()))
            .children(issue.labels.iter().take(2).map(|label| label_chip(label, entry, cx)))
            .children(session),
        ),
    )
  }
}
