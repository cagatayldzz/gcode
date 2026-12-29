//! The outline of a conversation: a short line for each message of the user, down the left side of the messages. The lines
//! near the pointer widen like a wave, a card says what that message asked and how it was answered, and a click goes there. The
//! outline needs room beside the messages: it fades away in a narrow view and back in a wide one.

use super::{view::GLIDE_STEPS, *};
use crate::components::KeyboardStop as _;

/// The width, in rems, of a line the pointer is nowhere near.
const RESTING_WIDTH: f32 = 0.375;

/// The widths, in rems, of the line under the pointer and of its neighbors, by how many lines away they are.
const WAVE_WIDTHS: [f32; 4] = [1.875, 1.5, 1., 0.5625];

/// How long a line takes to reach its new width.
const WAVE: Duration = Duration::from_millis(180);

/// The most lines shown at once; a longer conversation shows those around what is being read.
const MAX_MARKS: usize = 10;

/// How long the pointer rests on a line near an end of a full outline before the lines move on by one, from the end inward. The
/// nearer the end, the faster; the lines between the two ends stay where they are, so that one can be picked.
const CREEP: [Duration; 3] = [Duration::from_millis(110), Duration::from_millis(180), Duration::from_millis(280)];

/// The most characters of a message or an answer the card lays out, which is more than it has room for.
const PREVIEW_CHARS: usize = 240;

/// How wide, in rems, the messages have to be for the outline: their column with room beside it for the lines.
const ROOMY_WIDTH: f32 = 54.;

/// How long the outline takes to fade in or out.
const FADE: Duration = Duration::from_millis(220);

/// How many rows of the list the view travels at most on the way to a message; a farther one is approached from there.
const GLIDE_ROWS: usize = 12;

/// Which way the lines of a long conversation move under the pointer, and how often by one line.
fn creep_of(place: usize) -> Option<(bool, Duration)> {
  let from_end = MAX_MARKS.saturating_sub(place + 1);
  match (CREEP.get(place), CREEP.get(from_end)) {
    (Some(&every), _) => Some((true, every)),
    (_, Some(&every)) => Some((false, every)),
    _ => None,
  }
}

/// Which line the pointer is on, and where the wave came from, so that the lines move on from there.
#[derive(Default)]
pub(super) struct Outline {
  /// The place, counted among the lines shown, of the one under the pointer. A place and not a message, since the messages move
  /// under a resting pointer.
  hovered: Option<usize>,
  /// The place it was on before the last change.
  before: Option<usize>,
  /// Counts the changes; each one starts the movement anew.
  change: usize,
  /// While the pointer is on the outline, which message its first line stands for; else the lines follow what is being read.
  first: Option<usize>,
  /// Moves the lines on while the pointer rests near an end.
  creep: Option<Task<()>>,
  /// Whether the view was wide enough for the outline when last measured; unknown before the first frame.
  roomy: Option<bool>,
  /// Counts the changes of that; each one starts a fade, and the first measurement is none.
  fades: usize,
  /// Runs while the outline fades out, after which it is not drawn any more.
  leaving: Option<Task<()>>,
}

/// The width of the line at `index` while the pointer is on the line at `hovered`.
fn width(index: usize, hovered: Option<usize>) -> f32 {
  hovered.and_then(|hovered| WAVE_WIDTHS.get(index.abs_diff(hovered)).copied()).unwrap_or(RESTING_WIDTH)
}

/// Text for the card: without the marks of Markdown and on as few lines as it takes. A link keeps only its words.
fn plain(text: &str) -> String {
  // Only the start is looked at, since an answer can be very long and this runs on every frame the card shows.
  let start = text.char_indices().nth(PREVIEW_CHARS * 4).map_or(text, |(end, _)| &text[..end]);
  let mut words = String::new();
  let mut rest = start;
  while let Some((before, after)) = rest.split_once("](") {
    let Some((_, after)) = after.split_once(')') else { break };
    words.push_str(&before.replacen('[', "", 1));
    rest = after;
  }
  words.push_str(rest);
  let joined = words.split_whitespace().filter(|word| !word.chars().all(|letter| letter == '#')).collect::<Vec<_>>().join(" ");
  joined.replace("**", "").replace('`', "").chars().take(PREVIEW_CHARS).collect()
}

impl Chat {
  /// The positions of the turns with a row in sight, as the list was last laid out.
  fn turns_in_sight(&self) -> Vec<usize> {
    let bottom = self.list.viewport_bounds().bottom();
    let mut turns: Vec<usize> = Vec::new();
    // Rows above the top one have no bounds, and the first one below the view ends the search.
    for ix in self.list.logical_scroll_top().item_ix..self.rows.rows().len() {
      if !self.list.bounds_for_item(ix).is_some_and(|bounds| bounds.top() < bottom) {
        break;
      }
      let row = self.rows.rows()[ix];
      if row.part != rows::Part::Waiting && turns.last() != Some(&row.start) {
        turns.push(row.start);
      }
    }
    turns
  }

  /// Scrolls to the message at `at` over a few frames, slowing as it arrives.
  fn show_turn(&mut self, at: usize, cx: &mut Context<Self>) {
    let Some(target) = self.rows.rows().iter().position(|row| row.start == at) else { return };
    let from = self.list.logical_scroll_top().item_ix;
    // Gliding through a long conversation would only be a blur, so most of a long way is left out.
    if from.abs_diff(target) > GLIDE_ROWS {
      let near = if from > target { target + GLIDE_ROWS } else { target - GLIDE_ROWS };
      self.list.scroll_to(ListOffset { item_ix: near, offset_in_item: Pixels::ZERO });
    }
    self.glide = Some(cx.spawn(async move |this, cx| {
      for step in 1..=GLIDE_STEPS {
        cx.background_executor().timer(Duration::from_millis(16)).await;
        let kept = this.update(cx, |this, cx| {
          let end = ListOffset { item_ix: target, offset_in_item: Pixels::ZERO };
          if step == GLIDE_STEPS {
            this.list.scroll_to(end);
          } else {
            // A cubic ease out, as on the way to the end. The distance is read each frame, since rows that come into sight
            // are only then measured.
            let left = |step: u32| (1. - step as f32 / GLIDE_STEPS as f32).powi(3);
            this.list.scroll_by(this.distance_to(end) * (1. - left(step) / left(step - 1)));
          }
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
    }));
    cx.notify();
  }

  /// How far the list is from having `end` at its top. The list only tells where it is, so it is put there and back, with
  /// nothing drawn in between.
  fn distance_to(&self, end: ListOffset) -> Pixels {
    let top = self.list.logical_scroll_top();
    let here = self.list.scroll_px_offset_for_scrollbar().y;
    self.list.scroll_to(end);
    let there = self.list.scroll_px_offset_for_scrollbar().y;
    self.list.scroll_to(top);
    // The offsets count downward from zero.
    here - there
  }

  /// Moves the wave to the line at `place`, or lets the lines rest. `first` is the message the top line stands for now; it is held
  /// until the pointer leaves, so that reading on does not pull the lines from under it.
  fn hover_outline(&mut self, place: Option<usize>, first: usize, cx: &mut Context<Self>) {
    if self.outline.hovered == place {
      return;
    }
    self.outline.before = std::mem::replace(&mut self.outline.hovered, place);
    self.outline.change += 1;
    self.outline.first = place.map(|_| self.outline.first.unwrap_or(first));
    // Another line is another pace, or none.
    self.outline.creep = place.and_then(creep_of).map(|(up, every)| {
      cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(every).await;
        if !matches!(this.update(cx, |this, cx| this.creep_outline(up, cx)), Ok(true)) {
          return;
        }
      })
    });
    cx.notify();
  }

  /// Moves the lines on by one message. `false` once they are at that end of the conversation.
  fn creep_outline(&mut self, up: bool, cx: &mut Context<Self>) -> bool {
    let Some(first) = self.outline.first else { return false };
    let last = self.rows.asked().len().saturating_sub(MAX_MARKS);
    let next = if up { first.saturating_sub(1) } else { (first + 1).min(last) };
    if next == first {
      return false;
    }
    self.outline.first = Some(next);
    // The wave stays on its place; no line has a new width to move to.
    self.outline.before = self.outline.hovered;
    cx.notify();
    true
  }

  /// Takes in whether there is room for the outline, and fades it when that changed.
  fn set_outline_room(&mut self, roomy: bool, cx: &mut Context<Self>) {
    if self.outline.roomy == Some(roomy) {
      return;
    }
    let first = self.outline.roomy.replace(roomy).is_none();
    // A line under the pointer lets go of its card as the outline leaves.
    (self.outline.hovered, self.outline.before) = (None, None);
    (self.outline.first, self.outline.creep) = (None, None);
    self.outline.fades += usize::from(!first);
    // A view that is narrow from the start has nothing to fade out.
    self.outline.leaving = (!roomy && !first).then(|| {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(FADE).await;
        let _ = this.update(cx, |this, cx| {
          this.outline.leaving = None;
          cx.notify();
        });
      })
    });
    cx.notify();
  }

  /// Watches how wide the messages are; drawn over them without taking anything from the pointer.
  pub(super) fn measure_outline_room(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let chat = cx.entity().downgrade();
    canvas(
      move |bounds, window, cx| {
        let roomy = bounds.size.width >= rems(ROOMY_WIDTH).to_pixels(window.rem_size());
        // The width is only known while drawing, so what follows from it waits until that is over.
        if chat.upgrade().is_some_and(|chat| chat.read(cx).outline.roomy != Some(roomy)) {
          let chat = chat.clone();
          window.defer(cx, move |_, cx| {
            let _ = chat.update(cx, |chat, cx| chat.set_outline_room(roomy, cx));
          });
        }
      },
      |_, _, _, _| {},
    )
    .absolute()
    .size_full()
  }

  /// What the line of the message at `at` is called: the start of the message. Cheap, since every line has one on every frame.
  fn line_name(&self, at: usize) -> String {
    match self.conversation.items.get(at) {
      Some(Item::User { text, .. }) => text.chars().take(80).collect(),
      _ => String::new(),
    }
  }

  /// What the message at `at` asked and, when there is one, the last answer of its turn.
  fn turn_preview(&self, at: usize) -> (String, Option<String>) {
    let items = &self.conversation.items;
    let Some(Item::User { text, .. }) = items.get(at) else { return (String::new(), None) };
    let (attached, words) = split_attachments(text, &self.conversation.folder);
    // A message of attachments alone is named by them.
    let asked = match words.is_empty() {
      true => attached.iter().map(|path| crate::attachment_view::display_name(path)).collect::<Vec<_>>().join(" "),
      false => plain(&words),
    };
    let turn = items[at + 1..].iter().take_while(|item| !matches!(item, Item::User { .. }));
    let answer = turn.filter_map(|item| match item {
      Item::Reply { text, .. } => Some(plain(text)),
      _ => None,
    });
    (asked, answer.last())
  }

  /// The last answer of the conversation as plain text, for a card that previews it.
  pub(crate) fn latest_answer(&self) -> Option<String> {
    self.conversation.items.iter().rev().find_map(|item| match item {
      Item::Reply { text, .. } => Some(plain(text)),
      _ => None,
    })
  }

  /// The lines, halfway down the left side of the messages; none for a conversation of a single message.
  pub(super) fn render_outline(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    // Kept with the items of the list, so that drawing the lines does not read the transcript.
    let asked = self.rows.asked();
    let roomy = self.outline.roomy == Some(true);
    if asked.len() < 2 || (!roomy && self.outline.leaving.is_none()) {
      return None;
    }
    let sight = self.turns_in_sight();
    // The topmost message in sight is the one being read.
    let current = sight.first().copied();
    let reading = current.and_then(|current| asked.iter().position(|&at| at == current)).unwrap_or(asked.len() - 1);
    let following = reading.saturating_sub(MAX_MARKS / 2);
    let first = self.outline.first.unwrap_or(following).min(asked.len().saturating_sub(MAX_MARKS));
    // Only a conversation with more messages than lines has anywhere to move to.
    let long = asked.len() > MAX_MARKS;
    let shown = &asked[first..asked.len().min(first + MAX_MARKS)];
    let (hovered, before) = (self.outline.hovered, self.outline.before);
    let (bright, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
    let change = self.outline.change;
    let marks: Vec<AnyElement> = shown
      .iter()
      .enumerate()
      .map(|(place, &at)| {
        let color = if hovered == Some(place) || current == Some(at) {
          bright
        } else if sight.contains(&at) {
          muted
        } else {
          muted.opacity(0.4)
        };
        let (from, to) = (width(place, before), width(place, hovered));
        let line = div().h_0p5().rounded_full().bg(color).w(rems(to));
        let line = match from == to {
          true => line.into_any_element(),
          false => line
            .with_animation(
              SharedString::from(format!("chat-outline-wave-{at}-{change}")),
              Animation::new(WAVE).with_easing(ease_out_quint()),
              move |line, moved| line.w(rems(from + (to - from) * moved)),
            )
            .into_any_element(),
        };
        let card = (hovered == Some(place)).then(|| self.render_outline_card(at, cx));
        h_flex()
          .id(SharedString::from(format!("chat-outline-{at}")))
          .test_support()
          .keyboard_row(cx)
          .relative()
          .h_2p5()
          .w_8()
          .items_center()
          .cursor_pointer()
          .aria_label(self.line_name(at))
          .child(line)
          .children(card)
          .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            // Leaving is told by the column, so that moving from one line to the next never lets the wave rest in between.
            if *over {
              this.hover_outline(Some(place), first, cx);
              // A short conversation has nothing to move to.
              if !long {
                this.outline.creep = None;
              }
            }
          }))
          .on_click(cx.listener(move |this, _, _, cx| this.show_turn(at, cx)))
          .into_any_element()
      })
      .collect();
    let column = v_flex()
      .id("chat-outline")
      .on_hover(cx.listener(move |this, over: &bool, _, cx| {
        if !*over {
          this.hover_outline(None, first, cx);
        }
      }))
      .children(marks);
    let rail = v_flex().absolute().top_0().bottom_0().left_3().justify_center().child(column);
    if self.outline.fades == 0 {
      return Some(rail.into_any_element());
    }
    let fade = SharedString::from(format!("chat-outline-fade-{}", self.outline.fades));
    let rail = rail.with_animation(fade, Animation::new(FADE), move |rail, done| rail.opacity(if roomy { done } else { 1. - done }));
    Some(rail.into_any_element())
  }

  /// The card beside the line under the pointer: the message and the start of its answer.
  fn render_outline_card(&self, at: usize, cx: &App) -> AnyElement {
    let (asked, answer) = self.turn_preview(at);
    let card = v_flex()
      .id("chat-outline-card")
      .test_support()
      .w_72()
      .gap_1()
      .p_3()
      .rounded_lg()
      .border_1()
      .border_color(colors(cx).border)
      .bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover))
      .shadow_md()
      .text_size(FONT_SIZE_SM)
      .child(div().line_clamp(2).text_ellipsis().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child(asked))
      .children(answer.map(|answer| div().line_clamp(3).text_ellipsis().text_color(cx.theme().muted_foreground).child(answer)));
    // It comes in from nothing, once for each message the pointer reaches. While the lines move it stays solid, or it would blink.
    let card = match self.outline.creep.is_some() {
      true => card.into_any_element(),
      false => card
        .with_animation(SharedString::from(format!("chat-outline-card-{at}")), Animation::new(WAVE), |card, shown| card.opacity(shown))
        .into_any_element(),
    };
    // Above the messages, and beside the widest line.
    deferred(div().absolute().left_10().top(rems(-1.25)).child(card)).into_any_element()
  }
}
