//! The dialog that opens a pull request (a merge request on GitLab) for the current branch.

use crate::strings::{tr, trf};
use crate::theme::{FONT_SIZE, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputState, TextareaState},
    label::Label,
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, WindowExt as _,
  },
  *,
};
use ws_hosting::{Accounts, NewPullRequest, Provider, PullRequest, RepoRef};

/// What the form tells the window: the pull request was opened, or the service refused the token.
pub(crate) enum PullRequestEvent {
  Opened(PullRequest),
  /// The token is not allowed to open pull requests (or was rejected): the account has a problem to show.
  Refused,
}

impl EventEmitter<PullRequestEvent> for PullRequestForm {}

/// Collects the fields needed to create a pull request on the repository host.
pub(crate) struct PullRequestForm {
  remote_url: String,
  accounts: Accounts,
  source: String,
  /// The branch has commits the remote does not have yet: the pull request would not show them.
  unpushed: usize,
  published: bool,
  title: Entity<InputState>,
  description: Entity<TextareaState>,
  target: Entity<InputState>,
  /// The number of the issue or work item to link; may stay empty.
  work_item: Entity<InputState>,
  /// Whether the repository is on Azure DevOps, which calls that a work item.
  azure: bool,
  draft: bool,
  busy: bool,
  error: Option<SharedString>,
  /// The service says beforehand that the token may not open a pull request here.
  refused: Option<SharedString>,
  /// See [`PullRequestTarget::conversations`].
  conversations: Vec<Vec<ws_conversation::Item>>,
}

/// What the form needs to know about the repository and the branch.
pub(crate) struct PullRequestTarget {
  pub remote_url: String,
  pub source: String,
  pub unpushed: usize,
  pub published: bool,
  pub suggested_title: String,
  pub suggested_description: String,
  /// The branch the request should go into; the repository's default one when not given.
  pub base: Option<String>,
  /// The issue or work item the field starts with.
  pub work_item: Option<u64>,
  /// The transcripts of the conversations whose work is on the branch; the request closes the issues they were started from.
  pub conversations: Vec<Vec<ws_conversation::Item>>,
}

impl PullRequestForm {
  /// The address of the remote the pull request is for.
  pub fn remote_url(&self) -> &str {
    &self.remote_url
  }

  /// Initialize request fields and the repository target selected by the workspace.
  pub fn new(accounts: Accounts, target: PullRequestTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let title = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonTitleRequired")).default_value(target.suggested_title.clone()));
    let description =
      cx.new(|cx| TextareaState::new(window, cx).placeholder(tr("commonDescription")).default_value(target.suggested_description.clone()));
    let base =
      cx.new(|cx| InputState::new(window, cx).placeholder(tr("prLoadingDefaultBranch")).default_value(target.base.clone().unwrap_or_default()));
    let number = target.work_item.map(|number| number.to_string()).unwrap_or_default();
    let work_item = cx.new(|cx| InputState::new(window, cx).placeholder(tr("prNumberOptional")).default_value(number));
    // Which service it is only chooses the field's caption, and is read from the address so that the dialog opens at once.
    let azure =
      accounts.items.iter().any(|account| account.provider == Provider::AzureDevOps && RepoRef::for_account(account, &target.remote_url).is_some());
    let this = Self {
      remote_url: target.remote_url.clone(),
      accounts: accounts.clone(),
      source: target.source,
      unpushed: target.unpushed,
      published: target.published,
      title,
      description,
      target: base,
      work_item,
      azure,
      draft: false,
      busy: false,
      error: None,
      refused: None,
      conversations: target.conversations,
    };
    // The branch the repository's pull requests go into by default fills the target field.
    let url = target.remote_url;
    this.check_permission(url.clone(), cx);
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts.for_remote(&url, &accounts.keychain()).ok_or(tr("prNoConnectedAccount"))?;
      ws_hosting::default_branch(&connection, &repository)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        if let Ok(branch) = result {
          if this.target.read(cx).value().is_empty() {
            this.target.update(cx, |input, cx| input.set_value(branch, window, cx));
          }
        }
        this.target.update(cx, |input, cx| input.set_placeholder("main", window, cx));
      });
    })
    .detach();
    this
  }

  /// Asks the service, without changing anything, whether the token may open a pull request, so that a missing permission is
  /// explained before the form is filled in.
  fn check_permission(&self, url: String, cx: &mut Context<Self>) {
    let accounts = self.accounts.clone();
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts.for_remote(&url, &accounts.keychain())?;
      let provider = connection.account.provider;
      let allowed = ws_hosting::verify_permissions(&connection, &repository, &url).pull_requests;
      (allowed == Some(false)).then(|| trf("prTokenMayNotOpenPull", &[&provider.pull_request_permission()]))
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

  /// Validate and submit the pull request form to its owner.
  fn create(&mut self, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    let title = self.title.read(cx).value().trim().to_string();
    let target = self.target.read(cx).value().trim().to_string();
    if title.is_empty() || target.is_empty() {
      self.error = Some(tr("prEnterTitleBranch").into());
      cx.notify();
      return;
    }
    if target == self.source {
      self.error = Some(tr("prBranchGoIntoFailed").into());
      cx.notify();
      return;
    }
    // A number copied from the service may carry its `#`.
    let written = self.work_item.read(cx).value().trim().trim_start_matches('#').to_string();
    let work_item = written.parse::<u64>().ok().filter(|number| *number > 0);
    if !written.is_empty() && work_item.is_none() {
      self.error = Some(tr("prEnterNumberOnly").into());
      cx.notify();
      return;
    }
    let description = self.description.read(cx).value().to_string();
    let mut new = NewPullRequest { title, description, source: self.source.clone(), target, draft: self.draft, work_item };
    let (accounts, url, conversations) = (self.accounts.clone(), self.remote_url.clone(), self.conversations.clone());
    self.busy = true;
    self.error = None;
    cx.notify();
    let work = cx.background_executor().spawn(async move {
      let (connection, repository) = accounts
        .for_remote(&url, &accounts.keychain())
        .ok_or_else(|| ws_hosting::HostingError::new(ws_hosting::ErrorKind::Auth, tr("prAccountRepository")))?;
      // Added only now, when the repository is known: an issue of another one must not be named by number here.
      let name = format!("{}/{}", repository.namespace, repository.name);
      for items in &conversations {
        new.description = ws_conversation::closing_description(&new.description, ws_conversation::linked_issue(items, &name));
      }
      ws_hosting::create_pull_request(&connection, &repository, &new)
    });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        match result {
          Ok(request) => cx.emit(PullRequestEvent::Opened(request)),
          Err(error) => {
            if error.is_credential_problem() {
              cx.emit(PullRequestEvent::Refused);
            }
            this.error = Some(error.user_message().into());
          }
        }
        cx.notify();
      });
    })
    .detach();
  }
}

impl Render for PullRequestForm {
  /// Display the branches and fields that will be sent when the request is submitted.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let warning = if !self.published {
      Some(tr("prBranchNot").to_string())
    } else if self.unpushed > 0 {
      Some(trf("prCommitSBranch", &[&self.unpushed]))
    } else {
      None
    };
    let field = |caption: &'static str, content: AnyElement| {
      v_flex().gap_1p5().child(Label::new(caption).text_color(muted).text_size(FONT_SIZE_SM)).child(content)
    };
    v_flex()
      .text_size(FONT_SIZE)
      .gap_4()
      .child(Label::new(trf("prIntoBranchBelow", &[&self.source])).text_color(muted))
      .when_some(warning, |form, warning| form.child(Label::new(warning).text_size(FONT_SIZE_SM).text_color(cx.theme().warning)))
      .when_some(self.refused.clone(), |form, refused| form.child(Label::new(refused).text_size(FONT_SIZE_SM).text_color(cx.theme().warning)))
      .child(field(tr("commonTitle"), crate::components::soft_input(&self.title, cx).into_any_element()))
      .child(field(tr("commonDescription"), crate::components::soft_textarea(&self.description, cx).h(px(110.)).into_any_element()))
      .child(field(tr("prTargetBranch"), crate::components::soft_input(&self.target, cx).into_any_element()))
      .child(field(
        if self.azure { tr("prWorkItem") } else { tr("inboxIssue") },
        crate::components::soft_input(&self.work_item, cx).into_any_element(),
      ))
      .child(h_flex().gap_2().items_center().child(Label::new(tr("prOpenDraft")).flex_1()).child(
        Switch::new("pull-request-draft").accessibility_label(tr("prDraftPullRequest")).checked(self.draft).on_change(cx.listener(
          |this, checked: &bool, _, cx| {
            this.draft = *checked;
            cx.notify();
          },
        )),
      ))
      .when_some(self.error.clone(), |form, error| form.child(Label::new(error).text_color(cx.theme().danger)))
      .child(
        h_flex()
          .gap_2()
          .justify_end()
          .child(Button::new("pull-request-cancel").label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(
            Button::new("pull-request-create")
              .label(if self.busy { tr("commonOpening") } else { tr("commonCreatePull") })
              .primary()
              .loading(self.busy)
              .disabled(self.busy || !self.published)
              .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
          ),
      )
  }
}
