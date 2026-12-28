//! The left column of the inbox: the search field with its filter, the connected services, and one card for each item.

use super::{data::Entry, InboxEvent, InboxPage, PAGE};
use crate::{
  chat::Chat,
  components::avatar_look,
  inbox_filter::{Filter, ItemState, Since},
  menu::{Menu, MenuButton as _, MenuOnRightClick as _},
  strings::{tr, trf},
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader},
    h_flex,
    input::Input,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    tab::{Tab, TabBar},
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{
  collections::{BTreeSet, HashMap},
  rc::Rc,
  sync::Arc,
};
use ws_hosting::Provider;

/// The services an account can be connected to, in the order the page lists them.
const PROVIDERS: [Provider; 3] = [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps];

/// A square button of the column's head, with its name as the tooltip.
fn header_button(id: &'static str, icon: &'static str, tooltip: &'static str) -> Button {
  Button::new(id).ghost().small().cursor_pointer().icon(Icon::empty().path(icon)).tooltip(tooltip).accessibility_label(tooltip)
}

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
pub(super) fn label_chip(name: &str, entry: &Entry, cx: &App) -> Tag {
  let palette = colors(cx);
  let color = entry.colors.get(name).and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok());
  Tag::custom(crate::theme::raised(palette.surface_alt, cx), palette.text_secondary, transparent_black())
    .small()
    .max_w_24()
    .gap_1()
    .text_size(FONT_SIZE_SM)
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
      // No border on the right: the split's handle draws the line to the item, and a second one would double it.
      // It stands where the thread column does, so it has that column's fill rather than the lighter one of the content.
      .bg(crate::theme::surface(palette.rail, cx))
      .child(self.render_header(loading, cx))
      .children(failures)
      .children(empty)
      .when(!visible.is_empty(), |column| {
        // One row after the last card holds the button, while items are left without a card.
        let cards_shown = visible.len().min(self.shown);
        let left = visible.len() - cards_shown;
        let count = cards_shown + usize::from(left > 0);
        let cards = uniform_list(
          "inbox-list",
          count,
          cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            // Looked up once for all the cards of this frame.
            let linked = this.linked(cx);
            // What a right click on a picked card starts: every picked item that still has work to start.
            let picked: Rc<Vec<Arc<Entry>>> =
              Rc::new(visible.iter().filter(|entry| this.picked.contains(&entry.key) && startable(entry, &linked)).cloned().collect());
            let rows = range.map(|at| match visible.get(at).filter(|_| at < cards_shown) {
              Some(entry) => this.render_card(entry, &linked, &picked, cx),
              None => this.render_more(left.min(PAGE), cx),
            });
            rows.collect::<Vec<_>>()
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

  /// The head of the column: the search field with the filter at its end, and under it the services and what acts on the list.
  fn render_header(&self, loading: bool, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    // The funnel is tinted while a choice leaves items out, as that of the thread column is.
    let tint = if self.filter != Filter::default() { cx.theme().primary } else { muted };
    let funnel = Button::new("inbox-filter-menu")
      .ghost()
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/funnel.svg").text_color(tint))
      .tooltip(tr("commonFilter"))
      .accessibility_label(tr("commonFilter"));
    let refresh = match loading {
      true => div().px_2().child(Spinner::new().small()).into_any_element(),
      false => header_button("inbox-refresh", "icons/refresh-cw.svg", tr("commonRefresh"))
        .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx)))
        .into_any_element(),
    };
    // Laid out like the search row of the thread column: a bare field across the column with a line under it.
    let search = h_flex()
      .flex_none()
      .h_10()
      .px_3()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(colors(cx).border)
      .child(Icon::new(IconName::Search).size_3p5().flex_none().text_color(muted))
      .child(div().flex_1().min_w_0().child(Input::new(&self.search).appearance(false)))
      .child(self.filter_menu(funnel, cx));
    let actions = h_flex()
      .p_2()
      .gap_1()
      .items_center()
      .child(self.render_services(cx))
      .child(div().flex_1())
      .child(header_button("inbox-mark-read", "icons/check-check.svg", tr("inboxMarkRead")).on_click(cx.listener(|this, _, _, cx| this.mark_all(cx))))
      .child(refresh)
      .child(self.add_connection(cx));
    v_flex().flex_none().border_b_1().border_color(colors(cx).border).child(search).child(actions)
  }

  /// The connected services that the page knows, in their fixed order.
  fn connected(&self, cx: &App) -> Vec<Provider> {
    let accounts = &self.settings.read(cx).accounts.items;
    PROVIDERS.into_iter().filter(|provider| accounts.iter().any(|account| account.provider == *provider)).collect()
  }

  /// With several services, a switch that narrows the list to one of them; with a single one, its name, as there is nothing to
  /// choose; with none, nothing.
  fn render_services(&self, cx: &mut Context<Self>) -> AnyElement {
    let connected = self.connected(cx);
    match connected.as_slice() {
      [] => div().into_any_element(),
      [only] => h_flex()
        .px_1()
        .gap_1p5()
        .items_center()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::empty().path(crate::connections::provider_icon(*only)).size_3p5())
        .child(only.label())
        .into_any_element(),
      _ => {
        // The first tab lists every service; the others follow the order of `connected`.
        let selected = self.provider.and_then(|chosen| connected.iter().position(|provider| *provider == chosen)).map_or(0, |at| at + 1);
        let tabs = connected.iter().map(|provider| {
          Tab::new().cursor_pointer().icon(Icon::empty().path(crate::connections::provider_icon(*provider))).aria_label(provider.label())
        });
        let all = Tab::new().cursor_pointer().label(tr("commonAll"));
        let tabs: Vec<Tab> = std::iter::once(all).chain(tabs).collect();
        TabBar::new("inbox-services")
          .segmented()
          .small()
          .flex_none()
          .bg(crate::theme::raised(colors(cx).surface_alt, cx))
          .selected_index(selected)
          .on_click(cx.listener(move |this, index: &usize, _, cx| {
            this.provider = index.checked_sub(1).and_then(|at| connected.get(at).copied());
            this.first_page();
            cx.notify();
          }))
          .children(tabs)
          .into_any_element()
      }
    }
  }

  /// The button that leads to connecting a service. It says so in words while none is connected.
  fn add_connection(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let connected = self.connected(cx);
    let page = cx.entity().downgrade();
    let button = match connected.is_empty() {
      true => Button::new("inbox-add-connection")
        .ghost()
        .small()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/plus.svg"))
        .label(tr("inboxAddConnection")),
      false => header_button("inbox-add-connection", "icons/plus.svg", tr("inboxAddConnection")),
    };
    button.native_dropdown_menu(move |menu, _, _| {
      PROVIDERS.into_iter().fold(menu.label(tr("settingsNameConnections")), |menu, provider| {
        let key = if connected.contains(&provider) { "inboxManageService" } else { "inboxConnectService" };
        let page = page.clone();
        menu.item(PopupMenuItem::new(trf(key, &[&provider.label()])).icon(Icon::empty().path(crate::connections::provider_icon(provider))).on_click(
          move |_, _, cx| {
            let _ = page.update(cx, |_, cx| cx.emit(InboxEvent::Accounts));
          },
        ))
      })
    })
  }

  /// Asks the window for the projects again, which lists them anew.
  fn ask_again(&mut self, cx: &mut Context<Self>) {
    cx.emit(InboxEvent::Refresh);
  }

  /// Changes the filter. Closed items are only asked of the service once they are listed, so that may take a new request.
  fn choose(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
    let closed = self.filter.wants_closed();
    change(&mut self.filter);
    self.first_page();
    if !closed && self.filter.wants_closed() {
      self.ask_again(cx);
    }
    cx.notify();
  }

  /// The filter button with its choices. The system's menu closes at each choice, as that of the thread column does; several are
  /// made by opening it again.
  fn filter_menu(&self, button: Button, cx: &mut Context<Self>) -> impl IntoElement {
    let page = cx.entity().downgrade();
    button.native_dropdown_menu(move |menu, window, cx| {
      let Some(entity) = page.upgrade() else { return menu };
      // Copied out, since building the submenus needs the app mutably.
      let inbox = entity.read(cx);
      let filter = inbox.filter.clone();
      let projects: BTreeSet<String> = inbox.entries.iter().map(|entry| entry.source.project.name()).collect();
      filter_choices(menu, &filter, projects, page.clone(), window, cx)
    })
  }

  /// The row under the last card, whose button shows the next `next` items.
  fn render_more(&self, next: usize, cx: &mut Context<Self>) -> Stateful<Div> {
    let button = Button::new("inbox-more")
      .outline()
      .small()
      .w_full()
      .cursor_pointer()
      .label(trf("inboxLoadMore", &[&next]))
      .on_click(cx.listener(|this, _, _, cx| this.show_more(cx)));
    div().id("inbox-more-row").w_full().p_2().child(button)
  }

  /// One item of the list.
  fn render_card(
    &self,
    entry: &Arc<Entry>,
    linked: &HashMap<String, Entity<Chat>>,
    picked: &Rc<Vec<Arc<Entry>>>,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let issue = &entry.issue;
    // While items are picked, the highlight shows the pick rather than the item on the right.
    let is_picked = self.picked.contains(&entry.key);
    let chosen = match self.picked.is_empty() {
      true => self.selected.as_ref().is_some_and(|selected| selected.key == entry.key),
      false => is_picked,
    };
    // A right click on a picked card acts on all of them, on another one only on that one.
    let targets = match is_picked {
      true => picked.clone(),
      false => Rc::new(if startable(entry, linked) { vec![entry.clone()] } else { Vec::new() }),
    };
    let page = cx.entity().downgrade();
    let unread = issue.open && self.read.unread(&entry.key, &issue.updated);
    let kind = if issue.pull.is_some() { "inboxPullRequestNumber" } else { "inboxIssueNumber" };
    let look = avatar_look(&entry.source.project, false, cx);
    // The project is told by its letter or icon alone, in a box as on the cards of the thread list, with a line around it while
    // the card is chosen.
    let avatar = div()
      .flex_none()
      .size_4()
      .flex()
      .items_center()
      .justify_center()
      .rounded_md()
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .when(chosen, |mark| mark.border_1().border_color(palette.control_border))
      .text_color(look.text)
      .when_some(look.fill, |mark, fill| mark.bg(fill))
      .child(match look.icon {
        Some(icon) => Icon::empty().path(icon).size_3p5().into_any_element(),
        None => div().text_size(FONT_SIZE_SM).child(look.letter).into_any_element(),
      });
    // The way to its conversation, without choosing the item first.
    let session = linked.get(&entry.issue.url).cloned().map(|chat| {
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
    let card = v_flex()
      .id("inbox-card")
      .w_full()
      .p_2()
      .gap_1()
      .rounded_md()
      .cursor_pointer()
      .when(chosen, |card| card.bg(palette.explorer_selected))
      .when(!chosen, |card| card.hover(move |card| card.bg(hover)))
      .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.click_card(entry_for_click.clone(), event.modifiers(), window, cx)))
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
            row
              .child(h_flex().gap_1().items_center().child(Icon::empty().path("icons/message-square.svg").size_3()).child(issue.comments.to_string()))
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
          .child(div().flex_1())
          .children(issue.labels.iter().take(2).map(|label| label_chip(label, entry, cx)))
          .children(session),
      );
    let menu = move |menu: Menu, _: &mut Window, _: &mut App| {
      let words = match targets.len() {
        0 | 1 => tr("inboxStartConversation").to_string(),
        count => trf("inboxStartConversations", &[&count]),
      };
      let (page, targets) = (page.clone(), targets.clone());
      menu.item(PopupMenuItem::new(words).icon(Icon::empty().path("icons/bot.svg")).disabled(targets.is_empty()).on_click(move |_, _, cx| {
        let _ = page.update(cx, |this, cx| this.start_each(&targets, cx));
      }))
    };
    // No line parts the cards: the room around them does, and the wrapper keeps the fill of a card inset and rounded.
    div().id(SharedString::from(entry.key.clone())).w_full().px_2().py_0p5().child(card.native_context_menu(menu, cx))
  }
}

/// The rows of the filter menu: ticks for the choices that add up and for the age, of which one holds. Each kind of choice has a
/// submenu of its own, so that the menu stays short however many projects there are.
fn filter_choices(menu: Menu, filter: &Filter, projects: BTreeSet<String>, page: WeakEntity<InboxPage>, window: &mut Window, cx: &mut App) -> Menu {
  let row = |words: SharedString, chosen: bool, apply: Rc<dyn Fn(&mut Filter)>| {
    let page = page.clone();
    PopupMenuItem::new(words).checked(chosen).on_click(move |_, _, cx| {
      let _ = page.update(cx, |this, cx| this.choose(|filter| apply(filter), cx));
    })
  };
  let menu = menu
    .item(row(tr("viewAssignedToMe").into(), filter.assigned_to_me, Rc::new(|filter| filter.assigned_to_me = !filter.assigned_to_me)))
    .separator()
    .submenu(tr("toolUpdateCardUpdated"), window, cx, |menu, _, _| {
      [
        (Since::Any, tr("inboxAnyTime")),
        (Since::Day, tr("navigatorSessionsToday")),
        (Since::Week, tr("navLast7Days")),
        (Since::Month, tr("filterLast30Days")),
      ]
      .into_iter()
      .fold(menu, |menu, (since, words)| menu.item(row(words.into(), filter.since == since, Rc::new(move |filter| filter.since = since))))
    })
    .submenu(tr("commonStatus"), window, cx, |menu, _, _| {
      [
        (ItemState::Open, tr("commonOpen")),
        (ItemState::Draft, tr("viewDraft")),
        (ItemState::Closed, tr("viewClosed")),
        (ItemState::Merged, tr("viewMerged")),
      ]
      .into_iter()
      .fold(menu, |menu, (state, words)| {
        menu.item(row(words.into(), filter.states.contains(&state), Rc::new(move |filter| filter.toggle_state(state))))
      })
    })
    .submenu(tr("viewType"), window, cx, |menu, _, _| {
      menu.item(row(tr("commonIssues").into(), filter.issues, Rc::new(|filter| filter.issues = !filter.issues))).item(row(
        tr("inboxPullRequests").into(),
        filter.pulls,
        Rc::new(|filter| filter.pulls = !filter.pulls),
      ))
    });
  let menu = if projects.len() > 1 {
    menu.submenu(tr("commonProjects"), window, cx, |menu, _, _| {
      projects.iter().fold(menu, |menu, project| {
        let name = project.clone();
        menu.item(row(project.clone().into(), filter.projects.contains(project), Rc::new(move |filter| filter.toggle_project(&name))))
      })
    })
  } else {
    menu
  };
  menu.separator().item(row(tr("viewClearFilters").into(), false, Rc::new(|filter| *filter = Filter::default())))
}

/// Whether a conversation can be started for the item: it is still open and has none yet.
fn startable(entry: &Entry, linked: &HashMap<String, Entity<Chat>>) -> bool {
  entry.issue.open && !linked.contains_key(&entry.issue.url)
}
