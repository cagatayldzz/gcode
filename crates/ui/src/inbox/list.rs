//! The inbox's list page: the menu of filters at the left and, beside it, the title and actions, the tabs and a table with one
//! row for each item.

use super::{data::Entry, InboxEvent, InboxPage, PAGE};
use crate::{
  chat::Chat,
  components::{avatar_look, chip, chip_dot, icon_tile},
  inbox_filter::{Filter, ItemState},
  menu::{Menu, MenuButton as _, MenuOnRightClick as _},
  strings::{tr, trf},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader},
    h_flex,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use std::{cell::OnceCell, collections::HashMap, rc::Rc, sync::Arc};
use ws_hosting::Provider;

/// The services an account can be connected to, in the order the page lists them.
const PROVIDERS: [Provider; 3] = [Provider::GitHub, Provider::GitLab, Provider::AzureDevOps];

/// A square button of the page's head, with its name as the tooltip.
fn header_button(id: &'static str, icon: &'static str, tooltip: &'static str, cx: &App) -> Button {
  let icon = Icon::empty().path(icon).text_color(cx.theme().muted_foreground);
  Button::new(id).outline().small().cursor_pointer().icon(icon).tooltip(tooltip).accessibility_label(tooltip)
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
  let color = entry.colors.get(name).and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok());
  // The color is the repository's own data, not a color of the app.
  chip(name.to_string(), color.map(|color| chip_dot(rgb(color).into())), cx)
}

/// The columns of the table but for the title, which takes the room that is left. The heading and the rows share them.
fn number_column() -> Div {
  div().w_20().flex_none()
}

/// The column of who the item is assigned to.
fn assignee_column() -> Div {
  div().w_32().flex_none().min_w_0().truncate()
}

/// The column of the item's state.
fn status_column() -> Div {
  div().w_24().flex_none()
}

/// The column of how long ago the item changed.
fn updated_column() -> Div {
  div().w_24().flex_none()
}

/// The column of the number of comments.
fn comments_column() -> Div {
  div().w_10().flex_none()
}

/// The column of the button that leads to the item's conversation.
fn action_column() -> Div {
  div().w_8().flex_none()
}

/// The column of the mark of the item's kind and state.
fn mark_column() -> Div {
  div().size_8().flex_none()
}

/// The words for where an item stands.
pub(super) fn state_words(state: ItemState) -> &'static str {
  match state {
    ItemState::Open => tr("commonOpen"),
    ItemState::Draft => tr("viewDraft"),
    ItemState::Closed => tr("viewClosed"),
    ItemState::Merged => tr("viewMerged"),
  }
}

// The drawing of the list page.
impl InboxPage {
  /// The whole page while no item is chosen.
  pub(super) fn render_list(&mut self, cx: &mut Context<Self>) -> Div {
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
    let content = v_flex()
      .flex_1()
      .min_w_0()
      .h_full()
      .min_h_0()
      .gap_3()
      .pt_4()
      .child(div().px_4().child(self.render_title(loading, cx)))
      .child(div().px_4().child(self.render_tabs(cx)))
      .children(empty)
      .when(!visible.is_empty(), |page| page.child(self.render_table(visible, cx)));
    h_flex().size_full().min_h_0().child(self.render_filter_sidebar(cx)).child(content)
  }

  /// The page's name, with what acts on the whole list at the right.
  fn render_title(&self, loading: bool, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let refresh = match loading {
      true => div().px_2().child(Spinner::new().small()).into_any_element(),
      false => header_button("inbox-refresh", "icons/refresh-cw.svg", tr("commonRefresh"), cx)
        .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx)))
        .into_any_element(),
    };
    let mark_read =
      header_button("inbox-mark-read", "icons/check-check.svg", tr("inboxMarkRead"), cx).on_click(cx.listener(|this, _, _, cx| this.mark_all(cx)));
    h_flex()
      .gap_2()
      .items_center()
      .child(icon_tile("icons/circle-dot.svg", None, &palette))
      .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(tr("inboxTitle")))
      .child(div().flex_1())
      .child(self.add_connection(cx))
      .child(mark_read)
      .child(refresh)
  }

  /// The column names and, under them, the rows, which alone scroll.
  fn render_table(&mut self, visible: Arc<Vec<Arc<Entry>>>, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let heading = h_flex()
      .flex_none()
      .mx_4()
      .px_2()
      .pb_2()
      .gap_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .child(mark_column())
      .child(number_column().child(tr("inboxColumnNumber")))
      .child(div().flex_1().min_w_0().child(tr("commonTitle")))
      .child(assignee_column().child(tr("inboxColumnAssignee")))
      .child(status_column().child(tr("commonStatus")))
      .child(updated_column().child(tr("toolUpdateCardUpdated")))
      .child(comments_column())
      .child(action_column());
    // One row after the last item holds the button, while items are left without a row.
    let rows_shown = visible.len().min(self.shown);
    let left = visible.len() - rows_shown;
    let count = rows_shown + usize::from(left > 0);
    // The list only has to be told when the number of rows changes: the rows in view are measured anew on every frame.
    if self.list.item_count() != count {
      let top = self.list.logical_scroll_top();
      self.list.reset(count);
      self.list.scroll_to(top);
    }
    // Looked up once for all the rows of a frame, when the first of them is built.
    let found = OnceCell::new();
    let rows = list(
      self.list.clone(),
      cx.processor(move |this, ix: usize, _, cx| {
        if ix >= rows_shown {
          return this.render_more(left.min(PAGE), cx).into_any_element();
        }
        let (linked, picked) = found.get_or_init(|| {
          let linked = this.linked(cx);
          // What a right click on a picked row starts: every picked item that still has work to start.
          let picked: Rc<Vec<Arc<Entry>>> =
            Rc::new(visible.iter().filter(|entry| this.picked.contains(&entry.key) && startable(entry, &linked)).cloned().collect());
          (linked, picked)
        });
        visible.get(ix).map_or_else(|| div().into_any_element(), |entry| this.render_row(entry, linked, picked, cx).into_any_element())
      }),
    )
    .size_full();
    // The bar lies over the list, which keeps its full width.
    let scrollbar = crate::components::ListScrollbar(self.list.clone());
    let body = div()
      .relative()
      .flex_1()
      .min_h_0()
      .w_full()
      .child(rows)
      .child(div().id("inbox-list-scrollbar").absolute().inset_0().vertical_scrollbar(&scrollbar));
    v_flex().flex_1().min_h_0().w_full().child(heading).child(body)
  }

  /// The connected services that the page knows, in their fixed order.
  pub(super) fn connected(&self, cx: &App) -> Vec<Provider> {
    let accounts = &self.settings.read(cx).accounts.items;
    PROVIDERS.into_iter().filter(|provider| accounts.iter().any(|account| account.provider == *provider)).collect()
  }

  /// The button that leads to connecting a service. It says so in words while none is connected.
  fn add_connection(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let connected = self.connected(cx);
    let page = cx.entity().downgrade();
    let button = match connected.is_empty() {
      true => Button::new("inbox-add-connection")
        .primary()
        .small()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/plus.svg"))
        .label(tr("inboxAddConnection")),
      false => header_button("inbox-add-connection", "icons/plus.svg", tr("inboxAddConnection"), cx),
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
  pub(super) fn choose(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
    let closed = self.filter.wants_closed();
    change(&mut self.filter);
    self.first_page();
    if !closed && self.filter.wants_closed() {
      self.ask_again(cx);
    }
    cx.notify();
  }

  /// The row under the last item, whose button shows the next `next` items.
  fn render_more(&self, next: usize, cx: &mut Context<Self>) -> Stateful<Div> {
    let button = Button::new("inbox-more")
      .outline()
      .small()
      .w_full()
      .cursor_pointer()
      .label(trf("loadMore", &[&next]))
      .on_click(cx.listener(|this, _, _, cx| this.show_more(cx)));
    div().id("inbox-more-row").w_full().px_4().py_2().child(button)
  }

  /// One item of the table.
  fn render_row(
    &self,
    entry: &Arc<Entry>,
    linked: &HashMap<String, Entity<Chat>>,
    picked: &Rc<Vec<Arc<Entry>>>,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let issue = &entry.issue;
    let is_picked = self.picked.contains(&entry.key);
    // A right click on a picked row acts on all of them, on another one only on that one.
    let targets = match is_picked {
      true => picked.clone(),
      false => Rc::new(if startable(entry, linked) { vec![entry.clone()] } else { Vec::new() }),
    };
    let page = cx.entity().downgrade();
    let unread = issue.open && self.read.unread(&entry.key, &issue.updated);
    let look = avatar_look(&entry.source.project, false, cx);
    let avatar = div()
      .flex_none()
      .size_4()
      .flex()
      .items_center()
      .justify_center()
      .rounded_md()
      .bg(crate::theme::raised(palette.surface_alt, cx))
      .text_color(look.text)
      .when_some(look.fill, |mark, fill| mark.bg(fill))
      .child(match look.icon {
        Some(icon) => Icon::empty().path(icon).size_3p5().into_any_element(),
        None => div().text_size(FONT_SIZE_SM).child(look.letter).into_any_element(),
      });
    // The way to its conversation, or to a new one, without choosing the item first.
    let action = match linked.get(&issue.url).cloned() {
      Some(chat) => Some(
        Button::new("inbox-row-session")
          .outline()
          .small()
          .cursor_pointer()
          .icon(Icon::empty().path("icons/bot.svg"))
          .tooltip(tr("inboxShowSession"))
          .on_click(cx.listener(move |_, _, _, cx| {
            // The row under the button would choose the item as well.
            cx.stop_propagation();
            cx.emit(InboxEvent::Open(chat.clone()));
          })),
      ),
      None => issue.open.then(|| {
        let project = entry.source.project.path.clone();
        let context = entry.task_context();
        Button::new("inbox-row-start")
          .ghost()
          .small()
          .cursor_pointer()
          .icon(Icon::empty().path("icons/plus.svg"))
          .tooltip(tr("inboxOpenSession"))
          .on_click(cx.listener(move |_, _, _, cx| {
            cx.stop_propagation();
            cx.emit(InboxEvent::Compose { project: project.clone(), context: context.clone() });
          }))
      }),
    };
    let (mark, color) = state_mark(entry, cx);
    let hover = palette.hover;
    let entry_for_click = entry.clone();
    let title = v_flex()
      .flex_1()
      .min_w_0()
      .gap_1()
      .child(
        h_flex()
          .gap_1p5()
          .items_center()
          .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(issue.title.clone()))
          .when(unread, |line| line.child(div().flex_none().size_2().rounded_full().bg(cx.theme().primary))),
      )
      .child(
        h_flex()
          .h_5()
          .gap_1p5()
          .items_center()
          .overflow_hidden()
          .text_size(FONT_SIZE_SM)
          .text_color(muted)
          .child(avatar)
          .child(div().min_w_0().truncate().child(entry.source.name.clone()))
          .children(issue.labels.iter().take(3).map(|label| label_chip(label, entry, cx))),
      );
    let row = h_flex()
      .id("inbox-row")
      .w_full()
      .px_2()
      .py_2()
      .gap_3()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .cursor_pointer()
      .when(is_picked, |row| row.bg(palette.explorer_selected))
      .when(!is_picked, |row| row.hover(move |row| row.bg(hover)))
      .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.click_row(entry_for_click.clone(), event.modifiers(), window, cx)))
      .child(mark_column().flex().items_center().justify_center().rounded_full().border_1().border_color(palette.border).child(mark))
      .child(
        number_column().child(
          h_flex()
            .gap_1p5()
            .items_center()
            .child(Icon::empty().path(crate::connections::provider_icon(entry.source.provider())).size_3p5().text_color(muted))
            .child(format!("#{}", issue.number)),
        ),
      )
      .child(title)
      .child(assignee_column().text_color(muted).child(match issue.assignees.is_empty() {
        true => "-".to_string(),
        false => issue.assignees.join(", "),
      }))
      .child(
        status_column().flex().child(Tag::custom(color.opacity(0.15), color, transparent_black()).small().child(state_words(ItemState::of(issue)))),
      )
      .child(updated_column().text_size(FONT_SIZE_SM).child(ago(&issue.updated)))
      .child(comments_column().text_size(FONT_SIZE_SM).text_color(muted).when(issue.comments > 0, |column| {
        column.child(h_flex().gap_1().items_center().child(Icon::empty().path("icons/message-square.svg").size_3()).child(issue.comments.to_string()))
      }))
      .child(action_column().children(action));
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
    div().id(SharedString::from(entry.key.clone())).w_full().px_4().child(row.native_context_menu(menu, cx))
  }
}

/// Whether a conversation can be started for the item: it is still open and has none yet.
fn startable(entry: &Entry, linked: &HashMap<String, Entity<Chat>>) -> bool {
  entry.issue.open && !linked.contains_key(&entry.issue.url)
}
