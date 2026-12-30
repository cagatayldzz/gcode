//! The issues the replies of a conversation name as solved: what the workspace notes about them, and the strip over the message
//! box that shows where each stands.

use super::*;
use crate::strings::{tr, trf};
use std::{collections::BTreeSet, rc::Rc};
use ws_conversation::IssueReport;

/// The numbers last read from the replies, with what they were read from.
pub(super) type SolvedNumbers = Option<(usize, bool, Rc<BTreeSet<u64>>)>;

// Reading the numbers, noting pushes and drawing the strip.
impl Chat {
  /// The issues the replies name as solved. They are asked for on every frame, so the transcript is only read again when it has
  /// another number of entries or a turn began or ended.
  pub(crate) fn solved_numbers(&mut self) -> Rc<BTreeSet<u64>> {
    let (entries, working) = (self.conversation.items.len(), self.conversation.working);
    match &self.solved_numbers {
      Some((read, at_work, numbers)) if (*read, *at_work) == (entries, working) => numbers.clone(),
      _ => {
        let numbers = Rc::new(ws_conversation::solved_issues(&self.conversation.items));
        self.solved_numbers = Some((entries, working, numbers.clone()));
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
    let solved = self.solved_numbers.as_ref().map(|(_, _, numbers)| numbers.clone()).unwrap_or_default();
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

  /// The strip that lists the solved issues with where each stands, with the button that closes them; none without any.
  pub(super) fn render_solved_issues(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let numbers = self.solved_numbers();
    let reports = &self.conversation.solved.reports;
    let all: BTreeSet<u64> = numbers.iter().chain(reports.keys()).copied().collect();
    if all.is_empty() {
      return None;
    }
    let (mut waiting, mut failed, mut error) = (false, false, None);
    let marks: Vec<String> = all
      .iter()
      .map(|number| {
        let key = match reports.get(number) {
          None => {
            waiting = true;
            "solvedIssuesWaiting"
          }
          Some(IssueReport::Due { .. }) => "solvedIssuesClosing",
          Some(IssueReport::Closed { .. }) => "solvedIssuesClosed",
          Some(IssueReport::Failed { error: why, .. }) => {
            failed = true;
            error = Some(why.clone());
            "solvedIssuesFailed"
          }
        };
        trf(key, &[number])
      })
      .collect();
    let action = if failed { Some("commonTryAgain") } else { waiting.then_some("solvedIssuesClose") };
    // Nothing can be closed while the assistant is still at work on them.
    let action = action.filter(|_| !self.conversation.working);
    let button = action.map(|label| {
      Button::new("solved-issues-close").label(tr(label)).small().outline().on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::CloseSolved)))
    });
    let text = v_flex()
      .flex_1()
      .min_w_0()
      .child(Label::new(trf("solvedIssuesList", &[&marks.join(" · ")])).text_sm())
      .when_some(error, |text, error| text.child(Label::new(SharedString::from(error)).text_sm().text_color(cx.theme().danger)));
    Some(h_flex().id("solved-issues").w_full().gap_2().py_1().items_center().child(text).children(button).into_any_element())
  }
}
