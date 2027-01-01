//! The issues the replies of a conversation name as solved: what the workspace notes about them, and the card under the answer
//! that names them, which shows where each stands.

use super::*;
use crate::strings::{tr, trf};
use gpui_kit::component::{spinner::Spinner, StyledExt as _};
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
    // Unread history is not read for this: what it names is known without it. Nothing is kept, as where it names them is not.
    if !self.conversation.items.is_loaded() {
      return Rc::new(self.conversation.items.solved());
    }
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

  /// Takes in a report that did not get through and will be made again.
  pub(crate) fn record_unreached_report(&mut self, number: u64, commit: String, error: String, cx: &mut Context<Self>) {
    self.conversation.solved.record_unreached(number, commit, error);
    self.changed(cx);
  }

  /// Makes failed reports due again; with `refused` also those the service turned down.
  pub(crate) fn retry_failed_reports(&mut self, refused: bool, cx: &mut Context<Self>) {
    if self.conversation.solved.retry_failed(refused) {
      self.changed(cx);
    }
  }

  /// Takes in how the report of an issue went.
  pub(crate) fn record_issue_report(&mut self, number: u64, commit: String, error: Option<String>, cx: &mut Context<Self>) {
    // Closing the issue it was started from confirms its last stage, whichever way the report was asked for.
    if error.is_none() && self.conversation.named_issue() == Some(number) && self.conversation.issue_stage.is_some() {
      self.conversation.answer_issue_stage(ws_conversation::IssueStage::Done, ws_conversation::IssueOutcome::Moved);
    }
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
    let (mut waiting, mut closing, mut closed) = (false, false, 0_usize);
    // The refused issues by the reason given for each, so that every reason is told once and names its issues.
    let mut failed: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    let marks: Vec<_> = all
      .iter()
      .map(|number| {
        let name = SharedString::from(format!("#{number}"));
        // The word for the state is in the tooltip; the chip itself stays short enough for a long list.
        let (state, icon, color) = match reports.get(number) {
          None => {
            waiting = true;
            ("solvedIssuesWaiting", "icons/circle-dot.svg", theme.muted_foreground)
          }
          Some(IssueReport::Due { .. }) => {
            closing = true;
            ("solvedIssuesClosing", "", theme.warning)
          }
          Some(IssueReport::Closed { .. }) => {
            closed += 1;
            ("viewClosed", "icons/circle-check.svg", theme.success)
          }
          Some(IssueReport::Failed { error, .. }) => {
            failed.entry(error).or_default().push(name.to_string());
            ("problemsError", "icons/circle-x.svg", theme.danger)
          }
        };
        // Only a refused issue is tinted, so that it is found at once among the others.
        let fill = if matches!(reports.get(number), Some(IssueReport::Failed { .. })) { theme.danger } else { theme.foreground };
        let number = *number;
        h_flex()
          .id(name.clone())
          .gap_1()
          .items_center()
          .px_2()
          .py_0p5()
          .rounded_md()
          .bg(fill.opacity(0.08))
          // A chip leads to the issue it names.
          .cursor_pointer()
          .hover(|chip| chip.bg(fill.opacity(0.16)))
          .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenIssue(number))))
          .map(|chip| match icon {
            "" => chip.child(Spinner::new().xsmall().color(color)),
            path => chip.child(Icon::empty().path(path).size_3p5().text_color(color)),
          })
          .child(Label::new(name).text_sm())
          .tooltip(move |window, cx| Tooltip::new(tr(state)).build(window, cx))
      })
      .collect();
    // The header sums up the chips: all closed, some refused, or how far it has got.
    let total = all.len();
    let (icon, color) = if !failed.is_empty() {
      ("icons/triangle-alert.svg", theme.danger)
    } else if closed == total {
      ("icons/circle-check.svg", theme.success)
    } else if closing {
      ("icons/circle-dot.svg", theme.warning)
    } else {
      ("icons/circle-dot.svg", theme.muted_foreground)
    };
    let summary = if closed == total { tr("solvedIssuesAllClosed").to_string() } else { trf("solvedIssuesProgress", &[&closed, &total]) };
    let action =
      if !failed.is_empty() { Some(("commonTryAgain", "icons/rotate-cw.svg")) } else { waiting.then_some(("solvedIssuesClose", "icons/check.svg")) };
    // Nothing can be closed while the assistant is still at work on them.
    let action = action.filter(|_| !self.conversation.working);
    let button = action.map(|(label, icon)| {
      Button::new("solved-issues-close")
        .icon(Icon::empty().path(icon))
        .label(tr(label))
        .small()
        .outline()
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::CloseSolved)))
    });
    // A minimum height keeps the header from jumping when the button leaves.
    let header = h_flex()
      .w_full()
      .min_h_6()
      .gap_2()
      .items_center()
      .child(Icon::empty().path(icon).size_4().text_color(color))
      .child(
        h_flex()
          .flex_1()
          .min_w_0()
          .flex_wrap()
          .gap_x_2()
          .items_center()
          .child(Label::new(tr("solvedIssuesTitle")).text_sm().font_medium())
          .child(Label::new(SharedString::from(summary)).text_xs().text_color(theme.muted_foreground)),
      )
      .children(button);
    // What went wrong stands apart from the chips, with the issues it happened to.
    let errors: Vec<_> = failed
      .into_iter()
      .map(|(error, numbers)| {
        v_flex()
          .w_full()
          .px_2()
          .py_1p5()
          .rounded_md()
          .bg(theme.danger.opacity(0.08))
          .child(Label::new(SharedString::from(trf("solvedIssuesFailed", &[&numbers.join(", ")]))).text_sm().text_color(theme.danger))
          .child(Label::new(SharedString::from(error.to_string())).text_xs().text_color(theme.muted_foreground))
      })
      .collect();
    let card = v_flex()
      .id("solved-issues")
      .w_full()
      .gap_2()
      .p_3()
      .rounded_lg()
      .border_1()
      .border_color(theme.border)
      .child(header)
      .child(h_flex().w_full().flex_wrap().gap_1p5().children(marks))
      .children(errors);
    Some(card.into_any_element())
  }
}
