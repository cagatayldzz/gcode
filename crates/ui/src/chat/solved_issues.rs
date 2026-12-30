//! The issues the replies of a conversation name as solved: what the workspace notes about them, and the card under the answer
//! that names them, which shows where each stands.

use super::*;
use crate::strings::tr;
use std::{collections::BTreeSet, rc::Rc};
use ws_conversation::IssueReport;

/// What was last read from the replies.
pub(super) struct SolvedRead {
  /// The number of entries it was read from.
  entries: usize,
  /// Whether a turn ran then.
  working: bool,
  /// The issues named as solved.
  numbers: Rc<BTreeSet<u64>>,
  /// The position of the latest reply that names any, under whose turn the card stands.
  named_at: Option<usize>,
}

/// The last reading, while there is one.
pub(super) type SolvedNumbers = Option<SolvedRead>;

// Reading the numbers, noting pushes and drawing the card.
impl Chat {
  /// The issues the replies name as solved. They are asked for on every frame, so the transcript is only read again when it has
  /// another number of entries or a turn began or ended.
  pub(crate) fn solved_numbers(&mut self) -> Rc<BTreeSet<u64>> {
    let (entries, working) = (self.conversation.items.len(), self.conversation.working);
    match &self.solved_numbers {
      Some(read) if (read.entries, read.working) == (entries, working) => read.numbers.clone(),
      _ => {
        let items = &self.conversation.items;
        let numbers = Rc::new(ws_conversation::solved_issues(items));
        let named_at = items.iter().rposition(|item| !ws_conversation::solved_issues(std::slice::from_ref(item)).is_empty());
        self.solved_numbers = Some(SolvedRead { entries, working, numbers: numbers.clone(), named_at });
        numbers
      }
    }
  }

  /// The app pushed its work: the next look at the default branch counts, whatever it saw before. Called before
  /// [`Chat::settle`], which saves the change.
  pub(crate) fn look_for_push(&mut self) {
    self.conversation.solved.seen = Some(String::new());
  }

  /// The work reached the base with `commit`, so its solved issues are to be reported. With `retry` failed ones are too.
  pub(crate) fn arm_solved_issues(&mut self, commit: &str, retry: bool, cx: &mut Context<Self>) {
    let numbers = self.solved_numbers();
    let numbers: Vec<u64> = if retry { numbers.iter().copied().collect() } else { self.conversation.unreported_issues(&numbers) };
    // A failed report of the issue it was started from has no line in the replies, and is tried again with the others.
    let failed: Vec<u64> = self
      .conversation
      .solved
      .reports
      .iter()
      .filter(|(_, report)| retry && matches!(report, IssueReport::Failed { .. }))
      .map(|(number, _)| *number)
      .collect();
    let before = self.conversation.solved.clone();
    self.conversation.solved.arm(numbers.into_iter().chain(failed), commit, retry);
    if self.conversation.solved != before {
      self.changed(cx);
    }
  }

  /// The issues a commit would close now, from the numbers last read, since the menu asks on every frame.
  pub(super) fn has_closable_issues(&self) -> bool {
    let solved = self.solved_numbers.as_ref().map(|read| read.numbers.clone()).unwrap_or_default();
    !self.conversation.closable_issues(&solved, false).is_empty()
  }

  /// The user committed, or pressed Commit with nothing left to commit: its issues are closed with `commit`. `committing` says
  /// that code was committed just now. Returns whether there was an issue to close.
  pub(crate) fn close_on_commit(&mut self, commit: &str, committing: bool, cx: &mut Context<Self>) -> bool {
    let solved = self.solved_numbers();
    let numbers = self.conversation.closable_issues(&solved, committing);
    if numbers.is_empty() {
      return false;
    }
    self.conversation.close_with_commit(&numbers, commit);
    self.changed(cx);
    true
  }

  /// Takes in where the pushed default branch stands, and reports the issues when `commit` says the work is on it.
  pub(crate) fn note_push_look(&mut self, tip: String, commit: Option<String>, cx: &mut Context<Self>) {
    if let Some(commit) = commit {
      self.arm_solved_issues(&commit, false, cx);
    }
    if self.conversation.solved.seen.as_deref() != Some(tip.as_str()) {
      self.conversation.solved.seen = Some(tip);
      self.changed(cx);
    }
  }

  /// Takes in how the report of an issue went.
  pub(crate) fn record_issue_report(&mut self, number: u64, commit: String, error: Option<String>, cx: &mut Context<Self>) {
    self.conversation.solved.record(number, commit, error);
    self.changed(cx);
  }

  /// The card for the answer of the turn with the entries `start..end`: each solved issue with where it stands, and the button
  /// that closes them. It stands under the latest reply that names any, or under the last turn when only reports are left; `None`
  /// for every other turn.
  pub(super) fn render_solved_issues(&self, start: usize, end: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
    let read = self.solved_numbers.as_ref()?;
    let here = match read.named_at {
      Some(at) => (start..end).contains(&at),
      None => end == self.conversation.items.len(),
    };
    let reports = &self.conversation.solved.reports;
    let all: BTreeSet<u64> = read.numbers.iter().chain(reports.keys()).copied().collect();
    if !here || all.is_empty() {
      return None;
    }
    let theme = cx.theme();
    let (mut waiting, mut failed, mut error) = (false, false, None);
    let marks: Vec<_> = all
      .iter()
      .map(|number| {
        let (label, icon, color) = match reports.get(number) {
          None => {
            waiting = true;
            ("solvedIssuesWaiting", "icons/circle-dot.svg", theme.muted_foreground)
          }
          Some(IssueReport::Due { .. }) => ("solvedIssuesClosing", "icons/circle-dot.svg", theme.warning),
          Some(IssueReport::Closed { .. }) => ("viewClosed", "icons/circle-check.svg", theme.success),
          Some(IssueReport::Failed { error: why, .. }) => {
            failed = true;
            error = Some(why.clone());
            ("problemsError", "icons/circle-x.svg", theme.danger)
          }
        };
        h_flex()
          .gap_1p5()
          .items_center()
          .px_2()
          .py_0p5()
          .rounded_md()
          .bg(theme.foreground.opacity(0.06))
          .child(Icon::empty().path(icon).size_3p5().text_color(color))
          .child(Label::new(SharedString::from(format!("#{number}"))).text_sm())
          .child(Label::new(tr(label)).text_xs().text_color(theme.muted_foreground))
      })
      .collect();
    let danger = theme.danger;
    let border = theme.border;
    let action = if failed { Some("commonTryAgain") } else { waiting.then_some("solvedIssuesClose") };
    // Nothing can be closed while the assistant is still at work on them.
    let action = action.filter(|_| !self.conversation.working);
    let button = action.map(|label| {
      Button::new("solved-issues-close").label(tr(label)).small().outline().on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::CloseSolved)))
    });
    let row = h_flex().w_full().gap_2().items_center().child(h_flex().flex_1().min_w_0().flex_wrap().gap_1p5().children(marks)).children(button);
    let card = v_flex()
      .id("solved-issues")
      .w_full()
      .gap_1p5()
      .px_2()
      .py_2()
      .rounded_md()
      .border_1()
      .border_color(border)
      .child(row)
      .when_some(error, |card, error| card.child(Label::new(SharedString::from(error)).text_sm().text_color(danger)));
    Some(card.into_any_element())
  }
}
