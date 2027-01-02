//! The tokens a conversation and its workflow used, the limits on sending more, and what the next message will carry besides the
//! user's words. The rules are in `ws_conversation`; this keeps the figures of all conversations together and shows them.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::popover::Popover;
use std::collections::BTreeMap;
use ws_conversation::{check_caps, Added, Caps, Refusal, TokenUse, TurnUse, Used, AUTOMATION_WINDOW};

/// How long typing has to pause before the conversations a message names are measured.
const MEASURE_AFTER: Duration = Duration::from_millis(300);

/// The most turns the list of what was used shows.
const LISTED_TURNS: usize = 50;

/// What one conversation tells the others of its workflow.
struct Member {
  group: String,
  turns: BTreeMap<u64, TurnUse>,
  /// Put aside for the turn that runs.
  running: u64,
}

/// The use of every conversation that is loaded, kept by the application so that all windows count against the same limits. A
/// conversation that is deleted stays counted until the app ends, as what it used was used.
#[derive(Default)]
struct Spending(HashMap<String, Member>);

// Kept by the application, not by a window.
impl Global for Spending {}

/// The tokens of a text the user wrote, with what waits to go with it.
fn estimate(message: &str, pending: Added) -> u64 {
  estimated_tokens(message.chars().count() + pending.characters()) as u64
}

// What was used, the limits and the preview.
impl Chat {
  /// What the conversation counts together with: the runs of its automation, the conversation whose assistant opened it, or
  /// itself.
  fn workflow(&self) -> String {
    let conversation = &self.conversation;
    match &conversation.started_by {
      _ if !conversation.automation.is_empty() => format!("automation:{}", conversation.automation),
      Some(parent) => parent.clone(),
      None => conversation.id.clone(),
    }
  }

  /// The limits the user set.
  fn caps(&self, cx: &App) -> Caps {
    let preferences = &self.settings.read(cx).preferences;
    Caps { turn: preferences.cap_turn, thread: preferences.cap_thread, workflow: preferences.cap_workflow }
  }

  /// Tells the others what this conversation used and holds.
  pub(super) fn record_spending(&self, cx: &mut Context<Self>) {
    let running = if self.conversation.working { self.conversation.spending.map_or(0, |used| used.total()).max(self.reserved) } else { 0 };
    let member = Member { group: self.workflow(), turns: self.conversation.spent.clone(), running };
    cx.default_global::<Spending>().0.insert(self.conversation.id.to_string(), member);
  }

  /// What the whole workflow used, this conversation as it stands now.
  fn workflow_used(&self, cx: &App) -> Used {
    let group = self.workflow();
    // An automation runs again and again, so only its last day counts; other workflows end by themselves.
    let since = if self.conversation.automation.is_empty() {
      0
    } else {
      SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |age| age.as_secs()).saturating_sub(AUTOMATION_WINDOW)
    };
    let mut used = self.conversation.used(since, self.reserved);
    let others = cx.try_global::<Spending>().into_iter().flat_map(|spending| &spending.0);
    for (_, member) in others.filter(|(id, member)| member.group == group && id.as_str() != &*self.conversation.id) {
      for turn in member.turns.range(since..).map(|(_, turn)| turn) {
        used.tokens += turn.tokens.map_or(0, |tokens| tokens.total());
        used.unknown |= turn.tokens.is_none() && !turn.accepted;
      }
      used.tokens += member.running;
    }
    used
  }

  /// What the next turn is planned at: the message, or what the last turn with known use took, which is what a turn that reads
  /// the session again is likely to take.
  fn planned(&self, added: u64) -> u64 {
    let last = self.conversation.spent.values().rev().find_map(|turn| turn.tokens).map_or(0, |tokens| tokens.total());
    added.max(last)
  }

  /// Why `message` may not be sent without asking, if anything stands in its way.
  pub(super) fn refusal(&self, message: &str, cx: &App) -> Option<Refusal> {
    let caps = self.caps(cx);
    if caps == Caps::default() {
      return None;
    }
    let added = estimate(message, self.conversation.pending_additions());
    check_caps(caps, added, self.planned(added), self.conversation.used(0, self.reserved), self.workflow_used(cx))
  }

  /// Whether a limit is reached, so that the app asks no model for this conversation on its own.
  pub(crate) fn over_limit(&self, cx: &App) -> bool {
    self.refusal("", cx).is_some()
  }

  /// Holds the place of the message about to be sent, so that another one sent meanwhile counts it.
  pub(super) fn reserve(&mut self, message: &str) {
    self.reserved = self.planned(estimate(message, self.conversation.pending_additions()));
  }

  /// The user agreed to go past a limit with the next message, once.
  pub(crate) fn allow_over(&mut self, cx: &mut Context<Self>) {
    self.allowed_over = true;
    self.conversation.accept_unknown();
    // The others of the workflow with unknown use are accepted with it.
    let group = self.workflow();
    let members = &mut cx.default_global::<Spending>().0;
    for turn in members.values_mut().filter(|member| member.group == group).flat_map(|member| member.turns.values_mut()) {
      turn.accepted |= turn.tokens.is_none();
    }
  }

  /// Measures what the message being written would bring along, once typing pauses.
  pub(super) fn measure_preview(&mut self, cx: &mut Context<Self>) {
    let message = self.input.read(cx).value().to_string();
    if !self.conversation.names_others(&message) {
      self.previewing = None;
      if std::mem::take(&mut self.referenced) > 0 {
        cx.notify();
      }
      return;
    }
    let (lookup, store) = (self.conversation.lookup(), self.store.clone());
    self.previewing = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(MEASURE_AFTER).await;
      let size = cx.background_executor().spawn(async move { lookup.read(&message, &store).characters() }).await;
      let _ = this.update(cx, |this, cx| {
        this.referenced = size;
        cx.notify();
      });
    }));
  }

  /// The indicator for what the next message carries besides the user's words, shown only when there is extra context.
  pub(super) fn render_preview(&self, cx: &App) -> Option<impl IntoElement> {
    let pending = self.pending;
    let parts = [
      ("turnsAddedHistory", pending.history),
      ("turnsAddedJoined", pending.joined),
      ("spendingNotes", pending.notes),
      ("spendingThreads", self.referenced),
    ];
    let said: Vec<String> = parts.into_iter().filter(|(_, size)| *size > 0).map(|(key, size)| trf(key, &[&estimated_tokens(size)])).collect();
    (!said.is_empty()).then(|| context_indicator("chat-adds", trf("spendingNextAdds", &[&said.join(" · ")]), cx))
  }

  /// The button under the box shows total token use on hover and opens the turn-by-turn breakdown on click.
  pub(super) fn render_spent(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    if self.conversation.spent.is_empty() {
      return None;
    }
    let thread = self.conversation.used(0, self.reserved);
    // A turn that reported nothing makes the sum a lower bound.
    let label = if thread.unknown { "spendingAtLeast" } else { "spendingTokens" };
    let chat = cx.entity();
    let trigger = Button::new("chat-spent")
      .ghost()
      .xsmall()
      .icon(Icon::empty().path("icons/chart-no-axes-column.svg").text_color(cx.theme().muted_foreground))
      .accessibility_label(tr("spendingTitle"))
      .tooltip(trf(label, &[&short(thread.tokens)]));
    Some(
      Popover::new("chat-spent-popover")
        .anchor(Anchor::BottomRight)
        .trigger(trigger)
        .content(move |_, _, cx| chat.update(cx, |chat, cx| chat.render_turns_used(cx)))
        .into_any_element(),
    )
  }

  /// The totals and each turn with its kinds of tokens, the newest first.
  fn render_turns_used(&self, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let (thread, workflow) = (self.conversation.used(0, self.reserved), self.workflow_used(cx));
    let total = |key: &'static str, used: Used| {
      let unknown = if used.unknown { format!(" ({})", tr("spendingUnknownTurns")) } else { String::new() };
      Label::new(format!("{}{unknown}", trf(key, &[&short(used.tokens)])))
    };
    let turns = self.conversation.spent.iter().rev().take(LISTED_TURNS).map(|(at, turn)| {
      let said = turn.tokens.map_or_else(
        || tr("spendingNotReported").to_string(),
        |TokenUse { input, cache_write, cache_read, output, reasoning }| {
          trf("spendingKinds", &[&short(input), &short(cache_read), &short(cache_write), &short(output), &short(reasoning)])
        },
      );
      let when = crate::labels::time_ago(UNIX_EPOCH + Duration::from_secs(*at));
      v_flex().child(div().text_color(muted).child(format!("{when} · {}", turn.model))).child(said)
    });
    v_flex()
      .gap_2()
      .text_xs()
      .child(total("spendingThread", thread))
      .children((workflow != thread).then(|| total("spendingWorkflow", workflow)))
      .child(v_flex().id("chat-spent-turns").max_h(rems(20.)).overflow_y_scroll().gap_2().children(turns))
  }
}

/// A count of tokens in few characters.
fn short(tokens: u64) -> String {
  match tokens {
    0..=999 => tokens.to_string(),
    1_000..=999_999 => format!("{:.1}k", tokens as f64 / 1_000.),
    _ => format!("{:.1}M", tokens as f64 / 1_000_000.),
  }
}
