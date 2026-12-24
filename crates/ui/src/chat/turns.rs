//! The transcript: each message, answer, thought and the work between them.

use super::*;
use crate::attachment_marks::Kind;
use crate::components::KeyboardStop as _;
use crate::menu::{MenuButton as _, MenuOnRightClick as _};
use crate::strings::{tr, trf, trn};
use crate::tool_steps::{self, ToolKind};
use gpui_kit::component::shimmer::ShimmerText;

/// One round of the dots that say the assistant is busy.
pub(super) const DOTS_CYCLE: Duration = Duration::from_millis(900);

/// How many of the latest steps of running work stay in sight; the earlier ones fold, so that a long turn does not fill the screen.
const LIVE_STEPS: usize = 6;

/// Nine small dots that light up in turn while the assistant is busy.
pub(super) fn thinking_dots(id: &'static str, color: Hsla) -> impl IntoElement {
  div().flex_none().size_3().with_animation(id, Animation::new(DOTS_CYCLE).repeat(), move |grid, delta| {
    let rows = (0..3).map(|row| {
      let dots = (0..3).map(|column| {
        // The light runs along the diagonals.
        let phase = (delta - (row + column) as f32 / 6.).rem_euclid(1.);
        div().size(rems(0.1875)).rounded_full().bg(color.opacity(0.25 + 0.75 * (1. - phase)))
      });
      h_flex().justify_between().children(dots)
    });
    grid.child(v_flex().size_full().justify_between().children(rows))
  })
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
    Ok(0) => trf("today at {time}", &[&time]),
    Ok(1) => trf("yesterday at {time}", &[&time]),
    _ if moment.year() == today.year() => trf("{} at {time}", &[&(moment.strftime("%-d %b")), &time]),
    _ => trf("{} at {time}", &[&(moment.strftime("%-d %b %Y")), &time]),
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

/// One part of the work of a turn, told apart by the room it needs around it.
enum Step {
  /// A quiet line, such as a thought or a group of tools.
  Line(AnyElement),
  /// Something the assistant wrote.
  Text(AnyElement),
}

/// The parts of the work as children of the turn. Lines that follow each other become one close list; the turn's wider gap is
/// left for what the assistant wrote, which would be hard to read without it.
fn spaced(work: Vec<Step>) -> Vec<AnyElement> {
  let list = |lines: Vec<AnyElement>| v_flex().gap_1().children(lines).into_any_element();
  let mut shown = Vec::new();
  let mut lines = Vec::new();
  for step in work {
    match step {
      Step::Line(line) => lines.push(line),
      Step::Text(text) => {
        // Text ends the list before it.
        if !lines.is_empty() {
          shown.push(list(std::mem::take(&mut lines)));
        }
        shown.push(text);
      }
    }
  }
  if !lines.is_empty() {
    shown.push(list(lines));
  }
  shown
}

impl Chat {
  /// A button that copies a message; a check stands in its place for a moment, as in the Git panel.
  pub(super) fn copy_button(&self, id: String, text: String, cx: &mut Context<Self>) -> Button {
    let id = SharedString::from(id);
    let copied = self.copied.as_ref() == Some(&id);
    let pressed = id.clone();
    Button::new(id)
      .ghost()
      .xsmall()
      .icon(Icon::empty().path(if copied { "icons/check.svg" } else { "icons/copy.svg" }))
      .tooltip(if copied { tr("Copied") } else { tr("Copy") })
      .on_click(cx.listener(move |this, _, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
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

  /// Text of the assistant. Pictures are not fetched: a reply must not make the app contact an address. A finished selection is
  /// offered for quoting, and a right click has the menu of selected text.
  pub(super) fn markdown(id: String, text: String, cx: &mut Context<Self>) -> impl IntoElement {
    let chat = cx.entity().downgrade();
    // The Kit's base view: the component one does not report what is selected.
    let view = gpui_kit::base::TextView::markdown(SharedString::from(id.clone()), text)
      .selectable(true)
      .image_source(|_| ImageSource::Resource(Resource::Path(PathBuf::new().into())))
      .on_selection_change(move |selection, _, cx| {
        let selected = selection.filter(|found| !found.text.is_empty()).and_then(|found| Some((found.text.clone(), found.position?)));
        let _ = chat.update(cx, |chat, cx| {
          chat.selected = selected;
          cx.notify();
        });
      });
    div().id(SharedString::from(format!("{id}-menu"))).child(view).native_context_menu(
      |menu, _, _| {
        // An answer is only read, so cutting and pasting are shown but not offered.
        menu
          .item(PopupMenuItem::new(tr("Cut")).action(Box::new(Cut)).disabled(true))
          .item(PopupMenuItem::new(tr("Copy")).action(Box::new(Copy)))
          .item(PopupMenuItem::new(tr("Paste")).action(Box::new(Paste)).disabled(true))
          .item(PopupMenuItem::new(tr("Select All")).action(Box::new(SelectAll)))
      },
      cx,
    )
  }

  /// One turn: what the user said, what the assistant did and answered.
  pub(super) fn render_turn(&self, start: usize, items: &[Item], last: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let muted = cx.theme().muted_foreground;
    let working = last && self.conversation.working;
    let took = items.iter().find_map(|item| match item {
      Item::Worked { milliseconds } => Some(*milliseconds / 1000),
      _ => None,
    });
    // Once the turn is over, its last reply is the answer and stays; everything before it folds under "Worked for".
    let answer_at = (!working).then(|| items.iter().rposition(|item| matches!(item, Item::Reply { .. }))).flatten();
    let open = working || self.open_turns.contains(&start);
    let mut shown: Vec<AnyElement> = Vec::new();
    // What happened on the way, the answer's text, and the actions under them.
    let mut work: Vec<Step> = Vec::new();
    let mut answer: Vec<AnyElement> = Vec::new();
    let mut replies = String::new();
    let mut answered = 0;
    let mut replied = 0;
    let mut asked: Option<String> = None;
    let mut asked_at = 0;
    // Tools used one after the other are one group, named by the index of the first.
    let mut tools: Vec<&Item> = Vec::new();
    let mut tools_at = start;
    // The tool that runs now has a line of its own at the end of the work, so it is not counted with those that are done.
    let running = working.then(|| items.iter().rposition(|item| matches!(item, Item::Tool { output: None, .. }))).flatten();
    for (offset, item) in items.iter().enumerate() {
      let at = start + offset;
      // Anything else ends a run of tools.
      if !matches!(item, Item::Tool { .. } | Item::Worked { .. }) && !tools.is_empty() {
        work.push(Step::Line(self.render_tools(tools_at, &std::mem::take(&mut tools), cx)));
      }
      match item {
        Item::User { text, at: when } => {
          asked = Some(text.clone());
          asked_at = *when;
          // What is attached to the message shows above its text instead of as `@path` words.
          let (attached, words) = split_attachments(text, &self.conversation.folder);
          let numbered = !crate::attachment_marks::find(&words).is_empty();
          let (media, others): (Vec<_>, Vec<_>) =
            attached.iter().cloned().enumerate().partition(|(_, path)| matches!(Kind::of(path), Kind::Image | Kind::Video));
          let gallery = self.render_gallery(at, media, numbered, cx);
          // Files and folders are only their icons, so they are small tiles in a row of their own.
          let tiles: Vec<_> = others
            .into_iter()
            .map(|(index, path)| {
              let open = self.open_attachment(path.clone(), cx);
              crate::attachment_view::tile(&format!("chat-sent-{at}"), &path, numbered.then_some(index + 1), None, Some(open), cx)
            })
            .collect();
          // A reply quotes the words; a message of attachments alone is named by their marks.
          let quoted = match words.is_empty() {
            true => {
              attached.iter().enumerate().map(|(index, path)| crate::attachment_marks::mark(Kind::of(path), index + 1)).collect::<Vec<_>>().join(" ")
            }
            false => words.clone(),
          };
          let reply = self.reply_button(format!("chat-reply-own-{at}"), quoted, tr("Reply to this message"), cx);
          // Only the last message can be taken back, and only while nothing waits behind it.
          let undo = (self.later.is_empty() && self.conversation.withdrawable() == Some(at)).then(|| {
            Button::new(SharedString::from(format!("chat-undo-{at}")))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/undo-2.svg"))
              .tooltip(tr("Undo send"))
              .on_click(cx.listener(|this, _, window, cx| this.withdraw(window, cx)))
          });
          let edit = Button::new(SharedString::from(format!("chat-edit-{at}")))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .tooltip(tr("Edit and send again"))
            .on_click(cx.listener(move |this, _, window, cx| this.start_edit(at, window, cx)));
          // Only where the files were saved before the message, and not under a running turn.
          let restore = (!self.conversation.working && self.conversation.checkpoints.contains(&at)).then(|| {
            Button::new(SharedString::from(format!("chat-restore-{at}")))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/rotate-ccw.svg"))
              .tooltip(tr("Restore files to before this message"))
              .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Restore(at))))
          });
          // While the message is being changed, the box for that stands in its place.
          if let Some(editor) = self.render_edit(at, cx) {
            shown.push(editor);
            continue;
          }
          let group = SharedString::from(format!("chat-message-{at}"));
          shown.push(
            v_flex()
              .id(group.clone())
              .group(group.clone())
              .items_end()
              .gap_1()
              // Pictures and videos are a block of their own above the text bubble, so that many of them sit side by side.
              .children(gallery)
              .when(!tiles.is_empty(), |column| column.child(h_flex().gap_2().flex_wrap().justify_end().children(tiles)))
              .when(!words.is_empty(), |column| {
                column.child(div().max_w(rems(32.)).px_4().py_2p5().rounded_md().bg(cx.theme().primary.opacity(0.14)).child(
                  v_flex().gap_1p5().children(cite::parts(&words).into_iter().enumerate().map(|(index, part)| {
                    match part {
                      cite::Part::Words(words) => crate::attachment_view::marked_words(format!("chat-words-{at}-{index}"), words, &attached, cx),
                      // A quote is a quiet line of its own above the words about it.
                      cite::Part::Quote(quote) => div()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().foreground.opacity(0.08))
                        .text_size(FONT_SIZE_SM)
                        .text_color(muted)
                        .truncate()
                        .child(quote.split_whitespace().collect::<Vec<_>>().join(" "))
                        .into_any_element(),
                    }
                  })),
                ))
              })
              // Out of sight until the message is pointed at. They keep their room, so that nothing moves when they show.
              .child(
                h_flex()
                  .gap_0p5()
                  .items_center()
                  .text_color(muted)
                  .opacity(0.)
                  .group_hover(group, |row| row.opacity(1.))
                  .child(div().pr_1().child(said(format!("chat-said-{at}"), *when, cx)))
                  .child(self.copy_button(format!("chat-copy-{at}"), text.clone(), cx))
                  .child(edit)
                  .child(reply)
                  .children(restore)
                  .children(undo),
              )
              .into_any_element(),
          );
        }
        Item::Thought { text } => work.push(Step::Line(self.render_thought(at, text.clone(), false, cx))),
        Item::Reply { text, at: when } => {
          replied = *when;
          replies.push_str(text);
          replies.push_str("\n\n");
          answered = at;
          let view = Self::markdown(format!("chat-reply-{at}"), text.clone(), cx).into_any_element();
          match answer_at == Some(offset) {
            true => answer.push(view),
            false => work.push(Step::Text(view)),
          }
        }
        Item::Notice { text } => answer.push(div().text_color(cx.theme().danger).child(text.clone()).into_any_element()),
        Item::Tool { .. } if running == Some(offset) => {}
        Item::Tool { .. } => {
          if tools.is_empty() {
            tools_at = at;
          }
          tools.push(item);
        }
        Item::Worked { .. } => {}
      }
    }
    if !tools.is_empty() {
      work.push(Step::Line(self.render_tools(tools_at, &tools, cx)));
    }
    if working && !self.conversation.pondering.is_empty() {
      work.push(Step::Line(self.render_thought(start, self.conversation.pondering.clone(), true, cx)));
    }
    if working && !self.conversation.writing.is_empty() {
      work.push(Step::Text(Self::markdown(format!("chat-writing-{start}"), self.conversation.writing.clone(), cx).into_any_element()));
    }
    // What runs now is said last; with nothing running and nothing arriving, the assistant is thinking.
    if let Some(Item::Tool { id, name, summary, .. }) = running.map(|offset| &items[offset]) {
      work.push(Step::Line(self.render_running(id, name, summary, cx)));
    } else if working && self.conversation.writing.is_empty() && self.conversation.pondering.is_empty() {
      work.push(Step::Line(self.render_thinking()));
    }
    if !working && !replies.is_empty() {
      let reply = self.reply_button(format!("chat-reply-to-{answered}"), replies.trim_end().to_string(), tr("Reply to this response"), cx);
      // Every answer keeps its actions in sight, but faint; what is used less is behind the last button.
      answer.push(
        h_flex()
          .gap_0p5()
          .items_center()
          .text_color(muted)
          .opacity(0.6)
          .hover(|row| row.opacity(1.))
          .child(self.copy_button(format!("chat-copy-{answered}"), replies.trim_end().to_string(), cx))
          .child(reply)
          .child(self.answer_menu(answered, replied, asked, last, cx))
          .into_any_element(),
      );
    }
    // The work first, under its own line, then the answer.
    if working || took.is_some() || !work.is_empty() {
      shown.push(self.render_work(start, asked_at, replied, took, working, !work.is_empty(), cx));
    }
    // Running work shows only its latest steps unless the user asked for the earlier ones. A finished turn that was unfolded
    // shows all of them. Both use `open_turns`, so what was unfolded while running stays unfolded afterwards.
    if working && work.len() > LIVE_STEPS {
      let earlier = work.len() - LIVE_STEPS;
      let unfolded = self.open_turns.contains(&start);
      if !unfolded {
        work.drain(..earlier);
      }
      work.insert(0, Step::Line(self.render_earlier(start, earlier, unfolded, cx)));
    }
    if open {
      shown.extend(spaced(work));
    }
    if !answer.is_empty() {
      shown.push(v_flex().id(SharedString::from(format!("chat-answer-{start}"))).gap_3().children(answer).into_any_element());
    }
    // What the turn changed, once it is over.
    let written = written_in(items, &self.conversation.folder);
    if !working && !written.is_empty() {
      shown.push(self.render_written(start, written, cx));
    }
    shown
  }

  /// A quiet line that can be unfolded: a mark, words and, when pointed at, a fill. The caller says what a click does.
  fn fold_line(id: SharedString, icon: &'static str, cx: &App) -> Stateful<Div> {
    let palette = colors(cx);
    h_flex()
      .id(id)
      .keyboard_row(cx)
      .min_h_6()
      // Pulled out by its own padding, so that its mark lines up with the answer and the fill reaches past it.
      .px_1p5()
      .ml(rems(-0.375))
      .gap_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .child(Icon::empty().path(icon).size_3p5().flex_none())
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

  /// What the assistant thought: its first line, unfolding to all of it. While it arrives (`live`) all of it shows.
  pub(super) fn render_thought(&self, at: usize, text: String, live: bool, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let open = live || self.open_thoughts.contains(&at);
    // The preview is plain text, so the marks of a heading or of bold words are left out.
    let first = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let preview = first.trim_start_matches(['#', ' ']).replace("**", "");
    let head = Self::fold_line(SharedString::from(format!("chat-thought-{at}")), "icons/brain.svg", cx)
      .aria_label(tr("Thought"))
      .child(div().flex_1().min_w_0().truncate().child(if open { tr("Thought").to_string() } else { preview }))
      .when(!live, |row| row.on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(at, cx))));
    v_flex()
      .gap_1()
      .child(head)
      .when(open, |column| column.child(div().pl(rems(1.375)).text_size(FONT_SIZE_SM).text_color(muted).child(text)))
      .into_any_element()
  }

  /// The line at the end of running work, while nothing is being written.
  fn render_thinking(&self) -> AnyElement {
    h_flex().min_h_6().items_center().text_size(FONT_SIZE_SM).child(ShimmerText::new(tr("Thinking"))).into_any_element()
  }

  /// The words of one tool call. What the assistant said a command is for stands alone; else a verb says what was done, followed
  /// by what it was done to, with commands and patterns in the code font.
  fn tool_words(&self, id: &str, name: &str, summary: &str, running: bool, cx: &App) -> Div {
    let words = h_flex().flex_1().min_w_0().gap_1p5().items_center();
    if let Some(about) = self.conversation.about.get(id) {
      let about = about.clone();
      return words.child(div().min_w_0().truncate().map(|line| match running {
        true => line.child(ShimmerText::new(about)),
        false => line.child(about),
      }));
    }
    let verb = tool_steps::verb(name, running);
    let target = tool_steps::target(name, summary, &self.conversation.folder);
    let code = matches!(ToolKind::of(name), ToolKind::Command | ToolKind::Search);
    words
      .child(div().flex_none().font_weight(FontWeight::MEDIUM).map(|line| match running {
        true => line.child(ShimmerText::new(verb)),
        false => line.child(verb),
      }))
      .child(div().min_w_0().truncate().when(code, |line| line.font_family(cx.theme().mono_font_family.clone())).child(target))
  }

  /// The tool that runs now, under the mark of its kind.
  fn render_running(&self, id: &str, name: &str, summary: &str, cx: &App) -> AnyElement {
    h_flex()
      .id("chat-running")
      .test_support()
      .min_h_6()
      .gap_2()
      .items_center()
      .text_size(FONT_SIZE_SM)
      .text_color(cx.theme().muted_foreground)
      .child(Icon::empty().path(ToolKind::of(name).icon()).size_3p5().flex_none())
      .child(self.tool_words(id, name, summary, true, cx))
      .into_any_element()
  }

  /// The button after the actions of an answer: when it was given, asking again and, for the last one, going on in a new thread.
  fn answer_menu(&self, answered: usize, replied: u64, asked: Option<String>, last: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let chat = cx.entity().downgrade();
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
      .tooltip(tr("More"))
      .native_dropdown_menu(move |menu, _, _| {
        let retry = asked.clone().map(|message| {
          let chat = chat.clone();
          PopupMenuItem::new(tr("Retry")).icon(Icon::empty().path("icons/rotate-cw.svg")).disabled(working).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |chat, cx| {
              // Asking again is sending, so the list goes to where the new turn is.
              chat.stick_to_end();
              chat.send(message.clone(), cx)
            });
          })
        });
        // A new thread is given the whole of this one, so only its last answer is a place to branch from.
        let branch = last.then(|| {
          let chat = chat.clone();
          PopupMenuItem::new(tr("Branch in new thread")).icon(Icon::empty().path("icons/git-fork.svg")).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |_, cx| cx.emit(ChatEvent::Branch));
          })
        });
        let menu = menu.label(when.clone());
        let menu = retry.into_iter().fold(menu, |menu, row| menu.item(row));
        branch.into_iter().fold(menu, |menu, row| menu.item(row))
      })
  }

  /// Tools used one after the other. One alone says what it did and unfolds to what it was asked; several are summed up by kind
  /// and unfold to a line each.
  pub(super) fn render_tools(&self, at: usize, tools: &[&Item], cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    let open = self.open_thoughts.contains(&at);
    let calls: Vec<(&str, &str, &str, bool)> = tools
      .iter()
      .filter_map(|item| match item {
        Item::Tool { id, name, summary, failed, .. } => Some((id.as_str(), name.as_str(), summary.as_str(), *failed)),
        _ => None,
      })
      .collect();
    let failed = calls.iter().filter(|call| call.3).count();
    let chevron = Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3().flex_none();
    let id = SharedString::from(format!("chat-tools-{at}"));
    let head = match calls.as_slice() {
      [(call, name, summary, _)] => Self::fold_line(id, ToolKind::of(name).icon(), cx)
        .aria_label(trf("{}: {summary}", &[&(tool_steps::verb(name, false)), &summary]))
        .child(self.tool_words(call, name, summary, false, cx).flex_initial())
        .when(failed > 0, |row| row.child(div().flex_none().text_color(danger).child(tr("Failed")))),
      _ => {
        let (icon, words) = tool_steps::group(&calls.iter().map(|call| (call.1, call.2)).collect::<Vec<_>>());
        Self::fold_line(id, icon, cx)
          .aria_label(words.clone())
          .child(div().min_w_0().truncate().child(words))
          .when(failed > 0, |row| row.child(div().flex_none().text_color(danger).child(trf("{failed} failed", &[&failed]))))
      }
    }
    .child(chevron)
    .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(at, cx)));
    let details = open.then(|| match calls.as_slice() {
      // The line above already says what one call did, so only what it was asked is left to show.
      [(_, _, summary, _)] => div()
        .ml(rems(1.375))
        .px_2p5()
        .py_1()
        .rounded_md()
        .bg(cx.theme().foreground.opacity(0.05))
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(FONT_SIZE_SM)
        .text_color(muted)
        .child(summary.to_string())
        .into_any_element(),
      _ => v_flex()
        .pl(rems(1.375))
        .children(calls.iter().map(|&(call, name, summary, failed)| {
          h_flex()
            .min_h_6()
            .gap_2()
            .items_center()
            .text_size(FONT_SIZE_SM)
            .text_color(if failed { danger } else { muted })
            .child(Icon::empty().path(ToolKind::of(name).icon()).size_3().flex_none())
            .child(self.tool_words(call, name, summary, false, cx))
        }))
        .into_any_element(),
    });
    v_flex().gap_1().child(head).children(details).into_any_element()
  }

  /// The line over the latest steps of running work: how many came before them, which it shows or folds again.
  fn render_earlier(&self, turn: usize, earlier: usize, unfolded: bool, cx: &mut Context<Self>) -> AnyElement {
    let what = match earlier {
      1 => tr("1 earlier step").to_string(),
      count => trf("{count} earlier steps", &[&count]),
    };
    let icon = if unfolded { "icons/chevron-down.svg" } else { "icons/chevron-right.svg" };
    Self::fold_line(SharedString::from(format!("chat-earlier-{turn}")), icon, cx)
      .aria_label(what.clone())
      .child(what)
      .on_click(cx.listener(move |this, _, _, cx| this.toggle_turn(turn, cx)))
      .into_any_element()
  }

  /// Folds or unfolds the work of the turn that starts at `turn`.
  fn toggle_turn(&mut self, turn: usize, cx: &mut Context<Self>) {
    // Unfolding must not push its own line out of sight.
    self.list.pause_following_tail();
    // Inserting reports whether the work was folded; if it was not, this click folds it again.
    if !self.open_turns.insert(turn) {
      self.open_turns.remove(&turn);
    }
    cx.notify();
  }

  /// The line over the work of a turn, ruled off below: how long it has been working, or how long it worked, which unfolds what it
  /// did on the way.
  #[allow(clippy::too_many_arguments)]
  pub(super) fn render_work(
    &self,
    turn: usize,
    asked_at: u64,
    replied_at: u64,
    took: Option<u64>,
    working: bool,
    folds: bool,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let open = self.open_turns.contains(&turn);
    let title = match (working, took) {
      (true, _) => trf("Working for {}s", &[&now().saturating_sub(asked_at)]),
      (false, Some(seconds)) => trf("Worked for {seconds}s", &[&seconds]),
      (false, None) => tr("Stopped").to_string(),
    };
    let header = h_flex()
      .id(SharedString::from(format!("chat-work-{turn}")))
      .test_support()
      .h_8()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .text_size(FONT_SIZE_SM)
      .text_color(muted)
      .child(title.clone())
      .when(!working && folds, |row| {
        row
          .keyboard_row(cx)
          .aria_label(title)
          .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3().flex_none())
          .cursor_pointer()
          .hover(|row| row.text_color(palette.text))
          .on_click(cx.listener(move |this, _, _, cx| this.toggle_turn(turn, cx)))
      })
      .child(div().flex_1())
      .children((!working && replied_at > 0).then(|| div().text_xs().child(said_at(replied_at).0)));
    header.into_any_element()
  }

  /// Replying puts the quoted words above the box; the next message quotes them.
  fn reply_button(&self, id: String, quoted: String, tooltip: &'static str, cx: &mut Context<Self>) -> Button {
    Button::new(SharedString::from(id)).ghost().xsmall().icon(Icon::empty().path("icons/reply.svg")).tooltip(tooltip).on_click(cx.listener(
      move |this, _, window, cx| {
        this.replying = Some(quoted.clone());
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
          div()
            .relative()
            .id(SharedString::from(format!("chat-sent-{at}-{}", path.display())))
            .test_support()
            .w(rems(width))
            .h(rems(height))
            .flex_none()
            .overflow_hidden()
            .cursor_pointer()
            .child(crate::attachment_view::Preview::new(path.clone()).framed())
            .children(number)
            .on_click(move |event, window, cx| open(event, window, cx))
        });
        h_flex().id(SharedString::from(format!("chat-sent-{at}-row-{row}"))).gap_px().bg(palette.border).children(tiles).into_any_element()
      })
      .collect();
    // The hairlines between the tiles are the block's own border color showing through the gaps.
    Some(
      v_flex().gap_px().rounded_md().overflow_hidden().border_1().border_color(palette.border).bg(palette.border).children(rows).into_any_element(),
    )
  }

  /// The files a turn wrote, under its answer: each opens, and the changes of the folder can be reviewed.
  pub(super) fn render_written(&self, turn: usize, files: Vec<PathBuf>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let heading = trn(files.len(), "{} file changed", "{} files changed");
    let rows = files.into_iter().map(|path| {
      let shown = path.strip_prefix(&self.conversation.folder).unwrap_or(&path).display().to_string();
      h_flex()
        .id(SharedString::from(format!("chat-written-{turn}-{}", path.display())))
        .h_7()
        .px_3()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path("icons/file.svg").size_3p5().flex_none().text_color(muted))
        .child(div().min_w_0().truncate().child(shown))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Open(path.clone()))))
    });
    let rows: Vec<_> = rows.collect();
    v_flex()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .overflow_hidden()
      .text_size(FONT_SIZE_SM)
      .child(
        h_flex()
          .h_8()
          .pl_3()
          .pr_1()
          .items_center()
          .justify_between()
          .bg(crate::theme::raised(palette.surface_alt, cx))
          .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
          .child(
            Button::new(SharedString::from(format!("chat-review-{turn}")))
              .ghost()
              .xsmall()
              .cursor_pointer()
              .label(tr("Review changes"))
              .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Review))),
          ),
      )
      .child(v_flex().py_1().children(rows))
      .into_any_element()
  }
}
