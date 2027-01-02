//! The transcript: each message, answer, thought and the work between them.

use super::{
  rows::{running_tool, Part, Row},
  *,
};
use crate::attachment_marks::Kind;
use crate::components::thinking_dots;
use crate::components::{working_text, KeyboardStop as _};
use crate::menu::{Menu, MenuButton as _, MenuOnRightClick as _};
use crate::strings::{tr, trf, trn};
use crate::tool_steps::{self, ToolKind};
use gpui_kit::base::{TextSelection, TextViewState};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::attachment::{Attachment, AttachmentMedia};
use gpui_kit::component::separator::Separator;
use ws_conversation::{estimated_tokens, Added, NoticeEvent};

/// Added to the position of a call, for the fold of its row in a list: a group is folded under the position of its first call, which
/// must not open with that call's row.
const ROW_FOLD: usize = usize::MAX / 2;

/// How many of the newest calls an unfolded group lists before the earlier ones are asked for.
const SHOWN_CALLS: usize = 5;

/// Added to the position of a group, for the fold of its earlier calls; apart from the folds of the group and of its rows.
const EARLIER_FOLD: usize = usize::MAX / 4;

/// How tall the box is in which a long sent message is read whole, in rems.
const OPEN_MESSAGE_HEIGHT: f32 = 24.;

/// How far above and below that box the text is laid out ahead, in pixels, as the list takes them.
const OPEN_MESSAGE_OVERDRAW: f32 = 200.;

/// A long sent message that is shown whole: its words, cut into pieces of which only those in sight are drawn.
pub(super) struct OpenMessage {
  words: SharedString,
  pieces: Rc<[Range<usize>]>,
  list: ListState,
}

/// The right click menu of text in the transcript, with what copies and what selects all of it. The text is only read, so
/// cutting and pasting are shown but not offered.
fn read_only_menu(menu: Menu, copy: PopupMenuItem, select_all: PopupMenuItem) -> Menu {
  menu
    .item(PopupMenuItem::new(tr("commonCut")).action(Box::new(Cut)).disabled(true))
    .item(copy)
    .item(PopupMenuItem::new(tr("commonPaste")).action(Box::new(Paste)).disabled(true))
    .item(select_all)
}

/// The indicator for what the app added to a sent message, with token estimates in its tooltip.
fn added_indicator(when: u64, added: &Added, cx: &App) -> impl IntoElement {
  let sized = |key: &'static str, characters: usize| trf(key, &[&estimated_tokens(characters)]);
  let mut parts = Vec::new();
  if added.history > 0 {
    parts.push(sized("turnsAddedHistory", added.history));
  }
  if added.joined > 0 {
    parts.push(sized("turnsAddedJoined", added.joined));
  }
  if added.references > 0 {
    parts.push(trf("turnsAddedThreads", &[&added.threads, &estimated_tokens(added.references)]));
  }
  if added.repeated > 0 {
    parts.push(trf("turnsAddedRepeated", &[&added.repeated]));
  }
  if added.left_out > 0 {
    parts.push(trf("turnsAddedLeftOut", &[&added.left_out]));
  }
  context_indicator(SharedString::from(format!("chat-added-{when}")), trf("turnsAdded", &[&parts.join(" · ")]), cx)
}

/// Something that happened to the conversation, such as a move to another project: a quiet line across the transcript with what
/// happened in its middle, so that it reads as a mark in the history and not as something that went wrong.
fn event_line(at: usize, event: NoticeEvent, text: &str, cx: &App) -> AnyElement {
  let icon = match event {
    NoticeEvent::Moved => "icons/folder-input.svg",
    NoticeEvent::Joined => "icons/git-merge.svg",
    NoticeEvent::Continued => "icons/refresh-cw.svg",
    NoticeEvent::Discarded => "icons/rotate-ccw.svg",
    NoticeEvent::Restarted => "icons/info.svg",
  };
  h_flex()
    .id(SharedString::from(format!("chat-event-{at}")))
    .test_support()
    .w_full()
    .gap_3()
    .items_center()
    .text_xs()
    .text_color(cx.theme().muted_foreground)
    // The lines keep a stretch of their own at both sides, however long the words are.
    .child(Separator::horizontal().flex_1().min_w_8())
    .child(
      h_flex()
        .min_w_0()
        .gap_1p5()
        .items_center()
        .child(Icon::empty().path(icon).size_3p5().flex_none())
        .child(div().min_w_0().child(SharedString::from(text))),
    )
    .child(Separator::horizontal().flex_1().min_w_8())
    .into_any_element()
}

/// When something was said, as a person would say it: "today at 9:47 PM", "yesterday at 9:47 PM", or the date and the time.
/// The second text is the full date, for a tooltip. The times are the computer's local time.
pub(super) fn said_at(at: u64) -> (String, String) {
  let zone = jiff::tz::TimeZone::system();
  let Some(moment) = jiff::Timestamp::from_second(at as i64).ok().map(|stamp| stamp.to_zoned_datetime(zone.clone())) else {
    return (age(Duration::from_secs(now().saturating_sub(at))), String::new());
  };
  let today = jiff::Timestamp::now().to_zoned_datetime(zone).date();
  let time = moment.strftime("%-I:%M %p").to_string();
  let text = match today.since(moment.date()).map(|span| span.get_days()) {
    Ok(0) => trf("turnsTodayAtTime", &[&time]),
    Ok(1) => trf("turnsYesterdayAtTime", &[&time]),
    _ if moment.year() == today.year() => trf("turnsAtTime", &[&(moment.strftime("%-d %b")), &time]),
    _ => trf("turnsAtTime", &[&(moment.strftime("%-d %b %Y")), &time]),
  };
  (text, moment.strftime("%-I:%M %p, %-d %B %Y").to_string())
}

/// The time of a message at the end of its actions: a clock, the words, and the full date as a tooltip.
pub(super) fn said(id: String, at: u64, cx: &App) -> Stateful<Div> {
  let (text, full) = said_at(at);
  let muted = cx.theme().muted_foreground;
  h_flex()
    .id(SharedString::from(id))
    .gap_1()
    .items_center()
    .text_xs()
    .text_color(muted)
    .child(Icon::empty().path("icons/clock.svg").size_3().flex_none())
    .child(text)
    .when(!full.is_empty(), |row| row.tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)))
}

impl Chat {
  /// A button that copies a message; a check stands in its place for a moment, as in the Git panel.
  /// `text` is asked for the message only when the button is pressed, so that drawing the button never copies the message.
  pub(super) fn copy_button(&self, id: String, text: impl Fn(&Self) -> String + 'static, cx: &mut Context<Self>) -> Button {
    let id = SharedString::from(id);
    let copied = self.copied.as_ref() == Some(&id);
    let pressed = id.clone();
    Button::new(id)
      .ghost()
      .xsmall()
      .icon(Icon::empty().path(if copied { "icons/check.svg" } else { "icons/copy.svg" }))
      .tooltip(if copied { tr("turnsCopied") } else { tr("commonCopy") })
      .on_click(cx.listener(move |this, _, _, cx| {
        let text = text(this);
        // The attachments of a sent message come along when it is pasted into a message box.
        let (attached, words) = split_attachments(&text, &this.conversation.folder);
        let carried = crate::carried::copied(&words, &attached, &[]);
        cx.write_to_clipboard(carried.unwrap_or_else(|| ClipboardItem::new_string(text)));
        this.copied = Some(pressed.clone());
        // The copy icon comes back after a moment; the task is the chat's own, so a newer press replaces it.
        this.copied_reset = Some(cx.spawn(async move |this, cx| {
          cx.background_executor().timer(Duration::from_millis(1500)).await;
          let _ = this.update(cx, |this, cx| {
            this.copied = None;
            cx.notify();
          });
        }));
        cx.notify();
      }))
  }

  /// Text of the assistant. Only pictures that are files of this computer are shown, relative ones from the conversation's
  /// `folder`: a reply must not make the app contact an address. A finished selection is offered for quoting, and a right click
  /// has the menu of selected text.
  ///
  /// `text` is borrowed, as a reply grows long and is drawn many times: only what was added to it since the last frame is copied.
  pub(super) fn markdown(id: String, text: &str, folder: &Path, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    // The parsed text is kept for as long as the message is drawn in consecutive frames, so messages out of sight hold nothing.
    let state = window.use_keyed_state(SharedString::from(format!("{id}/text")), cx, |_, cx| TextViewState::markdown(text, cx));
    // Text that goes on from what the state holds is appended, which parses only the last block again and keeps the selection;
    // the same text changes nothing.
    state.update(cx, |state, cx| state.set_text(text, cx));
    let chat = cx.entity().downgrade();
    let folder = folder.to_path_buf();
    let link_folder = folder.clone();
    // The Kit's base view: the component one does not report what is selected.
    let view = gpui_kit::base::TextView::new(&state)
      .selectable(true)
      // Code is there to be taken along, so every block can be copied whole.
      .style(crate::components::transcript_text_style(cx))
      .code_block_actions(crate::components::code_block_actions)
      .image_source(move |uri| crate::markdown_safety::reply_image_source(folder.clone(), uri.to_string()))
      .on_link_click(move |url, event, window, cx| {
        // Match the Kit's default activation gestures and save local files through the system dialog.
        let activated = match event {
          ClickEvent::Mouse(click) => matches!(click.up.button, MouseButton::Left | MouseButton::Middle),
          ClickEvent::Keyboard(_) => true,
          ClickEvent::Touch(click) => !click.long_press,
        };
        if activated {
          if crate::markdown_safety::is_safe_link(url) {
            cx.open_url(url.trim());
          } else if let Some(path) = crate::markdown_safety::reply_file_path(&link_folder, url) {
            crate::download::save_copy(path, "editorSaveSaveCopyFailed", window, cx);
          }
        }
      })
      .on_selection_change(move |selection, _, cx| {
        let selected = selection.filter(|found| !found.text.is_empty()).and_then(|found| Some((found.text.clone(), found.position?)));
        let _ = chat.update(cx, |chat, cx| {
          chat.selected = selected;
          cx.notify();
        });
      });
    div().id(SharedString::from(format!("{id}-menu"))).test_support().child(view).native_context_menu(
      |menu, _, _| {
        let copy = PopupMenuItem::new(tr("commonCopy")).action(Box::new(Copy));
        read_only_menu(menu, copy, PopupMenuItem::new(tr("commonSelectAll")).action(Box::new(SelectAll)))
      },
      cx,
    )
  }

  /// The block of a turn that one item of the list shows; `None` when there turns out to be nothing to show.
  pub(super) fn render_row(&self, row: Row, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    let Row { start, end, part } = row;
    // The transcript may have lost entries since the list was last brought in step with it.
    let items = self.conversation.items.get(start..end)?;
    let last = end == self.conversation.items.len();
    let working = last && self.conversation.working;
    match part {
      Part::Asked => match items.first()? {
        Item::User { text, at } => Some(self.render_asked(start, text, *at, cx)),
        _ => None,
      },
      Part::Work { folds } => {
        let asked_at = match items.first() {
          Some(Item::User { at, .. }) => *at,
          _ => 0,
        };
        let took = items.iter().find_map(|item| match item {
          Item::Worked { milliseconds } => Some(*milliseconds / 1000),
          _ => None,
        });
        Some(self.render_work(start, asked_at, took, working, folds, cx))
      }
      Part::Steps(first) => {
        // The group goes on up to the next thing that is said.
        let steps: Vec<(usize, &Item)> = self
          .conversation
          .items
          .get(first..end)?
          .iter()
          .enumerate()
          .take_while(|(_, item)| matches!(item, Item::Tool { .. } | Item::Thought { .. } | Item::Worked { .. }))
          .filter(|(_, item)| !matches!(item, Item::Worked { .. }))
          .map(|(offset, item)| (first + offset, item))
          .collect();
        // The tool that runs now is what its group says on its line until it is done.
        let running = working.then(|| running_tool(items, start)).flatten();
        self.render_steps(&steps, running, cx)
      }
      Part::Said(at) => match self.conversation.items.get(at)? {
        Item::Reply { text, .. } => Some(Self::markdown(format!("chat-reply-{at}"), text, &self.conversation.folder, window, cx).into_any_element()),
        _ => None,
      },
      Part::Writing => {
        Some(Self::markdown(format!("chat-writing-{start}"), &self.conversation.writing, &self.conversation.folder, window, cx).into_any_element())
      }
      Part::Thinking => Some(self.render_thinking(cx)),
      Part::Answer => Some(self.render_answer(start, items, last, window, cx)),
      // Built by the list itself, as it is no block of a turn.
      Part::Waiting => None,
    }
  }

  /// What the turn ended with: the last reply, what went wrong and the actions on the answer.
  fn render_answer(&self, start: usize, items: &[Item], last: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let working = last && self.conversation.working;
    let answer_at = (!working).then(|| items.iter().rposition(|item| matches!(item, Item::Reply { .. }))).flatten();
    let mut answer: Vec<AnyElement> = Vec::new();
    let end = start + items.len();
    let (mut answered, mut replied) = (None, 0);
    let mut asked: Option<usize> = None;
    // What happened to the conversation stands below the answer and its actions, as it is no part of what was answered.
    let mut events: Vec<AnyElement> = Vec::new();
    for (offset, item) in items.iter().enumerate() {
      let at = start + offset;
      match item {
        Item::User { .. } => asked = Some(at),
        Item::Reply { text, at: when } => {
          replied = *when;
          answered = Some(at);
          if answer_at == Some(offset) {
            answer.push(Self::markdown(format!("chat-reply-{at}"), text, &self.conversation.folder, window, cx).into_any_element());
          }
        }
        // Stopping is something that was done on purpose, so it is not shown as a failure.
        Item::Notice { text, .. } if text == ws_conversation::INTERRUPTED => {
          answer.push(div().text_color(muted).child(tr("resumeStopped")).into_any_element())
        }
        Item::Notice { text, event: Some(event) } => events.push(event_line(at, *event, text, cx)),
        Item::Notice { text, event: None } => {
          answer.push(Alert::error(SharedString::from(format!("chat-failure-{at}")), SharedString::from(text)).small().into_any_element())
        }
        _ => {}
      }
    }
    // The files the replies hand over stand right under the words, once the turn has ended.
    if answered.is_some() && !working {
      answer.extend(self.render_reply_files(start, end, replied, window, cx));
    }
    // The solved issues stand between the words of the answer and its actions.
    answer.extend(self.render_solved_issues(start, end, cx));
    if let Some(answered) = answered.filter(|_| !working) {
      // Every reply of the turn is what copying and quoting take.
      let replies = move |chat: &Self| chat.replies(start, end);
      let reply = self.reply_button(format!("chat-reply-to-{answered}"), replies, tr("turnsReplyResponse"), cx);
      // Every answer keeps its actions in sight, but faint; what is used less is behind the last button.
      answer.push(
        h_flex()
          .gap_0p5()
          .items_center()
          .text_color(muted)
          .opacity(0.6)
          .hover(|row| row.opacity(1.))
          .child(self.copy_button(format!("chat-copy-{answered}"), replies, cx))
          .child(reply)
          .child(self.answer_menu(answered, replied, asked, last, cx))
          .into_any_element(),
      );
    }
    v_flex().id(SharedString::from(format!("chat-answer-{start}"))).gap_3().children(answer).children(events).into_any_element()
  }

  /// Every reply among the entries from `start` to `end`, as one text.
  pub(super) fn replies(&self, start: usize, end: usize) -> String {
    let items = self.conversation.items.get(start..end).unwrap_or_default();
    let replies: Vec<&str> = items
      .iter()
      .filter_map(|item| match item {
        Item::Reply { text, .. } => Some(text.as_str()),
        _ => None,
      })
      .collect();
    replies.join("\n\n").trim_end().to_string()
  }

  /// The message of the user at `at`, or the box that changes it.
  fn render_asked(&self, at: usize, text: &str, when: u64, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    // What is attached to the message shows above its text instead of as `@path` words.
    let (attached, words) = split_attachments(text, &self.conversation.folder);
    let numbered = !crate::attachment_marks::find(&words).is_empty();
    let (media, others): (Vec<_>, Vec<_>) =
      attached.iter().cloned().enumerate().partition(|(_, path)| matches!(Kind::drawn(path), Kind::Image | Kind::Video));
    let gallery = self.render_gallery(at, media, numbered, cx);
    // Files and folders are only their icons, so they are small tiles in a row of their own.
    let tiles: Vec<_> = others
      .into_iter()
      .map(|(index, path)| {
        let open = self.open_attachment(path.clone(), cx);
        crate::attachment_view::tile(&format!("chat-sent-{at}"), &path, numbered.then_some(index + 1), None, Some(open))
      })
      .collect();
    let reply = self.reply_button(format!("chat-reply-own-{at}"), move |chat| chat.quoted_message(at), tr("turnsReplyMessage"), cx);
    // Only the last message can be taken back, and only while nothing waits behind it.
    let undo = (self.later.is_empty() && self.conversation.withdrawable() == Some(at)).then(|| {
      Button::new(SharedString::from(format!("chat-undo-{at}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/undo-2.svg"))
        .tooltip(tr("turnsUndoSend"))
        .on_click(cx.listener(|this, _, window, cx| this.withdraw(window, cx)))
    });
    let edit = Button::new(SharedString::from(format!("chat-edit-{at}")))
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/pencil.svg"))
      .tooltip(tr("turnsEditAndSendAgain"))
      .on_click(cx.listener(move |this, _, window, cx| this.start_edit(at, window, cx)));
    // Only where the files were saved before the message, and not under a running turn.
    let restore = (!self.conversation.working && self.conversation.checkpoints.contains(&at)).then(|| {
      Button::new(SharedString::from(format!("chat-restore-{at}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/rotate-ccw.svg"))
        .tooltip(tr("turnsRestoreFiles"))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Restore(at))))
    });
    let added = self.conversation.additions.get(&when).map(|added| added_indicator(when, added, cx));
    // While the editor replaces the message and its actions, keep its original context available alongside it.
    if let Some(editor) = self.render_edit(at, cx) {
      return v_flex().w_full().items_end().gap_1().child(editor).children(added).into_any_element();
    }
    let group = SharedString::from(format!("chat-message-{at}"));
    v_flex()
      .id(group.clone())
      .group(group.clone())
      .w_full()
      .items_end()
      .gap_1()
      // Pictures and videos are a block of their own above the text bubble, so that many of them sit side by side.
      .children(gallery)
      .when(!tiles.is_empty(), |column| column.child(h_flex().gap_2().flex_wrap().justify_end().children(tiles)))
      .when(!words.is_empty(), |column| column.child(self.render_words(at, &words, &attached, cx)))
      // Keep the context indicator visible so it can be discovered without revealing the message actions first.
      .child(
        h_flex()
          .gap_0p5()
          .items_center()
          .text_color(muted)
          // The message actions keep their room while hidden so that nothing moves on hover.
          .child(
            h_flex()
              .gap_0p5()
              .items_center()
              .opacity(0.)
              .group_hover(group, |row| row.opacity(1.))
              .child(div().pr_1().child(said(format!("chat-said-{at}"), when, cx)))
              .child(self.copy_button(format!("chat-copy-{at}"), move |chat| chat.sent_message(at), cx))
              .child(edit)
              .child(reply)
              .children(restore)
              .children(undo),
          )
          .children(added),
      )
      .into_any_element()
  }

  /// The message of the user at `at` as it was sent; empty when there is none any more.
  fn sent_message(&self, at: usize) -> String {
    match self.conversation.items.get(at) {
      Some(Item::User { text, .. }) => text.clone(),
      _ => String::new(),
    }
  }

  /// What a reply to the message at `at` quotes: its words, or the marks of its attachments when it has no words.
  fn quoted_message(&self, at: usize) -> String {
    let (attached, words) = split_attachments(&self.sent_message(at), &self.conversation.folder);
    if !words.is_empty() {
      return words;
    }
    attached.iter().enumerate().map(|(index, path)| crate::attachment_marks::mark(Kind::drawn(path), index + 1)).collect::<Vec<_>>().join(" ")
  }

  /// The bubble with the words of the message at `at`, and its right click menu.
  fn render_words(&self, at: usize, words: &str, attached: &[PathBuf], cx: &mut Context<Self>) -> AnyElement {
    let whole = self.whole_message == Some(at);
    let bubble = div()
      .id(SharedString::from(format!("chat-message-bubble-{at}")))
      .max_w(rems(32.))
      .px_4()
      .py_2p5()
      .rounded_md()
      .bg(cx.theme().primary.opacity(0.14))
      // A message selected whole holds the keyboard, so that the copy key takes its words.
      .when(whole, |bubble| {
        let words = SharedString::from(words.to_string());
        bubble
          .track_focus(&self.message_focus)
          .on_action(move |_: &Copy, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(words.to_string())))
          // The next press, on the words or anywhere else, starts over.
          .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.drop_whole_message(cx)))
          .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
            // A right click elsewhere opens another menu and leaves this selection as it is.
            if event.button == MouseButton::Left {
              this.drop_whole_message(cx);
            }
          }))
      });
    let bubble = self.render_bubble(at, words, attached, bubble, cx);
    let (chat, words) = (cx.entity().downgrade(), SharedString::from(words.to_string()));
    bubble.test_support().native_context_menu(
      move |menu, _, cx| {
        // Read as the menu opens: a press on a menu that is drawn by the app counts as one outside the bubble.
        let whole = chat.upgrade().is_some_and(|chat| chat.read(cx).whole_message == Some(at));
        let (copied, chat) = (words.clone(), chat.clone());
        let copy = PopupMenuItem::new(tr("commonCopy")).on_click(move |_, window, cx| {
          let text = if whole { copied.to_string() } else { TextSelection::selected_text(window, cx).trim().to_string() };
          if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
          }
        });
        let select_all = PopupMenuItem::new(tr("commonSelectAll")).on_click(move |_, window, cx| {
          // What was dragged over gives way to the whole message.
          TextSelection::clear(window, cx);
          let _ = chat.update(cx, |chat, cx| {
            chat.whole_message = Some(at);
            chat.selected = None;
            cx.notify();
          });
          // A menu drawn by the app gives the keyboard back as it closes, so it is asked for afterwards.
          let chat = chat.clone();
          window.defer(cx, move |window, cx| {
            if let Some(chat) = chat.upgrade() {
              chat.read(cx).message_focus.clone().focus(window, cx);
            }
          });
        });
        read_only_menu(menu, copy, select_all)
      },
      cx,
    )
  }

  /// Takes the highlight off a message that was selected whole.
  fn drop_whole_message(&mut self, cx: &mut Context<Self>) {
    self.whole_message = None;
    cx.notify();
  }

  /// Fills `bubble` with the words of the message at `at`. A long message shows its start, or all of it in a box of its own.
  fn render_bubble(&self, at: usize, words: &str, attached: &[PathBuf], bubble: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
    let whole = self.whole_message == Some(at);
    let Some(preview) = crate::long_text::preview(words) else {
      return bubble.child(Self::render_parts(at, words, attached, whole, cx));
    };
    // What was opened belongs to these words only; another message may stand at this position since.
    let open = self.open_messages.get(&at).filter(|open| open.words.as_ref() == words);
    let label = match open {
      Some(_) => tr("turnsShowLessOfMessage").to_string(),
      None => trn(words.lines().count(), "turnsShowMessageLine", "turnsShowMessageLines"),
    };
    let toggle = Button::new(SharedString::from(format!("chat-message-all-{at}")))
      .ghost()
      .xsmall()
      .label(label)
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_message(at, cx)));
    let body = match open {
      Some(open) => Self::render_open_message(at, open, attached.to_vec(), whole, cx),
      None => Self::render_parts(at, preview, attached, whole, cx),
    };
    // An opened message takes the full width of a bubble, as its pieces are measured one by one.
    bubble.when(open.is_some(), |bubble| bubble.w_full()).child(v_flex().gap_1p5().child(body).child(h_flex().justify_end().child(toggle)))
  }

  /// The words of a sent message with the passages it quotes set apart.
  fn render_parts(at: usize, shown: &str, attached: &[PathBuf], whole: bool, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let parts = cite::parts(shown).into_iter().enumerate().map(|(index, part)| {
      match part {
        cite::Part::Words(words) => crate::attachment_view::marked_words(format!("chat-words-{at}-{index}"), words, attached, whole, cx),
        // A quote is a block of its own above the words about it. The bar on its side tells it from them, and two lines say more
        // about which passage is meant than one cut short.
        cite::Part::Quote(quote) => div()
          .pl_2p5()
          .pr_3()
          .py_1p5()
          .rounded_sm()
          .border_l_2()
          .border_color(cx.theme().primary)
          .bg(cx.theme().foreground.opacity(0.06))
          .text_size(FONT_SIZE_SM)
          .text_color(muted)
          .child(div().line_clamp(2).text_ellipsis().child(quote.split_whitespace().collect::<Vec<_>>().join(" ")))
          .into_any_element(),
      }
    });
    v_flex().gap_1p5().children(parts.collect::<Vec<_>>()).into_any_element()
  }

  /// The whole of a long message, in a box that scrolls and draws only the pieces in sight.
  fn render_open_message(at: usize, open: &OpenMessage, attached: Vec<PathBuf>, whole: bool, cx: &mut Context<Self>) -> AnyElement {
    let (words, pieces) = (open.words.clone(), open.pieces.clone());
    let text = list(
      open.list.clone(),
      cx.processor(move |_, index: usize, _, cx| match pieces.get(index) {
        Some(piece) => {
          let shown = words[piece.clone()].to_string();
          crate::attachment_view::marked_words(format!("chat-words-{at}-piece-{index}"), shown, &attached, whole, cx)
        }
        None => div().into_any_element(),
      }),
    )
    .size_full();
    let scrollbar = Scrollbar::new(&crate::components::ListScrollbar(open.list.clone()))
      .id(SharedString::from(format!("chat-message-scrollbar-{at}")))
      .axis(ScrollbarAxis::Vertical)
      .mode(ScrollbarMode::Scrolling)
      .viewport_from_layout();
    div()
      .id(SharedString::from(format!("chat-message-text-{at}")))
      .test_support()
      .relative()
      .w_full()
      .h(rems(OPEN_MESSAGE_HEIGHT))
      // The transcript around the message would scroll along with the text otherwise.
      .on_scroll(|_, _, cx| cx.stop_propagation())
      .child(text)
      .child(div().absolute().inset_0().child(scrollbar))
      .into_any_element()
  }

  /// Shows the whole of the long message at `at`, or its start again.
  fn toggle_message(&mut self, at: usize, cx: &mut Context<Self>) {
    // Unfolding must not push its own line out of sight.
    self.list.pause_following_tail();
    let (_, words) = split_attachments(&self.sent_message(at), &self.conversation.folder);
    // One that was opened for other words is replaced, not closed.
    if self.open_messages.remove(&at).is_none_or(|open| open.words.as_ref() != words) {
      let pieces: Rc<[Range<usize>]> = crate::long_text::pieces(&words).into();
      let list = ListState::new(pieces.len(), ListAlignment::Top, px(OPEN_MESSAGE_OVERDRAW));
      self.open_messages.insert(at, OpenMessage { words: words.into(), pieces, list });
    }
    cx.notify();
  }

  /// The small square that leads a line of the work. It holds `mark`, which gives way to an arrow while the line `group` is pointed
  /// at or unfolded; `open` is `None` for a line that cannot be unfolded.
  fn work_tile(group: SharedString, mark: AnyElement, open: Option<bool>, fill: Hsla) -> Div {
    let tile = div().relative().size_5().flex_none().rounded_md().bg(fill);
    let face = || h_flex().absolute().inset_0().items_center().justify_center();
    let Some(open) = open else { return tile.child(face().child(mark)) };
    let arrow = Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3();
    // Both lie in the same place, so that pointing at the line moves nothing.
    tile
      .child(face().when(open, |face| face.opacity(0.)).group_hover(group.clone(), |face| face.opacity(0.)).child(mark))
      .child(face().when(!open, |face| face.opacity(0.)).group_hover(group, |face| face.opacity(1.)).child(arrow))
  }

  /// The line that ties what hangs under a tile to it: down from the middle of the tile and around the corner.
  fn hung(below: impl IntoElement, cx: &App) -> Div {
    h_flex()
      .w_full()
      .items_start()
      .child(div().flex_none().ml(rems(0.625)).mr_2().w_2p5().h_3().border_l_1().border_b_1().rounded_bl_md().border_color(colors(cx).border))
      .child(div().flex_1().min_w_0().child(below))
  }

  /// A quiet line of the work that can be unfolded: its tile and words. The caller says what a click does.
  fn fold_line(id: SharedString, mark: AnyElement, open: bool, cx: &App) -> Stateful<Div> {
    let palette = colors(cx);
    h_flex()
      .id(id.clone())
      .group(id.clone())
      .keyboard_row(cx)
      .min_h_6()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .hover(|row| row.text_color(palette.text))
      .child(Self::work_tile(id, mark, Some(open), palette.surface_alt))
  }

  /// What a call was asked, set in the code font under its line.
  fn call_detail(text: String, cx: &App) -> Div {
    div().pl_1().pt_1().font_family(cx.theme().mono_font_family.clone()).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground).child(text)
  }

  /// Folds or unfolds the group or thought at `at`.
  fn toggle_fold(&mut self, at: usize, cx: &mut Context<Self>) {
    // Unfolding must not push its own line out of sight.
    self.list.pause_following_tail();
    if !self.open_thoughts.insert(at) {
      self.open_thoughts.remove(&at);
    }
    cx.notify();
  }

  /// What the assistant thought, inside an unfolded group: its first line, unfolding to all of it.
  fn render_thought(&self, at: usize, text: String, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let open = self.open_thoughts.contains(&at);
    // The preview is plain text, so the marks of a heading or of bold words are left out.
    let first = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let preview = first.trim_start_matches(['#', ' ']).replace("**", "");
    let mark = Icon::empty().path("icons/brain.svg").size_3().into_any_element();
    let head = Self::fold_line(SharedString::from(format!("chat-thought-{at}")), mark, open, cx)
      .aria_label(tr("turnsThought"))
      .child(div().flex_1().min_w_0().truncate().child(if open { tr("turnsThought").to_string() } else { preview }))
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(at, cx)));
    v_flex()
      .gap_1()
      .child(head)
      .when(open, |column| column.child(div().pl_7().text_size(FONT_SIZE_SM).text_color(muted).child(text)))
      .into_any_element()
  }

  /// The line at the end of running work while no tool runs and nothing is being written. A thought that arrives under a
  /// title of its own, a line in bold, names what is being thought about; the rest of it is not shown while it arrives.
  fn render_thinking(&self, cx: &App) -> AnyElement {
    let title = self.conversation.pondering.lines().rev().find_map(|line| line.trim().strip_prefix("**")?.strip_suffix("**"));
    let words = title.map_or_else(|| tr("commonThinking").to_string(), str::to_string);
    let dots = thinking_dots("chat-thinking-dots", cx.theme().muted_foreground).into_any_element();
    let line = h_flex()
      .min_h_6()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .child(Self::work_tile("chat-thinking".into(), dots, None, colors(cx).surface_alt))
      .child(working_text(words));
    Self::hung(line, cx).into_any_element()
  }

  /// The words of one tool call. What the assistant said a command is for stands alone; else a verb says what was done, followed
  /// by what it was done to, fainter than the verb.
  fn tool_words(&self, id: &str, name: &str, summary: &str, running: bool) -> Div {
    let words = h_flex().flex_1().min_w_0().gap_1p5().items_center();
    if let Some(about) = self.conversation.about.get(id) {
      let about = about.clone();
      return words.child(div().min_w_0().truncate().map(|line| match running {
        true => line.child(working_text(about)),
        false => line.child(about),
      }));
    }
    let verb = tool_steps::verb(name, running);
    let target = tool_steps::target(name, summary, &self.conversation.folder);
    words
      .child(div().flex_none().map(|line| match running {
        true => line.child(working_text(verb)),
        false => line.child(verb),
      }))
      .child(div().min_w_0().truncate().opacity(0.7).child(target))
  }

  /// The button after the actions of an answer: when it was given, asking again and, for the last one, going on in a new thread.
  fn answer_menu(&self, answered: usize, replied: u64, asked: Option<usize>, last: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let chat = cx.entity().downgrade();
    // Asking again is sending, which a running turn does not take.
    let working = self.conversation.working;
    // The time starts the menu as its heading, so its first letter is a capital.
    let mut when = said_at(replied).0;
    if let Some(first) = when.get_mut(..1) {
      first.make_ascii_uppercase();
    }
    Button::new(SharedString::from(format!("chat-more-{answered}")))
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/ellipsis.svg"))
      .tooltip(tr("commonMore"))
      .native_dropdown_menu(move |menu, _, _| {
        let retry = asked.map(|asked| {
          let chat = chat.clone();
          PopupMenuItem::new(tr("commonTryAgain")).icon(Icon::empty().path("icons/rotate-cw.svg")).disabled(working).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |chat, cx| {
              let Some(Item::User { text, .. }) = chat.conversation.items.get(asked) else { return };
              let message = text.clone();
              // Asking again is sending, so the list goes to where the new turn is.
              chat.stick_to_end();
              chat.take_up_choices(cx);
              chat.send(message, cx)
            });
          })
        });
        // A new thread is given the whole of this one, so only its last answer is a place to branch from.
        let branch = last.then(|| {
          let chat = chat.clone();
          PopupMenuItem::new(tr("turnsBranchInNewThread")).icon(Icon::empty().path("icons/git-fork.svg")).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |_, cx| cx.emit(ChatEvent::Branch));
          })
        });
        let menu = menu.label(when.clone());
        let menu = retry.into_iter().fold(menu, |menu, row| menu.item(row));
        branch.into_iter().fold(menu, |menu, row| menu.item(row))
      })
  }

  /// A group of tools and the thoughts between them, on one line: what runs now, else what one call did, else a summary by
  /// kind. It unfolds to what one call was asked, or to a line for each step. Thoughts with no tool among them say nothing.
  fn render_steps(&self, steps: &[(usize, &Item)], running: Option<usize>, cx: &mut Context<Self>) -> Option<AnyElement> {
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    // The first tool names the group, so that what is unfolded stays so while more steps arrive.
    let at = steps.iter().find(|(_, item)| matches!(item, Item::Tool { .. }))?.0;
    let toggled = self.open_thoughts.contains(&at);
    let calls: Vec<(&str, &str, &str, bool)> = steps
      .iter()
      .filter_map(|(_, item)| match item {
        Item::Tool { id, name, summary, failed, .. } => Some((id.as_str(), name.as_str(), summary.as_str(), *failed)),
        _ => None,
      })
      .collect();
    let active = steps.iter().find_map(|&(index, item)| match item {
      Item::Tool { id, name, summary, .. } if running == Some(index) => Some((id.as_str(), name.as_str(), summary.as_str())),
      _ => None,
    });
    let failed = calls.iter().filter(|call| call.3).count();
    let id = SharedString::from(format!("chat-tools-{at}"));
    // Several calls of the group the turn is at are listed as they come, until the user folds them. Between two calls none runs, so
    // this goes by the place of the group and not by what runs, which would make the list come and go.
    let live = calls.len() > 1 && self.conversation.working && steps.last().is_some_and(|(last, _)| last + 1 >= self.conversation.items.len());
    let open = toggled != live;
    let icon = |path: &'static str| Icon::empty().path(path).size_3().into_any_element();
    let phrase = |name: &str, running: bool| {
      let words = tool_steps::phrase(name, running);
      div().min_w_0().truncate().map(|line| match running {
        true => line.child(working_text(words)),
        false => line.child(words),
      })
    };
    let head = match (active, calls.as_slice()) {
      _ if live => {
        let dots = thinking_dots("chat-step-dots", muted).into_any_element();
        let words = match calls.iter().all(|call| ToolKind::of(call.1) == ToolKind::Command) {
          true => trf("turnsRunningCommands", &[&calls.len()]),
          false => trf("turnsRunningSteps", &[&calls.len()]),
        };
        Self::fold_line(id.clone(), dots, open, cx).aria_label(words.clone()).child(working_text(words))
      }
      (Some((_, name, summary)), _) => {
        // The dots say that it is still at work.
        let dots = thinking_dots("chat-step-dots", muted).into_any_element();
        Self::fold_line(id.clone(), dots, open, cx)
          .aria_label(trf("turnsSummary", &[&(tool_steps::verb(name, true)), &summary]))
          .child(phrase(name, true))
      }
      (None, &[(_, name, summary, _)]) => Self::fold_line(id.clone(), icon(ToolKind::of(name).icon()), open, cx)
        .aria_label(trf("turnsSummary", &[&(tool_steps::verb(name, false)), &summary]))
        .child(phrase(name, false))
        .when(failed > 0, |row| row.child(div().flex_none().text_color(danger).child(tr("commonFailed")))),
      (None, _) => {
        let (mark, words) = tool_steps::group(&calls.iter().map(|call| (call.1, call.2)).collect::<Vec<_>>());
        Self::fold_line(id.clone(), icon(mark), open, cx)
          .aria_label(words.clone())
          .child(div().min_w_0().truncate().child(words))
          .when(failed > 0, |row| row.child(div().flex_none().text_color(danger).child(trf("turnsFailedFailed", &[&failed]))))
      }
    }
    .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(at, cx)));
    // What runs now shows what it was asked without being unfolded, on one line.
    let running_detail = active.filter(|_| !open).and_then(|(_, name, summary)| {
      let target = tool_steps::target(name, summary.lines().next().unwrap_or_default(), &self.conversation.folder);
      (!target.is_empty()).then(|| Self::hung(Self::call_detail(target, cx).truncate(), cx))
    });
    let details = open.then(|| {
      // One call is already said by the line above, so only what it was asked is left to show, after any thoughts.
      let alone = calls.len() == 1;
      let mut rows: Vec<AnyElement> = Vec::new();
      // A long group lists its newest calls; the earlier ones, with the thoughts between them, stand behind one row.
      let hidden = calls.len().saturating_sub(SHOWN_CALLS);
      let mut from = 0;
      if hidden > 0 {
        let earlier = self.open_thoughts.contains(&(at + EARLIER_FOLD));
        if !earlier {
          let tools = steps.iter().enumerate().filter(|(_, (_, item))| matches!(item, Item::Tool { .. }));
          from = tools.map(|(position, _)| position).nth(hidden).unwrap_or_default();
        }
        let commands = calls[..hidden].iter().all(|call| ToolKind::of(call.1) == ToolKind::Command);
        rows.push(Self::earlier_calls(at, hidden, commands, earlier, cx));
      }
      for &(index, item) in &steps[from..] {
        match item {
          Item::Thought { text } => rows.push(self.render_thought(index, text.clone(), cx)),
          Item::Tool { summary, .. } if alone => rows.push(Self::call_detail(summary.to_string(), cx).into_any_element()),
          Item::Tool { id, name, summary, failed, .. } => rows.push(self.render_call(index, id, name, summary, *failed, running == Some(index), cx)),
          _ => {}
        }
      }
      // One call has one thing under it; several hang from a line of their own, each by its own corner.
      match alone {
        true => Self::hung(v_flex().gap_1().children(rows), cx),
        false => Self::tree(rows, cx),
      }
    });
    // The line is named for the tests: what runs now as such, else by the place of its group.
    let named = match active {
      Some(_) => SharedString::from("chat-running"),
      None => SharedString::from(format!("chat-group-{at}")),
    };
    let head = div().id(named).test_support().child(head);
    // The details hang under the tile of the line, which itself hangs under the tile of the turn.
    let column = v_flex().child(head).child(v_flex().children(running_detail).children(details));
    Some(Self::hung(column, cx).into_any_element())
  }

  /// The bordered row over the newest calls of a long group, which shows the `hidden` earlier ones and takes them away again.
  fn earlier_calls(at: usize, hidden: usize, commands: bool, open: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let words = match (open, commands) {
      (true, _) => tr("turnsShowFewerSteps").to_string(),
      (false, true) => trn(hidden, "turnsMoreCommand", "turnsMoreCommands"),
      (false, false) => trn(hidden, "turnsMoreStep", "turnsMoreSteps"),
    };
    let row = h_flex()
      .id(SharedString::from(format!("chat-earlier-{at}")))
      .test_support()
      .keyboard_row(cx)
      .min_h_6()
      .px_2()
      .gap_1p5()
      .items_center()
      .border_1()
      .border_color(palette.border)
      .rounded_md()
      .cursor_pointer()
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .hover(|row| row.text_color(palette.text))
      .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size_3())
      .child(words)
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(at + EARLIER_FOLD, cx)));
    // Only as wide as its words.
    h_flex().pb_1().child(row).into_any_element()
  }

  /// One call in the list of a group: what it is for and what it touches, or else the command itself. A click shows all it was asked.
  #[allow(clippy::too_many_arguments)]
  fn render_call(&self, at: usize, call: &str, name: &str, summary: &str, failed: bool, running: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let key = at + ROW_FOLD;
    let open = self.open_thoughts.contains(&key);
    let id = SharedString::from(format!("chat-call-{at}"));
    // A command nobody described speaks for itself, in the code font.
    let bare = ToolKind::of(name) == ToolKind::Command && !self.conversation.about.contains_key(call);
    let words = match bare {
      true => div().min_w_0().truncate().font_family(cx.theme().mono_font_family.clone()).child(tool_steps::target(
        name,
        summary.lines().next().unwrap_or_default(),
        &self.conversation.folder,
      )),
      false => self.tool_words(call, name, summary, running).flex_initial(),
    };
    let chips = if bare { Vec::new() } else { tool_steps::chips(name, summary) };
    let chips = chips.into_iter().map(|chip| {
      let file = chip.contains('.').then(|| crate::file_icons::render(Path::new(&chip), cx));
      h_flex()
        .flex_none()
        .max_w_32()
        .gap_1()
        .px_1p5()
        .items_center()
        .rounded_md()
        .bg(palette.surface_alt)
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .children(file)
        .child(div().min_w_0().truncate().child(chip))
    });
    let head = h_flex()
      .id(id.clone())
      .test_support()
      .group(id.clone())
      .keyboard_row(cx)
      .min_h_6()
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .text_size(FONT_SIZE_SM)
      .text_color(if failed { cx.theme().danger } else { muted })
      .hover(|row| row.text_color(palette.text))
      .child(words)
      .children(chips)
      .child(div().flex_1())
      // A described call always shows that there is more; the bare command only under the pointer.
      .child(
        div()
          .flex_none()
          .when(bare && !open, |arrow| arrow.opacity(0.).group_hover(id, |arrow| arrow.opacity(1.)))
          .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3()),
      )
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(key, cx)));
    v_flex().child(head).when(open, |column| column.child(Self::call_detail(summary.to_string(), cx))).into_any_element()
  }

  /// Rows hung from one line: each is tied to it by a corner, and the line goes on past all but the last.
  fn tree(rows: Vec<AnyElement>, cx: &App) -> Div {
    let line = colors(cx).border;
    let last = rows.len().saturating_sub(1);
    v_flex().w_full().children(rows.into_iter().enumerate().map(|(at, row)| {
      let corner = div().flex_none().w_full().h_3().border_l_1().border_b_1().rounded_bl_md().border_color(line);
      let rest = div().flex_1().w_full().when(at < last, |rest| rest.border_l_1().border_color(line));
      h_flex()
        .w_full()
        .items_stretch()
        .child(v_flex().flex_none().ml(rems(0.625)).mr_2().w_2p5().child(corner).child(rest))
        .child(div().flex_1().min_w_0().child(row))
    }))
  }

  /// Whether the work of a finished turn shows: the preference says how turns start, and a click on one turns that one around.
  pub(super) fn turn_is_open(&self, turn: usize, cx: &App) -> bool {
    self.settings.read(cx).preferences.expand_tool_steps != self.open_turns.contains(&turn)
  }

  /// Folds or unfolds the work of the turn that starts at `turn`.
  fn toggle_turn(&mut self, turn: usize, cx: &mut Context<Self>) {
    // Unfolding must not push its own line out of sight.
    self.list.pause_following_tail();
    // Inserting reports whether the work was folded; if it was not, this click folds it again.
    if !self.open_turns.insert(turn) {
      self.open_turns.remove(&turn);
    }
    self.rows.refold(turn);
    cx.notify();
  }

  /// The line over the work of a turn: the assistant's logo, its model and how long it has been working, or how long it worked,
  /// which unfolds what it did on the way.
  fn render_work(&self, turn: usize, asked_at: u64, took: Option<u64>, working: bool, folds: bool, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let assistant = self.assistant(cx);
    let logo = assistant.as_ref().and_then(|assistant| assistant.icon.clone());
    // Until the assistant has said which model answers, its own name stands in.
    let model = Some(model_name(&self.conversation.reported_model))
      .filter(|model| !model.is_empty())
      .or_else(|| assistant.map(|assistant| assistant.name.clone()))
      .unwrap_or_else(|| tr("sessionAssistant").to_string());
    let title = match (working, took) {
      // Until the assistant shows that it has the message, the line says where the message is instead.
      (true, _) => match self.on_its_way() {
        Some(state) => format!("{model} · {state}"),
        None => trf("turnsModelWorking", &[&model, &now().saturating_sub(asked_at)]),
      },
      (false, Some(seconds)) => trf("turnsModelWorked", &[&model, &seconds]),
      (false, None) => trf("turnsModelStopped", &[&model]),
    };
    let unfolds = !working && folds;
    let id = SharedString::from(format!("chat-work-{turn}"));
    let mark = crate::model_card::agent_icon(logo.as_deref(), cx).size_3().into_any_element();
    let arrow = unfolds.then(|| self.turn_is_open(turn, cx));
    h_flex()
      .id(id.clone())
      .group(id.clone())
      .test_support()
      .min_h_6()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .text_color(muted)
      .child(Self::work_tile(id, mark, arrow, cx.theme().warning.opacity(0.2)))
      .child(match working {
        true => working_text(title.clone()).into_any_element(),
        false => div().min_w_0().truncate().child(title.clone()).into_any_element(),
      })
      .when(unfolds, |row| {
        let text = colors(cx).text;
        row
          .keyboard_row(cx)
          .aria_label(title)
          .rounded_md()
          .cursor_pointer()
          .hover(|row| row.text_color(text))
          .on_click(cx.listener(move |this, _, _, cx| this.toggle_turn(turn, cx)))
      })
      .into_any_element()
  }

  /// Replying puts the quoted words above the box; the next message quotes them.
  fn reply_button(&self, id: String, quoted: impl Fn(&Self) -> String + 'static, tooltip: &'static str, cx: &mut Context<Self>) -> Button {
    Button::new(SharedString::from(id)).ghost().xsmall().icon(Icon::empty().path("icons/reply.svg")).tooltip(tooltip).on_click(cx.listener(
      move |this, _, window, cx| {
        this.replying = Some(quoted(this));
        this.focus(window, cx);
        cx.notify();
      },
    ))
  }

  /// The pictures and videos of a sent message as one rounded block: a single one is the largest tile, several sit side by side in rows of two
  /// or three. Each comes with its place among all attachments, which is the number of its mark.
  pub(super) fn render_gallery(&self, at: usize, media: Vec<(usize, PathBuf)>, numbered: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
    if media.is_empty() {
      return None;
    }
    let palette = colors(cx);
    // The tile size follows the count, so that the block keeps a similar width however many were sent.
    let columns = match media.len() {
      1 => 1,
      2..=4 => 2,
      _ => 3,
    };
    let (width, height) = match columns {
      // A single one stays narrower than the block of several, so that it does not take over the conversation.
      1 => (GALLERY_WIDTH * 0.75, GALLERY_WIDTH * 0.5),
      2 => (GALLERY_WIDTH / 2., GALLERY_WIDTH * 0.35),
      _ => (GALLERY_WIDTH / 3., GALLERY_WIDTH * 0.3),
    };
    let rows: Vec<AnyElement> = media
      .chunks(columns)
      .enumerate()
      .map(|(row, chunk)| {
        let tiles = chunk.iter().map(|(index, path)| {
          let open = self.open_attachment(path.clone(), cx);
          let number = numbered.then(|| crate::attachment_view::number_badge(index + 1));
          // The block draws the border and the corners, so the cards have none of their own and take the size of their place.
          let media = AttachmentMedia::new()
            .aspect_ratio(width / height)
            .rounded_none()
            .child(crate::attachment_view::Preview::new(path.clone()).framed())
            .when_some(number, |media, number| media.overlay(number));
          let card = Attachment::new()
            .id(SharedString::from(format!("chat-sent-media-{at}-{}", path.display())))
            .axis(Axis::Vertical)
            .w(rems(width))
            .h(rems(height))
            .border_0()
            .rounded_none()
            .media(media)
            .on_click(move |event, window, cx| open(event, window, cx));
          let tile =
            div().id(SharedString::from(format!("chat-sent-{at}-{}", path.display()))).test_support().flex_none().cursor_pointer().child(card);
          self.with_picture_menu(tile, path, true, cx)
        });
        h_flex().id(SharedString::from(format!("chat-sent-{at}-row-{row}"))).gap_px().bg(palette.border).children(tiles).into_any_element()
      })
      .collect();
    // The hairlines between the tiles are the block's own border color showing through the gaps.
    Some(
      v_flex().gap_px().rounded_md().overflow_hidden().border_1().border_color(palette.border).bg(palette.border).children(rows).into_any_element(),
    )
  }
}
