//! The experimental notification center: a button beside the project switcher and, under it, a short log of what changed in the
//! connected repositories and which conversations finished.

use super::*;
use crate::{
  chat::Chat,
  connections::provider_icon,
  strings::{tr, trf},
};
use gpui_kit::component::popover::Popover;
use std::time::{SystemTime, UNIX_EPOCH};
use ws_hosting::Provider;
use ws_storage::{Feed, FeedEntry, FeedKind};

/// The width and the greatest height of the list under the button.
const FEED_WIDTH: Rems = Rems(24.);
const FEED_HEIGHT: Rems = Rems(28.);

/// An open item of a connected repository, as the inbox listed it.
pub(crate) struct ListedItem {
  /// Tells it from every other item.
  pub(crate) key: String,
  /// When the service says it last changed.
  pub(crate) updated: String,
  pub(crate) pull: bool,
  pub(crate) title: String,
  /// The repository and the item's number.
  pub(crate) source: String,
  pub(crate) provider: Provider,
  pub(crate) url: String,
}

/// A repository that answered, with its open items, newest change first.
pub(crate) struct ListedRepository {
  pub(crate) id: String,
  pub(crate) items: Vec<ListedItem>,
}

/// The time an entry is stamped with.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

// Filling the log and drawing it.
impl Workspace {
  /// Whether the user switched the experiment on.
  fn feed_enabled(&self, cx: &App) -> bool {
    self.settings.read(cx).preferences.notification_center
  }

  /// Applies `change` to the log as it is on disk, since other windows of the profile write it too, and saves it when `change`
  /// says it did something.
  fn change_feed(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Feed) -> bool) {
    let file = self.profile.dir().join("feed.json");
    let mut feed = Feed::load(&file);
    if change(&mut feed) {
      if let Err(error) = feed.save(&file) {
        crate::failures::report(trf("feedNotSaved", &[&error]), cx);
      }
    }
    self.feed = feed;
    cx.notify();
  }

  /// Logs the items that are new or changed since they were last logged. What a repository holds the first time it is seen is
  /// taken as known, so that switching the experiment on does not fill the log with everything that is open.
  pub(super) fn log_repositories(&mut self, repositories: &[ListedRepository], cx: &mut Context<Self>) {
    if !self.feed_enabled(cx) {
      return;
    }
    let time = now();
    self.change_feed(cx, |feed| {
      let mut changed = false;
      for repository in repositories {
        changed |= feed.logged.meet(&repository.id, repository.items.iter().map(|item| (item.key.as_str(), item.updated.as_str())));
        // Oldest first, so that the newest ends up on top.
        for item in repository.items.iter().rev() {
          if !feed.logged.mark(&item.key, &item.updated) {
            continue;
          }
          changed = true;
          feed.push(FeedEntry {
            time,
            kind: if item.pull { FeedKind::Pull } else { FeedKind::Issue },
            title: item.title.clone(),
            source: item.source.clone(),
            provider: item.provider.id().to_string(),
            target: item.url.clone(),
          });
        }
      }
      changed
    });
  }

  /// Logs that a turn of `chat` ended.
  pub(super) fn log_turn_end(&mut self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
    if !self.feed_enabled(cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let entry = FeedEntry {
      time: now(),
      kind: if conversation.stopped_short() { FeedKind::ChatStopped } else { FeedKind::ChatFinished },
      title: crate::mentions::readable_title(&conversation.title).to_string(),
      source: conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
      provider: String::new(),
      target: conversation.id.clone(),
    };
    // A list that is on screen shows the entry at once, so it does not count as unread.
    let open = self.feed_open;
    self.change_feed(cx, |feed| {
      feed.push(entry);
      if open {
        feed.mark_read();
      }
      true
    });
  }

  /// Opens or closes the list. Opening it reads the log again and counts all of it as seen; the entries that were new stay
  /// marked for as long as it is open.
  fn set_feed_open(&mut self, open: bool, cx: &mut Context<Self>) {
    self.feed_open = open;
    if open {
      let mut fresh = 0;
      self.change_feed(cx, |feed| {
        fresh = feed.unread;
        feed.mark_read()
      });
      self.feed_fresh = fresh;
    }
    cx.notify();
  }

  /// Goes to what an entry is about.
  fn open_feed_entry(&mut self, kind: FeedKind, target: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.set_feed_open(false, cx);
    match kind {
      FeedKind::Issue | FeedKind::Pull => cx.open_url(target),
      FeedKind::ChatFinished | FeedKind::ChatStopped => match self.chats.iter().find(|chat| chat.read(cx).conversation.id == target).cloned() {
        Some(chat) => self.show_chat(&chat, window, cx),
        None => window.push_notification(crate::failure(tr("feedConversationGone")), cx),
      },
    }
  }

  /// The button in the title band with the count of new entries, and the list it opens; nothing while the experiment is off.
  pub(super) fn render_feed_button(&self, cx: &mut Context<Self>) -> Option<Div> {
    if !self.feed_enabled(cx) {
      return None;
    }
    let palette = colors(cx);
    let unread = self.feed.unread;
    let trigger = Button::new("notification-center")
      .ghost()
      // A square as high as the project switcher beside it, with the same corners and the same fill while its list is open.
      .size_7()
      .rounded_md()
      .cursor_pointer()
      .when(self.feed_open, |button| button.bg(palette.explorer_selected))
      // Set as the icon, not as a child: a child gets a text button's side padding, which cuts the sides off the glyph in this square.
      .icon(Icon::empty().path("icons/inbox.svg").size_4().text_color(cx.theme().muted_foreground))
      .tooltip(tr("feedTitle"))
      .accessibility_label(tr("feedTitle"));
    let workspace = cx.entity();
    let popover = Popover::new("notification-center-popover")
      .anchor(Anchor::TopLeft)
      .p_0()
      .rounded_md()
      .open(self.feed_open)
      .on_open_change({
        let workspace = workspace.clone();
        move |open, _, cx| {
          let open = *open;
          workspace.update(cx, |this, cx| this.set_feed_open(open, cx));
        }
      })
      .trigger(trigger)
      .content(move |_, _, cx| workspace.update(cx, |this, cx| this.render_feed(cx)));
    let badge = (unread > 0).then(|| activity_corner_count(unread, cx));
    // At rest it is filled like the switcher, so that the two read as controls of one kind.
    Some(div().relative().flex_none().rounded_md().bg(crate::theme::raised(palette.surface_alt, cx)).child(popover).children(badge))
  }

  /// The list: a heading with *Clear*, then the entries, newest first.
  fn render_feed(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let entries = &self.feed.entries;
    let clear = Button::new("notification-center-clear").ghost().xsmall().label(tr("commonClear")).disabled(entries.is_empty()).on_click(
      cx.listener(|this, _, _, cx| {
        this.feed_fresh = 0;
        this.change_feed(cx, |feed| {
          feed.clear();
          true
        });
      }),
    );
    let header = h_flex()
      .flex_none()
      .gap_2()
      .px_3()
      .py_2()
      .border_b_1()
      .border_color(palette.border)
      .child(div().font_weight(FontWeight::SEMIBOLD).child(tr("feedTitle")))
      .child(div().flex_1().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("feedExperimental")))
      .child(clear);
    let rows: Vec<AnyElement> = entries.iter().enumerate().map(|(index, entry)| self.render_feed_row(entry, index < self.feed_fresh, cx)).collect();
    let empty = entries.is_empty().then(|| div().px_3().py_6().text_center().text_color(palette.text_secondary).child(tr("feedEmpty")));
    v_flex()
      .w(FEED_WIDTH)
      .text_size(FONT_SIZE)
      .child(header)
      .children(empty)
      .child(v_flex().id("notification-center-entries").max_h(FEED_HEIGHT).overflow_y_scroll().py_1().children(rows))
  }

  /// One entry: what it is, its title and where it happened; a dot marks one that is new.
  fn render_feed_row(&self, entry: &FeedEntry, fresh: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let theme = cx.theme();
    let (icon, color, what) = match entry.kind {
      FeedKind::Issue => ("icons/circle-dot.svg", theme.success, tr("inboxIssue")),
      FeedKind::Pull => ("icons/git-pull-request.svg", theme.success, tr("inboxPullRequest")),
      FeedKind::ChatFinished => ("icons/circle-check.svg", theme.primary, tr("feedChatFinished")),
      FeedKind::ChatStopped => ("icons/circle-alert.svg", theme.warning, tr("feedChatStopped")),
    };
    let service = Provider::from_id(&entry.provider).map(|provider| Icon::empty().path(provider_icon(provider)).size_3().flex_none());
    let when = ago_short(entry.time as i64);
    let (kind, target) = (entry.kind, entry.target.clone());
    let detail = h_flex()
      .gap_1()
      .text_size(FONT_SIZE_SM)
      .text_color(palette.text_secondary)
      .children(service)
      .child(div().min_w_0().truncate().child(format!("{what} · {}", entry.source)))
      .child(div().flex_none().child(format!("· {when}")));
    h_flex()
      // Identity, not the place in the list: what it is about and when it came.
      .id(SharedString::from(format!("feed-{}-{}", entry.target, entry.time)))
      .flex_none()
      .gap_2()
      .px_3()
      .py_1p5()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(Icon::empty().path(icon).size_4().flex_none().text_color(color))
      .child(v_flex().flex_1().min_w_0().child(div().truncate().child(entry.title.clone())).child(detail))
      .children(fresh.then(|| div().flex_none().size_2().rounded_full().bg(theme.primary)))
      .on_click(cx.listener(move |this, _, window, cx| this.open_feed_entry(kind, &target, window, cx)))
      .into_any_element()
  }
}
