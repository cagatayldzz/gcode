//! Reviewing a pull request: who approved, how the checks ended, and sending a verdict. Nothing is sent until a button is pressed and
//! the user confirms; the review is written against the commit that was read, so a pull request that moved is refused, not mislabeled.

use crate::strings::{tr, trf};
use crate::{
  components::soft_input,
  diff_view::{parse_patch, ShownDiff},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::{
  component::{button::Button, diff::DiffSide, h_flex, input::InputState, label::Label, v_flex, Disableable as _, Sizable as _},
  *,
};
use ws_hosting::{LineComment, PullRequestDiff, ReviewStatus, Verdict};

/// The dialog's content.
pub(crate) struct PullRequestReview {
  accounts: ws_hosting::Accounts,
  remote_url: String,
  number: u64,
  status: Option<ReviewStatus>,
  /// The changes, once read, with their shown form and the service's comments.
  diff: Option<(PullRequestDiff, Option<ShownDiff>)>,
  _diff_task: Option<Task<()>>,
  message: Entity<InputState>,
  /// Where a line comment is typed: `path:line comment`.
  line_field: Entity<InputState>,
  /// The line comments added so far; they are sent with the verdict.
  lines: Vec<LineComment>,
  /// A request is in flight, so the buttons that would start another wait.
  busy: bool,
  /// The last failure or result, in words.
  notice: Option<SharedString>,
  /// The service says beforehand that the token may not send a review here.
  refused: Option<SharedString>,
  _task: Option<Task<()>>,
}

impl PullRequestReview {
  /// Open the review of a pull request and read where it stands.
  pub(crate) fn new(accounts: ws_hosting::Accounts, remote_url: String, number: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let message = cx.new(|cx| InputState::new(window, cx).placeholder(tr("reviewSayThinkNeeded")));
    let line_field = cx.new(|cx| InputState::new(window, cx).placeholder(tr("reviewLineComment")));
    let mut this = Self {
      accounts,
      remote_url,
      number,
      status: None,
      diff: None,
      _diff_task: None,
      message,
      line_field,
      lines: Vec::new(),
      busy: false,
      notice: None,
      refused: None,
      _task: None,
    };
    this.load(cx);
    this.check_permission(cx);
    this
  }

  // The account and repository of the open project, or why there is none.
  fn target(&self) -> Result<(ws_hosting::Connection, ws_hosting::RepoRef), SharedString> {
    self.accounts.for_remote(&self.remote_url, &self.accounts.keychain()).ok_or_else(|| tr("commonNoConnected").into())
  }

  /// Asks the service, without changing anything, whether the token may write to pull requests, which sending a review needs, so
  /// that a missing permission is explained before a review is written.
  fn check_permission(&self, cx: &mut Context<Self>) {
    let (accounts, url) = (self.accounts.clone(), self.remote_url.clone());
    // The Keychain and the network are read off the interface thread.
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts.for_remote(&url, &accounts.keychain())?;
      let provider = connection.account.provider;
      let allowed = ws_hosting::verify_permissions(&connection, &repository, &url).pull_requests;
      (allowed == Some(false)).then(|| trf("reviewTokenMayNotSend", &[&provider.pull_request_permission()]))
    });
    cx.spawn(async move |this, cx| {
      let refused = work.await;
      let _ = this.update(cx, |this, cx| {
        this.refused = refused.map(SharedString::from);
        cx.notify();
      });
    })
    .detach();
  }

  /// Read the diff and its comments away from the interface thread.
  fn load_diff(&mut self, cx: &mut Context<Self>) {
    let Ok((connection, repository)) = self.target() else { return };
    let number = self.number;
    let task = cx.background_executor().spawn(async move { ws_hosting::pull_request_diff(&connection, &repository, number) });
    self._diff_task = Some(cx.spawn(async move |this, cx| {
      let result = task.await;
      let _ = this.update(cx, |this, cx| {
        match result {
          Ok(diff) => {
            let shown = parse_patch(&diff.patch).ok().filter(|files| !files.is_empty()).map(|files| ShownDiff::new(files, &diff.patch, cx));
            this.diff = Some((diff, shown));
          }
          Err(error) => this.notice = Some(error.user_message().into()),
        }
        cx.notify();
      });
    }));
  }

  /// Adds a comment on the line selected in the diff, with the text of the comment field.
  fn comment_on_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let selected = self.diff.as_ref().and_then(|(_, shown)| shown.as_ref()).and_then(|shown| shown.state().read(cx).selected_lines());
    let body = self.line_field.read(cx).value().trim().to_string();
    match (selected, body.is_empty()) {
      (None, _) => self.notice = Some(tr("reviewSelectLineDiff").into()),
      (_, true) => self.notice = Some(tr("reviewWriteCommentLine").into()),
      (Some(range), false) => {
        let line = u32::try_from(range.end()).unwrap_or(u32::MAX);
        let old_side = range.end_side() == DiffSide::Original;
        self.lines.push(LineComment { path: range.path().to_string(), line, old_side, body });
        self.line_field.update(cx, |field, cx| field.set_value("", window, cx));
        self.notice = None;
      }
    }
    cx.notify();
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
          Ok(status) => {
            // Comments typed against another commit's lines would land on the wrong ones.
            if this.status.as_ref().is_some_and(|old| old.head != status.head) && !this.lines.is_empty() {
              this.lines.clear();
              this.notice = Some(tr("reviewPullRequest").into());
            }
            this.status = Some(status);
            this.load_diff(cx);
          }
          Err(error) => this.notice = Some(error.user_message().into()),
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
      Verdict::Approve => tr("reviewApprove"),
      Verdict::RequestChanges => tr("reviewRequestChanges"),
      Verdict::Comment => tr("reviewComment"),
    };
    let answer = window.prompt(
      PromptLevel::Warning,
      &trf("reviewPullRequestNumber", &[&what, &number]),
      Some(tr("reviewReviewVisible")),
      &[PromptButton::ok(tr("reviewSendReview")), PromptButton::cancel(tr("reviewNotYet"))],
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
                this.notice = Some(tr("reviewReviewSent").into());
                this.lines.clear();
                this.load(cx);
              }
              Err(error) => this.notice = Some(error.user_message().into()),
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
    "APPROVED" => tr("reviewApproved"),
    "CHANGES_REQUESTED" => tr("reviewAskedChanges"),
    "DISMISSED" => tr("reviewReviewDismissed"),
    _ => tr("commonCommented"),
  }
}

/// The words for a check: how it ended, or how far it is.
fn check_words(status: &str, conclusion: Option<&str>) -> String {
  match (status, conclusion) {
    ("completed", Some("success")) => tr("reviewPassed").into(),
    ("completed", Some("failure" | "timed_out")) => tr("reviewFailed").into(),
    ("completed", Some(other)) => other.replace('_', " "),
    ("in_progress", _) => tr("commonRunningLower").into(),
    _ => tr("commonWaiting").into(),
  }
}

impl Render for PullRequestReview {
  /// The reviewers, the checks, the message field and the three verdicts.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let diff = self.diff.as_ref().map(|(diff, shown)| {
      let omitted = (!diff.omitted.is_empty()).then(|| trf("reviewNotShownBinaryOr", &[&(diff.omitted.join(", "))]));
      let comments = diff.comments.iter().map(|comment| {
        let place = comment.line.map_or_else(|| "outdated".to_owned(), |line| line.to_string());
        Label::new(trf("reviewPlace", &[&comment.author, &comment.path, &place, &comment.body])).text_size(FONT_SIZE_SM)
      });
      v_flex()
        .gap_1()
        .children(shown.as_ref().map(|shown| div().h_80().child(shown.with_controls(shown.view(cx), cx))))
        .children(omitted.map(|text| Label::new(text).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
        .child(v_flex().id("posted-comments").max_h_32().overflow_y_scroll().children(comments))
    });
    let (reviews, checks) = match &self.status {
      Some(status) => (
        status.reviews.iter().map(|review| format!("{} {}", review.author, review_words(&review.state))).collect::<Vec<_>>(),
        status.checks.iter().map(|check| format!("{}: {}", check.name, check_words(&check.status, check.conclusion.as_deref()))).collect::<Vec<_>>(),
      ),
      None => (Vec::new(), Vec::new()),
    };
    // Checks that could not all be read are said to be missing, also where none was read and "no checks" would be wrong.
    let incomplete = self.status.as_ref().is_some_and(|status| status.checks_incomplete);
    let partial =
      (incomplete && !checks.is_empty()).then(|| Label::new(tr("reviewChecksIncomplete")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary));
    let no_checks = match (self.busy, incomplete) {
      (true, _) => tr("commonLoading"),
      (false, true) => tr("reviewChecksIncomplete"),
      (false, false) => tr("reviewNoChecks"),
    };
    // A verdict the service would refuse cannot be sent; the message above the buttons says why.
    let ready = self.status.is_some() && !self.busy && self.refused.is_none();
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
      .child(section(tr("reviewReviews"), reviews, if self.busy { tr("commonLoading") } else { tr("reviewNoReviewsYet") }))
      .child(section(tr("reviewChecks"), checks, no_checks))
      .children(partial)
      .children(diff)
      .child(soft_input(&self.message, cx))
      .child(section(
        tr("reviewLineComments"),
        self.lines.iter().map(|line| format!("{}:{}  {}", line.path, line.line, line.body)).collect(),
        tr("reviewNoneAdded"),
      ))
      .child(
        h_flex()
          .gap_2()
          .child(div().flex_1().child(soft_input(&self.line_field, cx)))
          .child(
            Button::new("add-line-comment")
              .small()
              .label(tr("commonAdd"))
              .tooltip(tr("reviewWrittenPathLine"))
              .on_click(cx.listener(|this, _, _, cx| this.add_line(cx))),
          )
          .child(
            Button::new("comment-on-selection")
              .small()
              .label(tr("reviewAddSelectedLine"))
              .on_click(cx.listener(|this, _, window, cx| this.comment_on_selection(window, cx))),
          ),
      )
      .children(self.refused.clone().map(|refused| crate::components::feedback(crate::components::Feedback::Error, refused, cx)))
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("review-approve")
              .small()
              .label(tr("reviewApprove"))
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::Approve, window, cx))),
          )
          .child(
            Button::new("review-changes")
              .small()
              .label(tr("reviewRequestChanges2"))
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::RequestChanges, window, cx))),
          )
          .child(
            Button::new("review-comment")
              .small()
              .label(tr("commonComment"))
              .disabled(!ready)
              .on_click(cx.listener(|this, _, window, cx| this.send(Verdict::Comment, window, cx))),
          ),
      )
  }
}
