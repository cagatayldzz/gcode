//! The Issues view: the issues of the open project's repository on its host (GitHub, GitLab), read and changed through the account that
//! serves the repository. The list is in the sidebar, the chosen issue's page in the main area. Nothing is kept locally: the host is the
//! one source, so what is opened or closed here shows on the host at once, and the other way round after **Refresh**.

use crate::{
  commit_view::Load,
  components::{scrollbar_strip, soft_input, soft_textarea, time_ago},
  theme::{colors, row_divider, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::{base::Selectable as _, prelude::FluentBuilder as _};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyHeader, EmptyTitle},
    h_flex,
    input::{InputEvent, InputState, TextareaState},
    label::Label,
    notification::Notification,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  collections::HashSet,
  time::{Duration, UNIX_EPOCH},
};
use ws_hosting::{Accounts, Issue, IssueState, NewIssue};

const NO_ACCOUNT: &str = "Connect the account of this repository's host in Settings → Accounts to see its issues.";

/// Sent when an issue was chosen in the list, or its page was closed.
pub(crate) struct IssueSelected;

impl EventEmitter<IssueSelected> for IssuesPanel {}

/// The Issues view of the sidebar.
pub(crate) struct IssuesPanel {
  search: Entity<InputState>,
  accounts: Accounts,
  /// The remote of the open project, when an account serves it.
  remote: Option<String>,
  state: IssueState,
  issues: Load<Vec<Issue>>,
  /// What the list was read for, so that showing the view again does not ask again.
  loaded_for: Option<(Option<String>, IssueState)>,
  /// Renewed by every read; an answer for an older one is dropped.
  epoch: u64,
  /// The issues being closed or opened again right now, by number.
  busy: HashSet<u64>,
  /// The issue whose page shows in the main area, as it was last seen (it stays while the list no longer has it).
  selected: Option<Issue>,
  list_scroll: ScrollHandle,
  _form: Option<Subscription>,
  _search: Subscription,
}

impl IssuesPanel {
  pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter issues"));
    let subscription = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
    Self {
      search,
      accounts: Accounts::default(),
      remote: None,
      state: IssueState::Open,
      issues: Load::Loading,
      loaded_for: None,
      epoch: 0,
      busy: HashSet::new(),
      selected: None,
      list_scroll: ScrollHandle::new(),
      _form: None,
      _search: subscription,
    }
  }

  /// Tells the view which repository is open. It reads the issues when this is a different repository than the one it has.
  pub fn sync(&mut self, remote: Option<String>, accounts: Accounts, cx: &mut Context<Self>) {
    self.accounts = accounts;
    if self.loaded_for.as_ref() == Some(&(remote.clone(), self.state)) {
      return;
    }
    if self.remote != remote {
      self.select(None, cx);
    }
    self.remote = remote;
    self.load(false, cx);
  }

  /// Reads the issues again, asking the host even when it was asked a moment ago.
  pub fn reload(&mut self, cx: &mut Context<Self>) {
    self.load(true, cx);
  }

  fn load(&mut self, fresh: bool, cx: &mut Context<Self>) {
    self.loaded_for = Some((self.remote.clone(), self.state));
    self.epoch += 1;
    let epoch = self.epoch;
    let Some(url) = self.remote.clone() else {
      self.issues = Load::Failed(NO_ACCOUNT.into());
      cx.notify();
      return;
    };
    self.issues = Load::Loading;
    let (accounts, state) = (self.accounts.clone(), self.state);
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Accounts.")?;
      if fresh {
        connection.expire();
      }
      ws_hosting::issues(&connection, &repository, state)
    });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.epoch == epoch {
          this.issues = match result {
            Ok(found) => Load::Ready(found),
            Err(message) => Load::Failed(message.into()),
          };
          cx.notify();
        }
      });
    })
    .detach();
    cx.notify();
  }

  fn set_state(&mut self, state: IssueState, cx: &mut Context<Self>) {
    if self.state != state {
      self.state = state;
      self.load(false, cx);
    }
  }

  /// Shows the page of an issue in the main area, or closes it with `None`.
  pub(crate) fn select(&mut self, issue: Option<Issue>, cx: &mut Context<Self>) {
    if self.selected != issue {
      self.selected = issue;
      cx.emit(IssueSelected);
      cx.notify();
    }
  }

  pub(crate) fn selected(&self) -> Option<&Issue> {
    self.selected.as_ref()
  }

  pub(crate) fn is_busy(&self, number: u64) -> bool {
    self.busy.contains(&number)
  }

  /// Closes an issue on the host, or opens it again, and reads the list again.
  pub(crate) fn set_open(&mut self, number: u64, open: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(url) = self.remote.clone() else { return };
    if !self.busy.insert(number) {
      return;
    }
    cx.notify();
    let accounts = self.accounts.clone();
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The token for this account is not in the Keychain. Connect the account again in Settings → Accounts.")?;
      ws_hosting::set_issue_open(&connection, &repository, number, open)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.busy.remove(&number);
        match result {
          Ok(issue) => {
            if this.selected.as_ref().is_some_and(|selected| selected.number == number) {
              this.select(Some(issue), cx);
            }
            this.reload(cx);
          }
          Err(message) => window.push_notification(crate::failure(message), cx),
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Opens the form for a new issue.
  pub(crate) fn new_issue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(url) = self.remote.clone() else {
      window.push_notification(Notification::info(NO_ACCOUNT), cx);
      return;
    };
    let form = cx.new(|cx| IssueForm::new(self.accounts.clone(), url, window, cx));
    self._form = Some(cx.subscribe_in(&form, window, |this, _, event: &IssueEvent, window, cx| match event {
      IssueEvent::Created(issue) => {
        window.close_dialog(cx);
        window.push_notification(Notification::info(format!("Opened issue #{}: {}", issue.number, issue.title)), cx);
        this.state = IssueState::Open;
        this.select(Some(issue.clone()), cx);
        this.reload(cx);
      }
    }));
    window.open_dialog(cx, move |dialog, _, _| dialog.title("New issue").width(px(600.)).p_5().child(form.clone()));
  }

  /// The mark in front of an issue: open or closed.
  fn state_icon(open: bool, cx: &App) -> Icon {
    let theme = cx.theme();
    if open {
      Icon::empty().path("icons/circle-dot.svg").size_4().text_color(theme.success)
    } else {
      Icon::empty().path("icons/circle-check.svg").size_4().text_color(theme.primary)
    }
  }

  fn row(&self, issue: &Issue, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let selected = self.selected.as_ref().is_some_and(|chosen| chosen.number == issue.number);
    let mut meta = vec![format!("#{}", issue.number)];
    if !issue.author.is_empty() {
      meta.push(issue.author.clone());
    }
    if issue.created > 0 {
      meta.push(time_ago(UNIX_EPOCH + Duration::from_secs(issue.created)));
    }
    if issue.comments > 0 {
      meta.push(format!("{} comment{}", issue.comments, if issue.comments == 1 { "" } else { "s" }));
    }
    let chosen = issue.clone();
    h_flex()
      .id(SharedString::from(format!("issue-{}", issue.number)))
      .gap_2p5()
      .px_3()
      .py_2()
      .items_start()
      .border_b_1()
      .border_color(row_divider(&palette))
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.selected))
      .hover(|row| row.bg(if selected { palette.selected_hover } else { palette.hover }))
      .child(div().flex_none().pt_0p5().child(Self::state_icon(issue.open, cx)))
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(issue.title.clone()).font_weight(FontWeight::SEMIBOLD).truncate())
          .child(Label::new(meta.join(" · ")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).truncate()),
      )
      .on_click(cx.listener(move |this, _, _, cx| this.select(Some(chosen.clone()), cx)))
  }
}

impl Render for IssuesPanel {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let query = self.search.read(cx).value().trim().to_lowercase();
    let matches = |issue: &Issue| {
      query.is_empty()
        || issue.title.to_lowercase().contains(&query)
        || issue.author.to_lowercase().contains(&query)
        || format!("#{}", issue.number).contains(&query)
        || issue.labels.iter().any(|label| label.to_lowercase().contains(&query))
    };
    let body: AnyElement = match &self.issues {
      Load::Loading => h_flex()
        .gap_2()
        .px_3()
        .py_2()
        .items_center()
        .child(Spinner::new().small())
        .child(Label::new("Loading the issues…").text_color(theme.muted_foreground))
        .into_any_element(),
      Load::Failed(message) => Label::new(message.clone())
        .px_3()
        .py_2()
        .text_color(if self.remote.is_some() { theme.danger } else { theme.muted_foreground })
        .into_any_element(),
      Load::Ready(found) => {
        let rows: Vec<AnyElement> = found.iter().filter(|issue| matches(issue)).map(|issue| self.row(issue, cx).into_any_element()).collect();
        if rows.is_empty() {
          let text = match (found.is_empty(), self.state) {
            (false, _) => "No matching issues.",
            (true, IssueState::Open) => "No open issues.",
            (true, IssueState::Closed) => "No closed issues.",
          };
          Label::new(text).px_3().py_2().text_color(theme.muted_foreground).into_any_element()
        } else {
          v_flex().children(rows).into_any_element()
        }
      }
    };
    let state_button = |id: &'static str, label: &'static str, state: IssueState| {
      Button::new(id)
        .ghost()
        .xsmall()
        .label(label)
        .selected(self.state == state)
        .on_click(cx.listener(move |this, _, _, cx| this.set_state(state, cx)))
    };
    let overflows = self.list_scroll.max_offset().y > px(0.);
    v_flex()
      .size_full()
      .child(
        h_flex().px_3().pt_3().pb_2().items_center().justify_between().child(Label::new("Issues").font_weight(FontWeight::SEMIBOLD)).child(
          h_flex()
            .gap_1()
            .child(
              Button::new("issues-new")
                .ghost()
                .xsmall()
                .icon(Icon::empty().path("icons/plus.svg").size_4())
                .tooltip("New issue")
                .on_click(cx.listener(|this, _, window, cx| this.new_issue(window, cx))),
            )
            .child(
              Button::new("issues-refresh")
                .ghost()
                .xsmall()
                .icon(Icon::empty().path("icons/refresh-cw.svg").size_4())
                .tooltip("Refresh")
                .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            ),
        ),
      )
      .child(div().flex_none().px_3().pb_2().child(
        h_flex().gap_1().child(state_button("issues-open", "Open", IssueState::Open)).child(state_button(
          "issues-closed",
          "Closed",
          IssueState::Closed,
        )),
      ))
      .child(div().flex_none().px_3().pb_1().border_b_1().border_color(palette.border).child(soft_input(&self.search, cx).bg(palette.background)))
      .child(
        h_flex()
          .flex_1()
          .min_h_0()
          .bg(palette.background)
          .child(
            div()
              .flex_1()
              .min_w_0()
              .h_full()
              .child(v_flex().id("issues-list").size_full().overflow_y_scroll().track_scroll(&self.list_scroll).child(body)),
          )
          .when(overflows, |row| row.child(scrollbar_strip(&self.list_scroll, "issues-scrollbar", cx))),
      )
  }
}

/// The page of the chosen issue, in the main area: its title, who opened it and when, its labels and text, and the buttons to open it
/// on the host and to close it or open it again.
pub(crate) struct IssuePage {
  panel: Entity<IssuesPanel>,
  _observer: Subscription,
}

impl IssuePage {
  pub fn new(panel: Entity<IssuesPanel>, cx: &mut Context<Self>) -> Self {
    let observer = cx.observe(&panel, |_, _, cx| cx.notify());
    Self { panel, _observer: observer }
  }
}

impl Render for IssuePage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let Some(issue) = self.panel.read(cx).selected().cloned() else {
      return Empty::new().size_full().child(EmptyHeader::new().title(EmptyTitle::new().child("Select an issue"))).into_any_element();
    };
    let busy = self.panel.read(cx).is_busy(issue.number);
    let (number, open, url) = (issue.number, issue.open, issue.url.clone());
    let mut meta = vec![format!("#{} {}", issue.number, if issue.open { "opened" } else { "closed" })];
    if !issue.author.is_empty() {
      meta.push(format!("by {}", issue.author));
    }
    if issue.created > 0 {
      meta.push(time_ago(UNIX_EPOCH + Duration::from_secs(issue.created)));
    }
    if issue.comments > 0 {
      meta.push(format!("{} comment{}", issue.comments, if issue.comments == 1 { "" } else { "s" }));
    }
    let labels = issue.labels.iter().map(|label| {
      div().px_1p5().rounded_md().bg(theme.primary.opacity(0.14)).text_size(FONT_SIZE_SM).text_color(theme.primary).child(label.clone())
    });
    let text = if issue.body.trim().is_empty() {
      Label::new("No description provided.").text_color(palette.text_secondary)
    } else {
      Label::new(issue.body.clone())
    };
    v_flex()
      .size_full()
      .bg(palette.background)
      .text_size(FONT_SIZE)
      .child(
        h_flex()
          .gap_3()
          .p_6()
          .items_start()
          .border_b_1()
          .border_color(palette.border)
          .child(div().flex_none().pt_1().child(IssuesPanel::state_icon(issue.open, cx).size_5()))
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .gap_1p5()
              .child(Label::new(issue.title.clone()).text_2xl().font_weight(FontWeight::SEMIBOLD))
              .child(Label::new(meta.join(" · ")).text_color(palette.text_secondary))
              .child(h_flex().gap_2().flex_wrap().children(labels))
              .child(
                h_flex()
                  .gap_2()
                  .pt_1()
                  .items_center()
                  .child(
                    Button::new("issue-toggle")
                      .small()
                      .outline()
                      .label(if open { "Close issue" } else { "Reopen issue" })
                      .loading(busy)
                      .disabled(busy)
                      .on_click(cx.listener(move |this, _, window, cx| {
                        this.panel.update(cx, |panel, cx| panel.set_open(number, !open, window, cx));
                      })),
                  )
                  .child(
                    Button::new("issue-browser")
                      .small()
                      .outline()
                      .icon(Icon::empty().path("icons/external-link.svg").size_4())
                      .label("Open in browser")
                      .disabled(url.is_empty())
                      .on_click(move |_, _, cx| cx.open_url(&url)),
                  ),
              ),
          )
          .child(
            Button::new("issue-page-close")
              .ghost()
              .small()
              .icon(Icon::empty().path("icons/x.svg"))
              .tooltip("Close")
              .on_click(cx.listener(|this, _, _, cx| this.panel.update(cx, |panel, cx| panel.select(None, cx)))),
          ),
      )
      .child(div().id("issue-page-body").flex_1().min_h_0().overflow_y_scroll().p_6().child(text))
      .into_any_element()
  }
}

/// What the form tells the view.
enum IssueEvent {
  Created(Issue),
}

impl EventEmitter<IssueEvent> for IssueForm {}

/// The dialog that opens an issue.
struct IssueForm {
  accounts: Accounts,
  remote_url: String,
  title: Entity<InputState>,
  description: Entity<TextareaState>,
  busy: bool,
  error: Option<SharedString>,
}

impl IssueForm {
  fn new(accounts: Accounts, remote_url: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title (required)"));
    let description = cx.new(|cx| TextareaState::new(window, cx).placeholder("Description"));
    Self { accounts, remote_url, title, description, busy: false, error: None }
  }

  fn create(&mut self, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    let title = self.title.read(cx).value().trim().to_string();
    if title.is_empty() {
      self.error = Some("Enter a title for the issue.".into());
      cx.notify();
      return;
    }
    let new = NewIssue { title, description: self.description.read(cx).value().to_string() };
    let (accounts, url) = (self.accounts.clone(), self.remote_url.clone());
    self.busy = true;
    self.error = None;
    cx.notify();
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or("The account for this repository is not connected any more. Connect it again in Settings → Accounts.")?;
      ws_hosting::create_issue(&connection, &repository, &new)
    });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        match result {
          Ok(issue) => cx.emit(IssueEvent::Created(issue)),
          Err(message) => this.error = Some(message.into()),
        }
        cx.notify();
      });
    })
    .detach();
  }
}

impl Render for IssueForm {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let field = |caption: &'static str, content: AnyElement| {
      v_flex().gap_1p5().child(Label::new(caption).text_color(muted).text_size(FONT_SIZE_SM)).child(content)
    };
    v_flex()
      .text_size(FONT_SIZE)
      .gap_4()
      .child(field("Title", soft_input(&self.title, cx).into_any_element()))
      .child(field("Description", soft_textarea(&self.description, cx).h(px(160.)).into_any_element()))
      .when_some(self.error.clone(), |form, error| form.child(Label::new(error).text_color(cx.theme().danger)))
      .child(
        h_flex().gap_2().justify_end().child(Button::new("issue-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx))).child(
          Button::new("issue-create")
            .label(if self.busy { "Opening…" } else { "Create issue" })
            .primary()
            .loading(self.busy)
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
        ),
      )
  }
}
