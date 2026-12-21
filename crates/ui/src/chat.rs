//! The screen of one conversation: the messages, the requests waiting for an answer, and the box the next message is written in.

mod summary;

use crate::{
  activity_state::age,
  assistants::{configured, Assistant},
  components::header_bar,
  message_box::{attach_button, message_card, options_button, options_card, OnPick, Options, Pick},
  settings::SettingsModel,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use futures::{channel::mpsc::UnboundedReceiver, StreamExt as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, TextareaState},
    label::Label,
    popover::Popover,
    progress::Progress,
    text::TextView,
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
  },
  prelude::*,
  *,
};
use std::{
  collections::HashSet,
  path::{Path, PathBuf},
  rc::Rc,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use ws_conversation::{allow_line, deny_line, interrupt_line, save, user_line, Conversation, Event, Item, Limit, Process, Start};

/// What the workspace does for a conversation.
pub(crate) enum ChatEvent {
  /// A message waits and there is no process: the workspace decides how to start one.
  Connect,
  /// The user asked to see the changes of the folder the conversation works in.
  Review,
  /// The user asked to read a file named in the summary.
  Open(PathBuf),
  /// What a list of conversations shows about this one changed.
  Changed,
  /// The terminal drawer under the conversation was opened or closed: the workspace makes sure a shell is there to show.
  TerminalToggled,
}

/// One conversation and its process.
pub(crate) struct Chat {
  pub conversation: Conversation,
  /// Where conversations are saved.
  store: PathBuf,
  /// The profile's settings, for what the user changed on the assistant.
  settings: Entity<SettingsModel>,
  process: Option<Process>,
  /// Messages sent before the process was there.
  queued: Vec<String>,
  input: Entity<TextareaState>,
  scroll: ScrollHandle,
  /// The turns whose tool calls are shown, by the position of their first entry.
  open_turns: HashSet<usize>,
  /// The card about the session is open, and so is the card of the model and its reasoning.
  session_open: bool,
  options_open: bool,
  /// The text of the answer the next message replies to.
  replying: Option<String>,
  /// The panel at the right, whether its written files are unfolded and whether all attached ones show.
  summary_open: bool,
  /// The terminal drawer under the conversation, which the workspace fills, and the panel at the right edge.
  pub(crate) terminal_open: bool,
  side_open: bool,
  /// Whether the title bar is drawn by the window in its title band instead of at the top of the conversation.
  header_in_band: bool,
  outputs_open: bool,
  sources_all: bool,
  /// Counts the processes, so that the end of a replaced one is not taken for the end of the current one.
  generation: u64,
  _reading: Option<Task<()>>,
  _input: Subscription,
}

impl EventEmitter<ChatEvent> for Chat {}

/// Adds `@` mentions of the files, or of the folder, that the user picks to a message box; paths inside `folder` are written from it.
pub(crate) fn mention_files(input: Entity<TextareaState>, folder: PathBuf, directories: bool, window: &mut Window, cx: &mut App) {
  let chosen = cx.prompt_for_paths(PathPromptOptions { files: !directories, directories, multiple: true, prompt: Some("Attach".into()) });
  window
    .spawn(cx, async move |cx| {
      let Ok(Ok(Some(paths))) = chosen.await else { return };
      let mentions: Vec<String> = paths
        .iter()
        .map(|path| {
          let path = path.strip_prefix(&folder).unwrap_or(path).display().to_string();
          // Spaces would end the mention, so such a path is quoted.
          if path.contains(char::is_whitespace) {
            format!("@\"{path}\"")
          } else {
            format!("@{path}")
          }
        })
        .collect();
      let _ = input.update_in(cx, |input, window, cx| {
        let mut text = input.value().trim_end().to_string();
        if !text.is_empty() {
          text.push(' ');
        }
        text.push_str(&mentions.join(" "));
        input.set_value(text, window, cx);
      });
    })
    .detach();
}

/// One round of the dots that say the assistant is busy.
const DOTS_CYCLE: Duration = Duration::from_millis(900);

/// Nine small dots that light up in turn while the assistant is busy.
fn thinking_dots(id: &'static str, color: Hsla) -> impl IntoElement {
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

/// How long ago something was said.
fn said(at: u64) -> Label {
  Label::new(age(Duration::from_secs(now().saturating_sub(at))))
}

/// Seconds since the epoch.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// The time left until a usage window starts over.
fn remaining(resets_at: u64) -> String {
  let minutes = resets_at.saturating_sub(now()) / 60;
  match minutes {
    0..60 => format!("Resets in {minutes}m"),
    60..1440 => format!("Resets in {}h {}m", minutes / 60, minutes % 60),
    _ => format!("Resets in {}d {}h", minutes / 1440, minutes % 1440 / 60),
  }
}

/// A count of tokens in thousands, without an empty decimal.
fn thousands(tokens: u64) -> String {
  let text = format!("{:.1}", tokens as f64 / 1000.);
  format!("{}k", text.strip_suffix(".0").unwrap_or(&text))
}

/// The model's name as it is read: `claude-sonnet-5-5` is "Sonnet 5.5". Other names stay as they are reported.
fn model_name(reported: &str) -> String {
  let Some(rest) = reported.strip_prefix("claude-") else { return reported.to_string() };
  let (words, numbers): (Vec<&str>, Vec<&str>) =
    rest.split('-').filter(|part| part.len() < 8).partition(|part| !part.chars().all(|c| c.is_ascii_digit()));
  let words: Vec<String> = words
    .iter()
    .map(|word| {
      let mut letters = word.chars();
      letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    })
    .collect();
  format!("{} {}", words.join(" "), numbers.join(".")).trim().to_string()
}

impl Chat {
  /// Shows `conversation`, saved under `store`.
  pub fn new(conversation: Conversation, store: PathBuf, settings: Entity<SettingsModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Ask anything. @ files, $ skills, / commands"));
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
      if matches!(event, InputEvent::PressEnter { secondary: true, .. }) {
        this.submit(window, cx);
      } else if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    });
    let scroll = ScrollHandle::new();
    scroll.scroll_to_bottom();
    Self {
      conversation,
      store,
      settings,
      process: None,
      queued: Vec::new(),
      input,
      scroll,
      open_turns: HashSet::new(),
      session_open: false,
      options_open: false,
      replying: None,
      summary_open: false,
      terminal_open: false,
      side_open: false,
      header_in_band: false,
      outputs_open: false,
      sources_all: false,
      generation: 0,
      _reading: None,
      _input: subscription,
    }
  }

  /// The keyboard goes to the message box.
  pub fn focus(&self, window: &mut Window, cx: &mut App) {
    self.input.read(cx).focus_handle(cx).focus(window, cx);
  }

  /// The assistant this conversation is with.
  pub fn assistant(&self, cx: &App) -> Option<Assistant> {
    configured(&self.settings.read(cx).preferences.agents).into_iter().find(|assistant| assistant.id == self.conversation.assistant)
  }

  /// Sends what is written in the box.
  fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let message = self.input.read(cx).value().trim().to_string();
    if message.is_empty() || self.conversation.working {
      return;
    }
    self.input.update(cx, |input, cx| input.set_value("", window, cx));
    // A reply quotes the answer it is about, so that the assistant knows which one is meant.
    let message = match self.replying.take() {
      Some(quoted) => format!("{}\n\n{message}", quoted.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n")),
      None => message,
    };
    self.send(message, cx);
  }

  /// Puts a message in the transcript and hands it to the assistant.
  pub fn send(&mut self, message: String, cx: &mut Context<Self>) {
    self.conversation.said(&message);
    self.queued.push(user_line(&message));
    if self.process.is_some() {
      self.flush(cx);
    } else {
      cx.emit(ChatEvent::Connect);
    }
    self.changed(cx);
  }

  /// Starts the process the workspace decided on and hands it what waits.
  pub fn connect(&mut self, start: Result<Start, String>, cx: &mut Context<Self>) {
    let (process, events) = match start.and_then(|start| Process::start(&start)) {
      Ok(started) => started,
      Err(error) => return self.failed(format!("Could not start the assistant: {error}"), cx),
    };
    self.generation += 1;
    self.process = Some(process);
    self.read(events, self.generation, cx);
    self.flush(cx);
  }

  /// The message could not be delivered: the transcript says why.
  pub fn failed(&mut self, reason: String, cx: &mut Context<Self>) {
    self.queued.clear();
    self.conversation.apply(Event::Closed(reason));
    self.changed(cx);
  }

  /// Takes in the events of one process until it ends.
  fn read(&mut self, mut events: UnboundedReceiver<Event>, generation: u64, cx: &mut Context<Self>) {
    self._reading = Some(cx.spawn(async move |this, cx| {
      while let Some(event) = events.next().await {
        let alive = this.update(cx, |this, cx| {
          if this.generation != generation {
            return false;
          }
          let ended = matches!(event, Event::Closed(_));
          // Only these change what the list of conversations shows.
          let listed = matches!(event, Event::Permission(_) | Event::Withdrawn(_) | Event::Finished { .. } | Event::Closed(_));
          // A reader who scrolled up stays there.
          let follow = this.scroll.max_offset().y + this.scroll.offset().y < rems(4.).to_pixels(FONT_SIZE);
          if ended {
            this.process = None;
          }
          this.conversation.apply(event);
          if follow {
            this.scroll.scroll_to_bottom();
          }
          if listed {
            this.changed(cx);
          }
          cx.notify();
          !ended
        });
        if !matches!(alive, Ok(true)) {
          break;
        }
      }
    }));
  }

  /// Writes the lines that wait.
  fn flush(&mut self, cx: &mut Context<Self>) {
    let lines = std::mem::take(&mut self.queued);
    for line in lines {
      self.write(&line, cx);
    }
  }

  /// Writes one line to the process; a broken pipe ends the turn with the reason.
  fn write(&mut self, line: &str, cx: &mut Context<Self>) {
    let Some(process) = self.process.as_mut() else { return };
    if let Err(error) = process.send(line) {
      self.process = None;
      self.failed(format!("The assistant cannot be reached: {error}"), cx);
    }
  }

  /// Puts the conversation in the column the user chose.
  pub fn set_status(&mut self, status: ws_conversation::Status, cx: &mut Context<Self>) {
    self.conversation.status = Some(status);
    self.changed(cx);
  }

  /// Saves, and tells the lists that show the conversation.
  fn changed(&mut self, cx: &mut Context<Self>) {
    if let Err(error) = save(&self.store, &self.conversation) {
      ws_activity::record("conversation", || format!("could not save: {error}"));
    }
    self.scroll.scroll_to_bottom();
    cx.emit(ChatEvent::Changed);
    cx.notify();
  }

  /// Answers the request with the given id.
  fn answer(&mut self, id: &str, allowed: bool, cx: &mut Context<Self>) {
    let Some(at) = self.conversation.waiting.iter().position(|request| request.id == id) else { return };
    let request = self.conversation.waiting.remove(at);
    let line = if allowed { allow_line(&request) } else { deny_line(&request) };
    self.write(&line, cx);
    self.changed(cx);
  }

  /// Asks the assistant to stop the turn.
  fn stop(&mut self, cx: &mut Context<Self>) {
    let line = interrupt_line(self.generation);
    self.write(&line, cx);
    cx.notify();
  }

  /// Chooses the model, how hard it thinks or the mode. The next message starts a process with it, going on with the same session.
  fn choose(&mut self, pick: Pick, name: Option<String>, cx: &mut Context<Self>) {
    if self.conversation.working {
      return;
    }
    match pick {
      Pick::Model => self.conversation.model = name,
      Pick::Effort => self.conversation.effort = name,
      Pick::Mode => self.conversation.mode = name,
    }
    self.generation += 1;
    self.process = None;
    self.changed(cx);
  }

  /// The lists the card of the model offers and what the conversation has chosen in them.
  fn options(&self, cx: &App) -> Option<Options> {
    let assistant = self.assistant(cx)?;
    Some(Options {
      models: assistant.models,
      efforts: assistant.efforts,
      modes: assistant.modes,
      model: self.conversation.model.clone(),
      effort: self.conversation.effort.clone(),
      mode: self.conversation.mode.clone(),
      reported: model_name(&self.conversation.reported_model),
      locked: self.conversation.working,
    })
  }

  /// The model button of the box, with the card that changes the model, its reasoning and its permissions.
  fn model_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let options = self.options(cx)?;
    let (chat, opened) = (cx.entity(), cx.weak_entity());
    options_button(
      "chat-model",
      options,
      self.options_open,
      move |open, _, cx| {
        let _ = opened.update(cx, |this, cx| {
          this.options_open = open;
          cx.notify();
        });
      },
      move |_, cx| {
        let on_pick: OnPick = {
          let chat = chat.clone();
          Rc::new(move |pick, value, _, cx| chat.update(cx, |this, cx| this.choose(pick, value, cx)))
        };
        chat.update(cx, |this, cx| this.options(cx).map_or_else(div, |options| options_card(&options, on_pick, cx)))
      },
      cx,
    )
  }

  /// A button that copies a message.
  fn copy_button(id: String, text: String) -> Button {
    Button::new(SharedString::from(id))
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/copy.svg"))
      .tooltip("Copy")
      .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
  }

  /// Text of the assistant. Pictures are not fetched: a reply must not make the app contact an address.
  fn markdown(id: String, text: String) -> impl IntoElement {
    TextView::markdown(SharedString::from(id), text).selectable(true).image_source(|_| ImageSource::Resource(Resource::Path(PathBuf::new().into())))
  }

  /// One turn: what the user said, what the assistant did and answered.
  fn render_turn(&self, start: usize, items: &[Item], last: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let working = last && self.conversation.working;
    let name = self.assistant(cx).map_or_else(|| "Assistant".to_string(), |assistant| assistant.name);
    let tools: Vec<&Item> = items.iter().filter(|item| matches!(item, Item::Tool { .. })).collect();
    let took = items.iter().find_map(|item| match item {
      Item::Worked { milliseconds } => Some(*milliseconds / 1000),
      _ => None,
    });
    let mut shown: Vec<AnyElement> = Vec::new();
    let mut replies = String::new();
    let mut answered = 0;
    let mut replied = 0;
    let mut asked: Option<String> = None;
    for (offset, item) in items.iter().enumerate() {
      let at = start + offset;
      match item {
        Item::User { text, at: when } => {
          asked = Some(text.clone());
          let edited = text.clone();
          let edit = Button::new(SharedString::from(format!("chat-edit-{at}")))
            .ghost()
            .xsmall()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .tooltip("Edit and send again")
            .on_click(cx.listener(move |this, _, window, cx| this.rewrite(edited.clone(), window, cx)));
          shown.push(
            v_flex()
              .items_end()
              .gap_1()
              .child(
                div()
                  .max_w(rems(32.))
                  .px_4()
                  .py_2()
                  .rounded_xl()
                  .border_1()
                  .border_color(palette.border)
                  .bg(crate::theme::raised(palette.surface_alt, cx))
                  .child(text.clone()),
              )
              .child(
                h_flex()
                  .gap_1()
                  .items_center()
                  .text_color(muted)
                  .child(Self::copy_button(format!("chat-copy-{at}"), text.clone()))
                  .child(edit)
                  .child(said(*when).text_xs().text_color(muted)),
              )
              .into_any_element(),
          );
          // What the assistant did comes under the message, over its answer.
          if !tools.is_empty() || took.is_some() || working {
            shown.push(self.render_work(start, &name, &tools, took, working, cx));
          }
        }
        Item::Reply { text, at: when } => {
          replied = *when;
          replies.push_str(text);
          replies.push_str("\n\n");
          answered = at;
          shown.push(Self::markdown(format!("chat-reply-{at}"), text.clone()).into_any_element());
        }
        Item::Notice { text } => shown.push(div().text_color(cx.theme().danger).child(text.clone()).into_any_element()),
        Item::Tool { .. } | Item::Worked { .. } => {}
      }
    }
    if working && !self.conversation.writing.is_empty() {
      shown.push(Self::markdown(format!("chat-writing-{start}"), self.conversation.writing.clone()).into_any_element());
    }
    if !working && !replies.is_empty() {
      let retry = asked.map(|message| {
        Button::new(SharedString::from(format!("chat-retry-{answered}")))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/rotate-cw.svg"))
          .tooltip("Ask again")
          .disabled(self.conversation.working)
          .on_click(cx.listener(move |this, _, _, cx| this.send(message.clone(), cx)))
      });
      // Replying puts this answer above the box; the next message quotes it.
      let quoted = replies.trim_end().to_string();
      let reply = Button::new(SharedString::from(format!("chat-reply-to-{answered}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/reply.svg"))
        .tooltip("Reply to this response")
        .on_click(cx.listener(move |this, _, window, cx| {
          this.replying = Some(quoted.clone());
          this.focus(window, cx);
          cx.notify();
        }));
      let dot = || Label::new("•").text_xs().text_color(muted);
      shown.push(
        h_flex()
          .gap_2()
          .items_center()
          .text_color(muted)
          .child(Self::copy_button(format!("chat-copy-{answered}"), replies.trim_end().to_string()))
          .children(retry)
          .child(reply)
          .children(took.map(|seconds| h_flex().gap_2().child(dot()).child(Label::new(format!("{seconds}s")).text_xs())))
          .child(dot())
          .child(said(replied).text_xs())
          .into_any_element(),
      );
    }
    shown
  }

  /// Puts an earlier message back into the box, to be changed and sent as a new one.
  fn rewrite(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
    self.input.update(cx, |input, cx| input.set_value(message, window, cx));
    self.focus(window, cx);
    cx.notify();
  }

  /// Short lines at the right edge, one for each message of the user: hovering shows it and a click scrolls to its turn.
  fn render_prompts(&self, prompts: &[(usize, SharedString)], cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // At the end of the transcript the last one is current, however much of the one before is still in sight.
    let at_end = self.scroll.max_offset().y + self.scroll.offset().y < rems(1.).to_pixels(FONT_SIZE);
    let top = if at_end { usize::MAX } else { self.scroll.top_item() };
    let current = prompts.iter().rev().find(|(turn, _)| *turn <= top).map(|(turn, _)| *turn);
    let lines = prompts.iter().map(|(turn, message)| {
      let (turn, message) = (*turn, message.clone());
      let shown = current == Some(turn);
      h_flex()
        .id(SharedString::from(format!("chat-prompt-{turn}")))
        .w_6()
        .h_2()
        .justify_end()
        .items_center()
        .cursor_pointer()
        .child(div().h_0p5().rounded_full().map(|line| if shown { line.w_5().bg(palette.text) } else { line.w_3().bg(muted.opacity(0.5)) }))
        .tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx))
        .on_click(cx.listener(move |this, _, _, cx| {
          this.scroll.scroll_to_top_of_item(turn);
          cx.notify();
        }))
    });
    div().absolute().top_0().bottom_0().right_3().flex().items_center().child(v_flex().items_end().gap_0p5().children(lines))
  }

  /// The line that says how long the assistant worked, opening to the tools it used.
  fn render_work(&self, turn: usize, name: &str, tools: &[&Item], took: Option<u64>, working: bool, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    // While it works the tools are shown as they happen.
    let open = working || self.open_turns.contains(&turn);
    // Nothing has come of the turn yet: it is being thought about.
    let thinking = working && tools.is_empty() && self.conversation.writing.is_empty();
    let title = match took {
      Some(seconds) if !working => format!("{name} worked for {seconds}s"),
      _ if thinking => "Thinking…".to_string(),
      _ if working => format!("{name} is working…"),
      _ => format!("{name} worked"),
    };
    let header = h_flex()
      .id(SharedString::from(format!("chat-work-{turn}")))
      .gap_2()
      .items_center()
      .cursor_pointer()
      .text_color(muted)
      .map(|row| match working {
        true => row.child(thinking_dots("chat-thinking", cx.theme().primary)),
        false => row.child(Icon::empty().path("icons/sparkles.svg").size_4().flex_none().text_color(cx.theme().warning)),
      })
      .child(Label::new(title))
      .when(!tools.is_empty(), |row| row.child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3p5()))
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.open_turns.remove(&turn) {
          this.open_turns.insert(turn);
        }
        cx.notify();
      }));
    let rows = tools.iter().filter_map(|item| match item {
      Item::Tool { name, summary, output, failed, .. } => Some(
        h_flex()
          .gap_2()
          .items_center()
          .text_size(FONT_SIZE_SM)
          .child(Label::new(name.clone()).font_weight(FontWeight::MEDIUM))
          .child(Label::new(summary.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(muted))
          .when(*failed, |row| row.child(Icon::new(IconName::Close).size_3p5().text_color(cx.theme().danger)))
          .when(output.is_some() && !failed, |row| row.child(Icon::new(IconName::Check).size_3p5().text_color(muted))),
      ),
      _ => None,
    });
    v_flex()
      .gap_2()
      .child(header)
      .when(open && !tools.is_empty(), |column| column.child(v_flex().gap_1().pl_4().border_l_1().border_color(palette.border).children(rows)))
      .into_any_element()
  }

  /// A tool waiting for the user.
  fn render_requests(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    self
      .conversation
      .waiting
      .iter()
      .map(|request| {
        let (allow, deny) = (request.id.clone(), request.id.clone());
        v_flex()
          .gap_2()
          .p_3()
          .rounded_lg()
          .border_1()
          .border_color(palette.border)
          .child(Label::new(format!("Allow {}?", request.tool)).font_weight(FontWeight::SEMIBOLD))
          .child(div().font_family(cx.theme().mono_font_family.clone()).text_size(FONT_SIZE_SM).text_color(muted).child(request.summary.clone()))
          .child(
            h_flex()
              .gap_2()
              .justify_end()
              .child(
                Button::new(SharedString::from(format!("chat-deny-{}", request.id)))
                  .small()
                  .outline()
                  .label("Deny")
                  .on_click(cx.listener(move |this, _, _, cx| this.answer(&deny, false, cx))),
              )
              .child(
                Button::new(SharedString::from(format!("chat-allow-{}", request.id)))
                  .small()
                  .primary()
                  .label("Allow once")
                  .on_click(cx.listener(move |this, _, _, cx| this.answer(&allow, true, cx))),
              ),
          )
          .into_any_element()
      })
      .collect()
  }

  /// One usage window: how much is used and when it starts over.
  fn usage_row(id: &'static str, title: &'static str, limit: Limit, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let used = (limit.used * 100.).round();
    v_flex()
      .gap_1()
      .child(h_flex().justify_between().child(Label::new(title)).child(Label::new(format!("{used}% used"))))
      .child(Progress::new(id).value(used as f32))
      .child(h_flex().justify_between().text_xs().text_color(muted).child(format!("{}% remaining", 100. - used)).child(remaining(limit.resets_at)))
  }

  /// The pill at the right of the header: how full the context is, opening to the card about the session.
  fn render_session(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    // The context is the figure shown; before it is known, the usage of the account stands in.
    let percent = match (window, limits.week.or(limits.five_hours)) {
      (0, None) => return None,
      (0, Some(limit)) => (limit.used * 100.).round() as u64,
      _ => (used.saturating_mul(100) / window).min(100),
    };
    let muted = cx.theme().muted_foreground;
    let arrow = if self.session_open { "icons/chevron-up.svg" } else { "icons/chevron-down.svg" };
    let trigger = Button::new("chat-context-button").ghost().h_7().rounded_md().px_2p5().child(
      h_flex()
        .gap_2()
        .items_center()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{percent}%")))
        .child(Icon::empty().path("icons/monitor.svg").size_4().text_color(muted))
        .child(Icon::empty().path(arrow).size_3p5().text_color(muted)),
    );
    let (opened, content) = (cx.weak_entity(), cx.entity());
    Some(
      Popover::new("chat-context")
        .anchor(Anchor::TopRight)
        .p_0()
        .rounded_xl()
        .open(self.session_open)
        .on_open_change(move |open, _, cx| {
          let open = *open;
          let _ = opened.update(cx, |this, cx| {
            this.session_open = open;
            cx.notify();
          });
        })
        .trigger(trigger)
        .content(move |_, _, cx| content.update(cx, |this, cx| this.render_session_card(cx)))
        .into_any_element(),
    )
  }

  /// Who the conversation is with and on which branch, the room left in the context and the account's usage windows.
  fn render_session_card(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    let (used, window) = (self.conversation.context_used, self.conversation.context_window);
    let limits = self.conversation.limits;
    let name = self.assistant(cx).map_or_else(|| "Assistant".to_string(), |assistant| assistant.name);
    let spark = || Icon::empty().path("icons/sparkles.svg").size_4().flex_none().text_color(cx.theme().warning);
    let branch = Self::branch(&self.conversation.folder).map(|branch| {
      let chip = div().min_w_0().px_2().rounded_md().bg(crate::theme::raised(palette.surface_alt, cx)).text_size(FONT_SIZE_SM);
      chip.font_family(mono.clone()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(branch)
    });
    let section = || v_flex().px_4().py_3().gap_2().border_color(palette.border);
    let close = Button::new("chat-context-close").ghost().xsmall().icon(Icon::empty().path("icons/chevron-up.svg").text_color(muted)).on_click(
      cx.listener(|this, _, _, cx| {
        this.session_open = false;
        cx.notify();
      }),
    );
    let head = section().gap_1().child(h_flex().justify_between().child(Label::new("Session").font_weight(FontWeight::SEMIBOLD)).child(close)).child(
      h_flex()
        .gap_2()
        .items_center()
        .text_color(muted)
        .child(spark())
        .child(div().flex_none().child(name))
        .children(branch.map(|branch| h_flex().min_w_0().gap_2().child("·").child(branch))),
    );
    let context = (window > 0).then(|| {
      let percent = (used.saturating_mul(100) / window).min(100);
      let model = self.conversation.reported_model.as_str();
      section()
        .border_t_1()
        .child(h_flex().justify_between().child("Context").child(div().font_family(mono.clone()).child(format!(
          "{} / {}",
          thousands(used),
          thousands(window)
        ))))
        .child(Progress::new("context-used").value(percent as f32))
        .child(
          h_flex()
            .justify_between()
            .text_size(FONT_SIZE_SM)
            .text_color(muted)
            .child(format!("{percent}% used · {} left", thousands(window.saturating_sub(used))))
            .when(!model.is_empty(), |row| row.child(h_flex().gap_1p5().items_center().child(spark()).child(model_name(model)))),
        )
    });
    let usage = (limits.five_hours.is_some() || limits.week.is_some()).then(|| {
      section()
        .border_t_1()
        .gap_3()
        .children(limits.five_hours.map(|limit| Self::usage_row("usage-five-hours", "5-hour limit", limit, cx)))
        .children(limits.week.map(|limit| Self::usage_row("usage-week", "Weekly limit", limit, cx)))
    });
    v_flex().w_80().child(head).children(context).children(usage)
  }

  /// The branch checked out where the conversation works.
  fn branch(folder: &Path) -> Option<SharedString> {
    // The `HEAD` file answers without opening the repository, which is too slow for drawing.
    let git = folder.join(".git");
    let folder = match std::fs::read_to_string(&git) {
      Ok(pointer) => PathBuf::from(pointer.strip_prefix("gitdir:")?.trim()),
      Err(_) => git,
    };
    let head = std::fs::read_to_string(folder.join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(|branch| SharedString::from(branch.to_string()))
  }

  /// The message box: the field, the paperclip, the model and the send button; above it the answer being replied to.
  fn render_box(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let written = !self.input.read(cx).value().trim().is_empty();
    // Gray while there is nothing to send, filled once there is.
    let send = if self.conversation.working {
      Button::new("chat-stop")
        .small()
        .rounded_full()
        .icon(Icon::empty().path("icons/square.svg"))
        .tooltip("Stop")
        .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
    } else {
      crate::message_box::send_button("chat-send", written, "Send", cx.listener(|this, _, window, cx| this.submit(window, cx)), cx)
    };
    let (folder, input) = (self.conversation.folder.clone(), self.input.clone());
    let attach =
      attach_button("chat-attach", move |directories, window, cx| mention_files(input.clone(), folder.clone(), directories, window, cx), cx);
    // The answer the next message replies to, in a strip that sits on the top edge of the box.
    let reply = self.replying.clone().map(|text| {
      let preview: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
      h_flex()
        .mx_3()
        .px_3()
        .h_8()
        .gap_2()
        .items_center()
        .rounded_t_xl()
        .border_1()
        .border_b_0()
        .border_color(palette.border)
        .bg(cx.theme().background)
        .text_xs()
        .text_color(muted)
        .child(Icon::empty().path("icons/reply.svg").size_3p5().flex_none())
        .child(Label::new("Replying to").font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground))
        .child(div().flex_1().min_w_0().truncate().child(preview))
        .child(Button::new("chat-reply-cancel").ghost().xsmall().icon(Icon::new(IconName::Close).text_color(muted)).on_click(cx.listener(
          |this, _, _, cx| {
            this.replying = None;
            cx.notify();
          },
        )))
    });
    let send = h_flex().gap_1().items_center().child(send);
    v_flex().w_full().children(reply).child(message_card(
      &self.input,
      attach,
      h_flex().gap_1().items_center().children(self.model_button(cx)).child(send),
      cx,
    ))
  }

  /// Moves the title bar between the top of the conversation and the window's title band.
  pub(crate) fn set_header_in_band(&mut self, in_band: bool) {
    self.header_in_band = in_band;
  }

  /// The title bar for the window's title band: it fills the band, with no line of its own.
  pub(crate) fn band_header(&self, cx: &mut Context<Self>) -> AnyElement {
    self.render_header(cx).border_b_0().h_full().w_full().px_3().into_any_element()
  }

  /// The title bar of the conversation.
  fn render_header(&self, cx: &mut Context<Self>) -> Div {
    let project = self.conversation.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let title = if self.conversation.title.is_empty() { "New conversation".to_string() } else { self.conversation.title.clone() };
    header_bar(cx)
      // The project and the conversation, as a path.
      .child(
        h_flex()
          .min_w_0()
          .gap_2()
          .items_center()
          .child(Label::new(project).text_color(cx.theme().muted_foreground).flex_none())
          .child(Label::new("/").text_color(cx.theme().muted_foreground).flex_none())
          .child(Label::new(title).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
          .when(self.conversation.working, |row| row.child(thinking_dots("chat-title-thinking", cx.theme().primary))),
      )
      .child(div().flex_1())
      .children(self.render_session(cx))
      .child(self.render_summary_button("chat-summary-button", cx))
      // The terminal drawer and the panel at the right: three switches in a row, like the title of a window with panes.
      .child(
        Button::new("chat-terminal-button")
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-bottom.svg"))
          .selected(self.terminal_open)
          .tooltip("Toggle terminal drawer")
          .on_click(cx.listener(|this, _, _, cx| {
            this.terminal_open = !this.terminal_open;
            cx.emit(ChatEvent::TerminalToggled);
            cx.notify();
          })),
      )
      .child(
        Button::new("chat-side-button")
          .ghost()
          .small()
          .size_7()
          .rounded_md()
          .icon(Icon::empty().path("icons/panel-right.svg"))
          .selected(self.side_open)
          .tooltip("Toggle right panel")
          .on_click(cx.listener(|this, _, _, cx| {
            this.side_open = !this.side_open;
            cx.notify();
          })),
      )
  }
}

impl Render for Chat {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let items = self.conversation.items.clone();
    let starts: Vec<usize> = (0..items.len()).filter(|&at| at == 0 || matches!(items[at], Item::User { .. })).collect();
    let column = || v_flex().flex_none().w_full().max_w(rems(48.)).px_6();
    // Each turn is one child of the scrolled column, so that a prompt line can scroll to it.
    let mut turns: Vec<AnyElement> = Vec::new();
    let mut prompts: Vec<(usize, SharedString)> = Vec::new();
    for (number, &start) in starts.iter().enumerate() {
      let end = starts.get(number + 1).copied().unwrap_or(items.len());
      if let Item::User { text, .. } = &items[start] {
        prompts.push((turns.len(), text.chars().take(120).collect::<String>().into()));
      }
      let shown = self.render_turn(start, &items[start..end], number + 1 == starts.len(), cx);
      turns.push(column().py_2().gap_3().children(shown).into_any_element());
    }
    let requests = self.render_requests(cx);
    if !requests.is_empty() {
      turns.push(column().py_2().gap_3().children(requests).into_any_element());
    }
    let prompts = (prompts.len() > 1).then(|| self.render_prompts(&prompts, cx));
    let summary = self.summary_open.then(|| self.render_summary(cx));
    let conversation = v_flex()
      .flex_1()
      .min_w_0()
      .h_full()
      .children((!self.header_in_band).then(|| self.render_header(cx)))
      .child(
        div()
          .relative()
          .flex_1()
          .min_h_0()
          .child(v_flex().id("chat-messages").size_full().items_center().py_2().overflow_y_scroll().track_scroll(&self.scroll).children(turns))
          .children(prompts),
      )
      .child(v_flex().w_full().flex_none().items_center().pb_3().child(column().child(self.render_box(cx))));
    // The details are a card over the messages, under the header's button; the panel at the right edge has its own column.
    let side = self.side_open.then(|| {
      v_flex()
        .id("chat-side-panel")
        .flex_none()
        .w(rems(22.))
        .h_full()
        .items_center()
        .justify_center()
        .border_l_1()
        .border_color(crate::theme::colors(cx).border)
        .child(Label::new("Nothing is open here yet.").text_color(cx.theme().muted_foreground))
    });
    h_flex()
      .id("chat-view")
      .size_full()
      .bg(crate::theme::surface(cx.theme().background, cx))
      .child(h_flex().relative().flex_1().min_w_0().h_full().child(conversation).children(summary))
      .children(side)
  }
}
