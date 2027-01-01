//! The page of one item of the inbox: the chosen issue or pull request, with what was said under it and, for a pull request, its changes
//! and checks.

use super::{
  data::{self, Entry, Talk},
  list::{ago, label_chip, state_mark, state_words},
  InboxEvent, InboxPage,
};
use crate::{
  diff_view::{parse_patch, ShownDiff},
  inbox_filter::ItemState,
  markdown_safety,
  strings::{tr, trf, trn},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    notification::Notification,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    tab::{Tab, TabBar},
    text::{TextView, TextViewStyle},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::sync::Arc;
use ws_hosting::{Check, Provider};

/// Which part of a pull request is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Part {
  #[default]
  Summary,
  Code,
  Checks,
}

impl Part {
  /// The parts in the order of their tabs.
  const ALL: [Self; 3] = [Self::Summary, Self::Code, Self::Checks];
}

/// The changes of a pull request, ready to be shown.
struct Changes {
  /// `None` when the service gave no text for any file.
  shown: Option<ShownDiff>,
  omitted: Vec<String>,
}

/// What was read about the chosen item. Choosing another one drops it, and with it the requests still on their way.
#[derive(Default)]
pub(super) struct Detail {
  part: Part,
  talk: Option<Result<Talk, String>>,
  changes: Option<Result<Changes, String>>,
  /// The checks, and whether some of them could not be read.
  checks: Option<Result<(Vec<Check>, bool), String>>,
  sending: bool,
  _talk: Option<Task<()>>,
  _part: Option<Task<()>>,
  _send: Option<Task<()>>,
}

/// Text of the item as formatted Markdown. It comes from anybody, so no image is fetched from a server and only web and mail links
/// open.
fn markdown(id: String, text: &str, entry: &Entry) -> impl IntoElement {
  let folder = entry.source.project.path.clone();
  TextView::markdown(SharedString::from(id), SharedString::from(text.to_owned()))
    .selectable(true)
    .style(TextViewStyle::default().code_block(crate::components::code_block_room()))
    .code_block_actions(crate::components::code_block_actions)
    .image_source(move |uri| markdown_safety::image_source(folder.clone(), uri.to_string(), 0))
    .on_link_click(|url, _, _, cx| {
      if markdown_safety::is_safe_link(url) {
        cx.open_url(url);
      }
    })
}

/// A line in place of something that is not there.
fn note(words: impl Into<SharedString>, cx: &App) -> Div {
  div().text_color(cx.theme().muted_foreground).child(words.into())
}

// The chosen item: what is read about it, what is sent under it and how it is drawn.
impl InboxPage {
  /// Shows an item, marks it as read and reads what was said under it.
  pub(super) fn select(&mut self, entry: Arc<Entry>, window: &mut Window, cx: &mut Context<Self>) {
    if self.read.mark(&entry.key, &entry.issue.updated) {
      self.save_read(cx);
    }
    // What was written under the item being left waits for the return to it.
    let written = self.comment.read(cx).value().to_string();
    if let Some(left) = &self.selected {
      self.drafts.insert(left.key.clone(), written);
    }
    let draft = self.drafts.get(&entry.key).cloned().unwrap_or_default();
    self.comment.update(cx, |comment, cx| comment.set_value(draft, window, cx));
    self.selected = Some(entry);
    self.detail = Detail::default();
    self.load_talk(cx);
    cx.notify();
  }

  /// Goes back to the table. What was written under the item waits for the return to it.
  fn close_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(left) = self.selected.take() {
      self.drafts.insert(left.key.clone(), self.comment.read(cx).value().to_string());
    }
    self.comment.update(cx, |comment, cx| comment.set_value("", window, cx));
    // Requests still on their way for the item are dropped with what was read about it.
    self.detail = Detail::default();
    cx.notify();
  }

  /// Reads the comments and commits of the chosen item.
  fn load_talk(&mut self, cx: &mut Context<Self>) {
    let Some(entry) = self.selected.clone() else { return };
    let work = cx.background_executor().spawn(async move { data::talk(&entry) });
    self.detail._talk = Some(cx.spawn(async move |this, cx| {
      let talk = work.await;
      let _ = this.update(cx, |this, cx| {
        this.detail.talk = Some(talk);
        cx.notify();
      });
    }));
  }

  /// Shows a part of a pull request, reading it the first time.
  fn show_part(&mut self, part: Part, cx: &mut Context<Self>) {
    self.detail.part = part;
    cx.notify();
    let Some(entry) = self.selected.clone() else { return };
    let (number, provider) = (entry.issue.number, entry.source.provider());
    // Only GitHub gives the changes and checks; the tab says so for the others.
    if provider != Provider::GitHub {
      return;
    }
    match part {
      Part::Code if self.detail.changes.is_none() => {
        let work = cx.background_executor().spawn(async move {
          let signed = &entry.source.signed;
          ws_hosting::pull_request_diff(&signed.connection, &signed.repository, number).map_err(|error| error.user_message().to_string())
        });
        self.detail._part = Some(cx.spawn(async move |this, cx| {
          let diff = work.await;
          let _ = this.update(cx, |this, cx| {
            this.detail.changes = Some(diff.map(|diff| {
              let shown = parse_patch(&diff.patch).ok().filter(|files| !files.is_empty()).map(|files| ShownDiff::new(files, &diff.patch, cx));
              Changes { shown, omitted: diff.omitted }
            }));
            cx.notify();
          });
        }));
      }
      Part::Checks if self.detail.checks.is_none() => {
        let work = cx.background_executor().spawn(async move {
          let signed = &entry.source.signed;
          ws_hosting::review_status(&signed.connection, &signed.repository, number)
            .map(|status| (status.checks, status.checks_incomplete))
            .map_err(|error| error.user_message().to_string())
        });
        self.detail._part = Some(cx.spawn(async move |this, cx| {
          let checks = work.await;
          let _ = this.update(cx, |this, cx| {
            this.detail.checks = Some(checks);
            cx.notify();
          });
        }));
      }
      _ => {}
    }
  }

  /// Posts the written comment under the chosen item.
  pub(super) fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(entry) = self.selected.clone() else { return };
    let body = self.comment.read(cx).value().trim().to_string();
    if body.is_empty() || self.detail.sending {
      return;
    }
    self.detail.sending = true;
    let key = entry.key.clone();
    let work = cx.background_executor().spawn(async move { data::comment(&entry, &body) });
    self.detail._send = Some(cx.spawn_in(window, async move |this, cx| {
      let sent = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.detail.sending = false;
        match sent {
          Ok(()) => {
            this.drafts.remove(&key);
            this.comment.update(cx, |comment, cx| comment.set_value("", window, cx));
            this.load_talk(cx);
          }
          // The text stays in the field, to be sent again.
          Err(error) => window.push_notification(Notification::error(trf("inboxCommentFailed", &[&error])), cx),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// The chosen item; nothing while there is none.
  pub(super) fn render_detail(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let Some(entry) = self.selected.clone() else {
      return div().into_any_element();
    };
    let pull = entry.issue.pull.is_some();
    let part = if pull { self.detail.part } else { Part::Summary };
    let tabs = pull.then(|| {
      let selected = Part::ALL.iter().position(|listed| *listed == part).unwrap_or_default();
      TabBar::new("inbox-parts")
        .underline()
        .selected_index(selected)
        .on_click(cx.listener(|this, at: &usize, _, cx| {
          if let Some(part) = Part::ALL.get(*at) {
            this.show_part(*part, cx);
          }
        }))
        .children([tr("inboxSummary"), tr("commonCode"), tr("reviewChecks")].map(|words| Tab::new().cursor_pointer().label(words)))
    });
    let body = match part {
      Part::Summary => self.render_summary(&entry, cx),
      Part::Code => self.render_changes(&entry, cx),
      Part::Checks => self.render_checks(&entry, cx),
    };
    v_flex()
      .size_full()
      .min_w_0()
      .min_h_0()
      .child(
        div().flex_none().px_2().pt_2().child(
          Button::new("inbox-back")
            .ghost()
            .small()
            .cursor_pointer()
            .icon(Icon::new(gpui_kit::component::IconName::ArrowLeft))
            .label(tr("commonBack"))
            .on_click(cx.listener(|this, _, window, cx| this.close_item(window, cx))),
        ),
      )
      .child(self.render_heading(&entry, cx))
      .children(tabs.map(|tabs| div().flex_none().px_4().child(tabs)))
      .child(div().flex_1().min_h_0().w_full().border_t_1().border_color(colors(cx).border).child(body))
      .into_any_element()
  }

  /// The number and state, the title, who and when, and what can be done with the item.
  fn render_heading(&self, entry: &Arc<Entry>, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let issue = &entry.issue;
    let provider = entry.source.provider();
    let (mark, color) = state_mark(entry, cx);
    let state = state_words(ItemState::of(issue));
    let kind = if issue.pull.is_some() { tr("inboxPullRequest") } else { tr("inboxIssue") };
    let assignees = if issue.assignees.is_empty() { tr("inboxUnassigned").to_string() } else { issue.assignees.join(", ") };
    let branches = issue.pull.as_ref().map(|pull| format!("{} ← {}", pull.target, pull.source));
    let facts = [
      Some(issue.author.clone()),
      Some(assignees),
      Some(trf("inboxCreated", &[&ago(&issue.created)])),
      Some(trf("inboxUpdated", &[&ago(&issue.updated)])),
      branches,
    ];
    // An item that has a conversation leads to it instead of starting another, also once it is finished.
    let linked = self.linked(cx).remove(&issue.url).map(|chat| {
      Button::new("inbox-show-session")
        .primary()
        .small()
        .cursor_pointer()
        .label(tr("inboxShowSession"))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(InboxEvent::Open(chat.clone()))))
    });
    // A finished item has nothing left to work on or review.
    let start = (linked.is_none() && issue.open).then(|| {
      let project = entry.source.project.path.clone();
      let context = entry.task_context();
      Button::new("inbox-open-session")
        .primary()
        .small()
        .cursor_pointer()
        .label(tr("inboxOpenSession"))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(InboxEvent::Compose { project: project.clone(), context: context.clone() })))
    });
    let (copied, opened) = (issue.url.clone(), issue.url.clone());
    v_flex()
      .flex_none()
      .p_4()
      .gap_2()
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .text_size(FONT_SIZE_SM)
          .text_color(muted)
          .child(Icon::empty().path(crate::connections::provider_icon(provider)).size_4())
          .child(trf("inboxKindNumber", &[&kind, &issue.number]))
          .child(h_flex().gap_1().items_center().text_color(color).child(mark).child(state))
          .child(entry.source.name.clone()),
      )
      .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(issue.title.clone()))
      .child(
        h_flex()
          .flex_wrap()
          .gap_2()
          .text_size(FONT_SIZE_SM)
          .text_color(muted)
          .child(facts.into_iter().flatten().filter(|fact| !fact.is_empty()).collect::<Vec<_>>().join("  ·  ")),
      )
      .child(
        h_flex()
          .gap_2()
          .children(linked)
          .children(start)
          .child(
            Button::new("inbox-copy-link")
              .ghost()
              .small()
              .cursor_pointer()
              .icon(Icon::empty().path("icons/copy.svg"))
              .label(tr("viewCopyLink"))
              .on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                window.push_notification(Notification::success(tr("inboxLinkCopied")), cx);
              }),
          )
          .child(
            Button::new("inbox-open-web")
              .ghost()
              .small()
              .cursor_pointer()
              .icon(Icon::empty().path("icons/external-link.svg"))
              .label(trf("inboxOpenService", &[&provider.label()]))
              .on_click(move |_, _, cx| {
                if markdown_safety::is_safe_link(&opened) {
                  cx.open_url(&opened);
                }
              }),
          ),
      )
  }

  /// The labels, the text, the activity and the comment field.
  fn render_summary(&self, entry: &Arc<Entry>, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let issue = &entry.issue;
    let labels = h_flex().flex_wrap().gap_1().children(issue.labels.iter().map(|label| label_chip(label, entry, cx)));
    let text = match issue.body.trim() {
      "" => note(tr("notesNoDescription"), cx).into_any_element(),
      body => markdown(format!("inbox-body-{}", entry.key), body, entry).into_any_element(),
    };
    let activity = match &self.detail.talk {
      None => Spinner::new().small().into_any_element(),
      Some(Err(error)) => note(error.clone(), cx).text_color(cx.theme().danger).into_any_element(),
      Some(Ok(talk)) => {
        let commits = talk.commits.iter().map(|commit| {
          h_flex()
            .gap_2()
            .items_center()
            .child(Icon::empty().path("icons/git-commit-horizontal.svg").size_3p5().text_color(muted))
            .child(div().flex_1().min_w_0().truncate().child(commit.title.clone()))
            .child(div().flex_none().text_size(FONT_SIZE_SM).text_color(muted).child(format!(
              "{}  ·  {}  ·  {}",
              commit.author,
              ago(&commit.at),
              commit.short
            )))
        });
        let comments = talk.comments.iter().map(|comment| {
          v_flex()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(palette.border)
            .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(format!("{}  ·  {}", comment.author, ago(&comment.created))))
            .child(markdown(format!("inbox-comment-{}-{}", entry.key, comment.id), &comment.body, entry))
        });
        let mut counted = trn(talk.comments.len(), "inboxComment", "inboxComments");
        if !talk.commits.is_empty() {
          counted = format!("{counted}  ·  {}", trn(talk.commits.len(), "commonCommit", "commonCommits"));
        }
        v_flex()
          .gap_2()
          .child(h_flex().gap_2().child(tr("commonActivity")).child(div().text_color(muted).child(counted)))
          .children(commits)
          .children(comments)
          .into_any_element()
      }
    };
    let empty = self.comment.read(cx).value().trim().is_empty();
    let send = Button::new("inbox-send-comment")
      .primary()
      .small()
      .cursor_pointer()
      .label(tr("commonComment"))
      .disabled(empty || self.detail.sending)
      .loading(self.detail.sending)
      .on_click(cx.listener(|this, _, window, cx| this.send_comment(window, cx)));
    let line = || div().w_full().h_px().bg(palette.border);
    div()
      .size_full()
      .overflow_y_scrollbar()
      .child(
        v_flex()
          .w_full()
          .p_4()
          .gap_4()
          .child(labels)
          .child(text)
          .child(line())
          .child(activity)
          .child(line())
          .child(v_flex().gap_2().child(Textarea::new(&self.comment)).child(h_flex().justify_end().child(send))),
      )
      .into_any_element()
  }

  /// The changed files of a pull request.
  fn render_changes(&self, entry: &Arc<Entry>, cx: &mut Context<Self>) -> AnyElement {
    if entry.source.provider() != Provider::GitHub {
      return note(tr("inboxOnlyGithub"), cx).p_4().into_any_element();
    }
    match &self.detail.changes {
      None => div().p_4().child(Spinner::new().small()).into_any_element(),
      Some(Err(error)) => note(error.clone(), cx).p_4().into_any_element(),
      Some(Ok(changes)) => {
        let omitted = (!changes.omitted.is_empty())
          .then(|| note(trf("reviewNotShownBinaryOr", &[&changes.omitted.join(", ")]), cx).flex_none().px_4().py_1().text_size(FONT_SIZE_SM));
        v_flex()
          .size_full()
          .children(changes.shown.as_ref().map(|shown| div().flex_1().min_h_0().child(shown.with_controls(shown.view(cx), cx))))
          .children(omitted)
          .into_any_element()
      }
    }
  }

  /// The checks of a pull request's latest commit.
  fn render_checks(&self, entry: &Arc<Entry>, cx: &mut Context<Self>) -> AnyElement {
    if entry.source.provider() != Provider::GitHub {
      return note(tr("inboxOnlyGithub"), cx).p_4().into_any_element();
    }
    let (checks, incomplete) = match &self.detail.checks {
      None => return div().p_4().child(Spinner::new().small()).into_any_element(),
      Some(Err(error)) => return note(error.clone(), cx).p_4().into_any_element(),
      // An empty list that is short does not say that the pull request has no checks.
      Some(Ok((checks, false))) if checks.is_empty() => return note(tr("reviewNoChecks"), cx).p_4().into_any_element(),
      Some(Ok((checks, incomplete))) => (checks, *incomplete),
    };
    let palette = colors(cx);
    let theme = cx.theme();
    let rows = checks.iter().enumerate().map(|(at, check)| {
      let (icon, words, color) = match (check.status.as_str(), check.conclusion.as_deref()) {
        ("completed", Some("success")) => ("icons/circle-check.svg", tr("reviewPassed").to_string(), theme.success),
        ("completed", Some("failure" | "timed_out")) => ("icons/circle-x.svg", tr("reviewFailed").to_string(), theme.danger),
        ("completed", other) => ("icons/circle-off.svg", other.unwrap_or_default().replace('_', " "), theme.muted_foreground),
        ("in_progress", _) => ("icons/circle-dot.svg", tr("commonRunningLower").to_string(), theme.warning),
        _ => ("icons/circle-dot.svg", tr("commonWaiting").to_string(), theme.warning),
      };
      let details = check.url.clone().filter(|url| markdown_safety::is_safe_link(url)).map(|url| {
        // Two runs may share a name, so the row's place is part of the id.
        Button::new(SharedString::from(format!("inbox-check-{at}-{}", check.name)))
          .ghost()
          .small()
          .cursor_pointer()
          .label(tr("extensionsDetails"))
          .icon(Icon::empty().path("icons/external-link.svg"))
          .on_click(move |_, _, cx| cx.open_url(&url))
      });
      h_flex()
        .w_full()
        .px_4()
        .py_2()
        .gap_3()
        .items_center()
        .border_b_1()
        .border_color(palette.border)
        .child(Icon::empty().path(icon).size_4().text_color(color))
        .child(v_flex().flex_1().min_w_0().child(div().truncate().child(check.name.clone())).when(!check.app.is_empty(), |names| {
          names.child(div().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(check.app.clone()))
        }))
        .child(div().text_color(color).child(words))
        .children(details)
    });
    // Said above the rows, where it is seen before the list is taken for the whole of it.
    let partial = incomplete.then(|| note(tr("reviewChecksIncomplete"), cx).px_4().py_2());
    div().size_full().overflow_y_scrollbar().child(v_flex().w_full().children(partial).children(rows)).into_any_element()
  }
}
