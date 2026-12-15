//! Reviewing a pull request: who approved, how the checks ended, and sending a verdict. Nothing is sent until a button is pressed and
//! the user confirms; the review is written against the commit that was read, so a pull request that moved is refused, not mislabeled.

use crate::{
  components::soft_input,
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{button::Button, h_flex, input::InputState, label::Label, v_flex, Disableable as _, Sizable as _},
  *,
};
use ws_hosting::{LineComment, ReviewStatus, Verdict};

/// The dialog's content.
pub(crate) struct PullRequestReview {
  accounts: ws_hosting::Accounts,
  remote_url: String,
  number: u64,
  status: Option<ReviewStatus>,
  message: Entity<InputState>,
  /// Where a line comment is typed: `path:line comment`.
  line_field: Entity<InputState>,
  /// The line comments added so far; they are sent with the verdict.
  lines: Vec<LineComment>,
  /// A request is in flight, so the buttons that would start another wait.
  busy: bool,
  /// The last failure or result, in words.
  notice: Option<SharedString>,
  _task: Option<Task<()>>,
}

impl PullRequestReview {
  /// Open the review of a pull request and read where it stands.
  pub(crate) fn new(accounts: ws_hosting::Accounts, remote_url: String, number: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let message = cx.new(|cx| InputState::new(window, cx).placeholder("Say what you think (needed to ask for changes)"));
    let line_field = cx.new(|cx| InputState::new(window, cx).placeholder("Line comment: src/a.rs:12 your comment"));
    let mut this =
      Self { accounts, remote_url, number, status: None, message, line_field, lines: Vec::new(), busy: false, notice: None, _task: None };
    this.load(cx);
    this
  }

  // The account and repository of the open project, or why there is none.
  fn target(&self) -> Result<(ws_hosting::Connection, ws_hosting::RepoRef), SharedString> {
    self.accounts.for_remote(&self.remote_url, &self.accounts.keychain()).ok_or_else(|| {
      "No connected account serves this repository, or its token is missing from the Keychain. Connect it in Settings → Accounts.".into()
    })
  }

  /// Read the reviews, the checks and the commit the pull request ends at.
  fn load(&mut self, cx: &mut Context<Self>) {
    let (connection, repository) = match self.target() {
      Ok(target) => target,
      Err(message) => {
        self.notice = Some(message);
        return;
      }
    };
    let number = self.number;
    self.busy = true;
    let task = cx.background_executor().spawn(async move { ws_hosting::review_status(&connection, &repository, number) });
    self._task = Some(cx.spawn(async move |this, cx| {
      let result = task.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        match result {
          Ok(status) => this.status = Some(status),
          Err(error) => this.notice = Some(error.message.into()),
        }
        cx.notify();
      });
    }));
  }

  /// Adds the line comment typed in the field to the review, once it reads as `path:line comment`.
  fn add_line(&mut self, cx: &mut Context<Self>) {
    let text = self.line_field.read(cx).value().to_string();
    match LineComment::parse(&text) {
      Ok(comment) => {
        self.lines.push(comment);
        self.notice = None;
      }
      Err(message) => self.notice = Some(message.into()),
    }
    cx.notify();
  }

  /// Ask for confirmation, then send the verdict with the typed message against the commit that was read.
  fn send(&mut self, verdict: Verdict, window: &mut Window, cx: &mut Context<Self>) {
    let (Some(status), Ok((connection, repository))) = (self.status.as_ref(), self.target()) else { return };
    let head = status.head.clone();
    let body = self.message.read(cx).value().to_string();
    let lines = self.lines.clone();
    let number = self.number;
    let what = match verdict {
      Verdict::Approve => "Approve",
      Verdict::RequestChanges => "Request changes on",
      Verdict::Comment => "Comment on",
    };
    let answer = window.prompt(
      PromptLevel::Warning,
      &format!("{what} pull request #{number}?"),
      Some("The review is visible to everyone on the pull request and cannot be taken back from here."),
      &[PromptButton::ok("Send review"), PromptButton::cancel("Not yet")],
      cx,
    );
    cx.spawn_in(window, async move |this, cx| {
      if answer.await != Ok(0) {
        return;
      }
      let _ = this.update(cx, |this, cx| {
        this.busy = true;
        let task =
          cx.background_executor().spawn(async move { ws_hosting::submit_review(&connection, &repository, number, &head, verdict, &body, &lines) });
        this._task = Some(cx.spawn(async move |this, cx| {
          let result = task.await;
          let _ = this.update(cx, |this, cx| {
            this.busy = false;
            match result {
              Ok(()) => {
                this.notice = Some("The review was sent.".into());
                this.lines.clear();
                this.load(cx);
              }
              Err(error) => this.notice = Some(error.message.into()),
            }
            cx.notify();
          });
        }));
        cx.notify();
      });
    })
    .detach();
  }
}

/// The words for a review state.
fn review_words(state: &str) -> &'static str {
  match state {
    "APPROVED" => "approved",
    "CHANGES_REQUESTED" => "asked for changes",
    "DISMISSED" => "review dismissed",
    _ => "commented",
  }
}

/// The words for a check: how it ended, or how far it is.
fn check_words(status: &str, conclusion: Option<&str>) -> String {
  match (status, conclusion) {
    ("completed", Some("success")) => "passed".into(),
    ("completed", Some("failure" | "timed_out")) => "failed".into(),
    ("completed", Some(other)) => other.replace('_', " "),
    ("in_progress", _) => "running".into(),
    _ => "waiting".into(),
  }
}

impl Render for PullRequestReview {
  /// The reviewers, the checks, the message field and the three verdicts.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let (reviews, checks) = match &self.status {
      Some(status) => (
        status.reviews.iter().map(|review| format!("{} {}", review.author, review_words(&review.state))).collect::<Vec<_>>(),
        status.checks.iter().map(|check| format!("{}: {}", check.name, check_words(&check.status, check.conclusion.as_deref()))).collect::<Vec<_>>(),
      ),
      None => (Vec::new(), Vec::new()),
    };
    let ready = self.status.is_some() && !self.busy;
    let section = |title: &'static str, lines: Vec<String>, empty: &'static str| {
      v_flex().gap_0p5().child(Label::new(title).font_weight(FontWeight::SEMIBOLD)).children(if lines.is_empty() {
        vec![Label::new(empty).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)]
      } else {
        lines.into_iter().map(|line| Label::new(line).text_size(FONT_SIZE_SM)).collect()
      })
    };
    v_flex()
      .gap_3()
      .children(self.notice.clone().map(|notice| {
        // A sent review is a success; anything else the notice says is a failure or a status.
        let kind = if notice.starts_with("The review was sent") { crate::components::Feedback::Success } else { crate::components::Feedback::Info };
        crate::components::feedback(kind, notice, cx)
      }))
      .child(section("Reviews", reviews, if self.busy { "Loading…" } else { "No reviews yet." }))
      .child(section("Checks", checks, if self.busy { "Loading…" } else { "No checks." }))
      .child(soft_input(&self.message, cx))
      .child(section("Line comments", self.lines.iter().map(|line| format!("{}:{}  {}", line.path, line.line, line.body)).collect(), "None added."))
      .child(
        h_flex()
          .gap_2()
          .child(div().flex_1().child(soft_input(&self.line_field, cx)))
          .child(Button::new("add-line-comment").small().label("Add").on_click(cx.listener(|this, _, _, cx| this.add_line(cx)))),
      )
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("review-approve")
              .small()
              .label("Approve")
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::Approve, window, cx))),
          )
          .child(
            Button::new("review-changes")
              .small()
              .label("Request changes")
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::RequestChanges, window, cx))),
          )
          .child(
            Button::new("review-comment")
              .small()
              .label("Comment")
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::Comment, window, cx))),
          ),
      )
  }
}
