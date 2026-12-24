//! Code review: the pull requests and issues of the open project's repository on GitHub or GitLab, or the work items of its Azure
//! DevOps project, in one list with a page that reviews the chosen one. The panel reaches the service only through [`Host::request`], which is limited to the open project's repository and signs in with the user's
//! account. What can be done with an issue lives in `ws_tracker`, which the command line tool uses too, so both behave alike.

mod link;
mod view;

use std::{
  collections::{BTreeSet, HashMap},
  sync::Arc,
  time::{Duration, Instant},
};
use ws_extensions::{
  Board, Capability, ContractVersion, Effect, Event, Extension, Fields, Host, Info, Panel, PanelSpec, Provider, Repository, View, WriteRefusals,
  NOT_TRUSTED,
};
pub use ws_tracker::{plain, Comment, Issue};
use ws_tracker::{Edit, NewIssue, Query, Reason, Requester, Service, State, Tracker};

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "code-review",
  "Code Review",
  "The pull requests and issues of the repository's host in one place: find, review, comment and hand them to an agent without leaving the app.",
  "gcode",
  "0.9.0",
  "icons/git-pull-request.svg",
)
.contributes(&["Activity bar: Code Review"])
.requires(ContractVersion::new(1, 5))
.formerly("issues");

/// How long a list that was read is shown again, when the user comes back to its tab, before the service is asked once more.
const CACHE_TTL: Duration = Duration::from_secs(60);

/// How soon after a read the Refresh button may ask the service again; pressing it more often only repeats the same request.
const REFRESH_COOLDOWN: Duration = Duration::from_secs(10);

/// A list as the service answered it, and when.
struct Cached {
  items: Vec<Issue>,
  /// Why the pull requests are missing from the list; empty when they are not.
  pulls_error: String,
  at: Instant,
}

impl Cached {
  /// Whether the list is young enough to be shown without asking the service again.
  fn fresh(&self) -> bool {
    self.at.elapsed() < CACHE_TTL
  }
}

/// The comments of one item as they were read, with what the item said about itself then: while it says the same, they are shown
/// again without a request.
struct Thread {
  updated: String,
  count: u64,
  comments: Vec<Comment>,
}

/// The most of an issue's text that goes into the message of a conversation, in characters.
const TASK_LIMIT: usize = 4_000;

/// The text of the item and the line that names it. The line `Issue #N: <address>` is what later links a pull request back to it.
fn context(item: &Issue) -> String {
  let body: String = item.body.chars().take(TASK_LIMIT).collect();
  let noun = if item.pull.is_some() { "Pull request" } else { "Issue" };
  format!("{noun} #{}: {}\n{}\n\n{}", item.number, item.url, item.title, body.trim()).trim_end().to_string()
}

/// The message that hands an item to an agent: work on an issue, or a review of a pull request.
fn task(item: &Issue) -> String {
  let ask = if item.pull.is_some() { "Review this pull request." } else { "Work on this issue." };
  format!("{ask}\n\n{}", context(item))
}

/// The identity of an item in the list. Pull requests and issues may share a number (GitLab counts them apart).
pub(crate) fn key(item: &Issue) -> String {
  format!("{}-{}", if item.pull.is_some() { "pull" } else { "issue" }, item.number)
}

/// The Code Review extension.
pub struct CodeReview;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(CodeReview)
}

impl Extension for CodeReview {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }

  /// The button of the activity bar, with the list in its sidebar and the review of an item in the main area.
  fn panel(&self) -> Option<PanelSpec> {
    Some(PanelSpec { id: "code-review", title: "Code Review", icon: "icons/git-pull-request.svg", create: || Box::new(ReviewPanel::default()) })
  }
}

/// Which state the listed items are in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
  #[default]
  Open,
  /// Closed without being merged.
  Closed,
  /// Pull requests that were merged.
  Merged,
}

impl Status {
  /// The position in the cache of the list the status is read from: the services answer closed and merged together.
  fn index(self) -> usize {
    usize::from(self != Status::Open)
  }

  /// Whether an item of the read list belongs to this status.
  fn holds(self, item: &Issue) -> bool {
    let merged = item.pull.as_ref().is_some_and(|pull| pull.merged);
    // The service already answered for open or closed; only it knows which states of its own count as open. What is left to tell apart
    // is that closed and merged pull requests come together.
    match self {
      Status::Open => true,
      Status::Closed => !merged,
      Status::Merged => merged,
    }
  }
}

/// Which kind of item the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope {
  #[default]
  All,
  Pulls,
  Issues,
}

/// What the user has to do with the listed items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Participation {
  #[default]
  Everyone,
  /// Wrote it, is assigned to it or was asked to review it.
  Involved,
  ReviewRequested,
  Authored,
  Assigned,
}

/// The order of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Order {
  #[default]
  Newest,
  Updated,
}

/// The text of a new issue that is being written, and the repository it will go to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
  pub title: String,
  pub body: String,
  /// The labels, assignees and milestone as the user typed them (names separated by commas).
  pub labels: String,
  pub assignees: String,
  pub milestone: String,
  /// The address of the repository the draft was reviewed for; publishing refuses to go to another.
  pub target: String,
  /// The kind of work item (Azure DevOps only).
  pub kind: String,
}

/// What the forms offer to choose from: the names that exist in the repository. Read when a form opens; a failure leaves them empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Choices {
  pub labels: Vec<String>,
  pub milestones: Vec<String>,
  pub people: Vec<String>,
}

/// The state of the panel: the list that was read, what is chosen and what is being written.
pub struct ReviewPanel {
  pub(crate) status: Status,
  pub(crate) scope: Scope,
  pub(crate) who: Participation,
  pub(crate) order: Order,
  /// Only items with this label are listed.
  pub(crate) label: Option<String>,
  /// The items the user pinned to the top, by [`key`]; kept in the extension's own data for the project.
  pub(crate) pinned: BTreeSet<String>,
  /// Whether the comment field shows the preview of its text instead of the text being written.
  pub(crate) previewing: bool,
  /// The connected account's name, which the participation filter compares with.
  login: Option<String>,
  /// Why the pull requests could not be read while the issues could.
  pub(crate) pulls_error: String,
  pub(crate) repository_name: String,
  pub(crate) items: Vec<Issue>,
  pub(crate) query: String,
  pub(crate) selected: Option<Issue>,
  /// The comments under the chosen issue, and why they could not be read.
  pub(crate) comments: Vec<Comment>,
  pub(crate) comments_error: String,
  /// The project boards that were asked for: of the chosen issue, or with no issue chosen of the repository.
  pub(crate) boards: Option<Result<Vec<Board>, String>>,
  /// What the account's token is known not to allow, as of the last time an item or the form was opened or an action was tried.
  pub(crate) refusals: WriteRefusals,
  pub(crate) composing: bool,
  pub(crate) reviewing: bool,
  /// Whether the chosen issue is being edited in the main area.
  pub(crate) editing: bool,
  /// Whether the chosen issue waits for the user to confirm that it is deleted.
  pub(crate) confirm_delete: bool,
  pub(crate) draft: Draft,
  /// The kind of work item chosen in the form (Azure DevOps only).
  pub(crate) kind: String,
  /// Why the chosen issue is closed, when the service keeps a reason.
  pub(crate) reason: Reason,
  /// The comment being written under the chosen issue. The field gets a new id after each send, which empties it.
  pub(crate) comment_serial: u32,
  /// The comment whose text is being changed in the comment field, and the comment that asks to be deleted.
  pub(crate) editing_comment: Option<String>,
  pub(crate) deleting_comment: Option<String>,
  /// The text the comment field starts with: that of the comment being changed.
  pub(crate) comment_text: String,
  /// Gives the fields of the edit form new ids each time it opens, so they start from the issue and not from an earlier try.
  pub(crate) edit_serial: u32,
  pub(crate) choices: Choices,
  pub(crate) error: String,
  /// Whether the failure in `error` was the account's credentials being refused, as the host reported it.
  pub(crate) credential_refused: bool,
  pub(crate) form_error: String,
  pub(crate) loaded: bool,
  /// Whether a read that the interface does not wait for is queued or running; the Refresh button waits for it to end.
  pub(crate) loading: bool,
  /// Whether the queued read must ask the service even if the cached list is still fresh (the user pressed Refresh).
  force: bool,
  /// The last list read for each state (open, closed), so that coming back to one needs no new request.
  cache: [Option<Cached>; 2],
  /// The comments read for each item, by [`key`], so that going back and forth between items asks the service once.
  threads: HashMap<String, Thread>,
  /// How many open items the activity button counts.
  pub(crate) badge: usize,
  /// The service of the open project's repository, as of the last event.
  pub(crate) provider: Option<Provider>,
}

impl Default for ReviewPanel {
  /// A panel that has read nothing yet.
  fn default() -> Self {
    Self {
      status: Status::Open,
      scope: Scope::All,
      who: Participation::Everyone,
      order: Order::Newest,
      label: None,
      pinned: BTreeSet::new(),
      previewing: false,
      login: None,
      pulls_error: String::new(),
      repository_name: String::new(),
      items: Vec::new(),
      query: String::new(),
      selected: None,
      comments: Vec::new(),
      comments_error: String::new(),
      boards: None,
      refusals: WriteRefusals::default(),
      composing: false,
      reviewing: false,
      editing: false,
      confirm_delete: false,
      draft: Draft::default(),
      kind: "Task".into(),
      reason: Reason::Completed,
      comment_serial: 0,
      editing_comment: None,
      deleting_comment: None,
      comment_text: String::new(),
      edit_serial: 0,
      choices: Choices::default(),
      error: String::new(),
      credential_refused: false,
      form_error: String::new(),
      loaded: false,
      loading: false,
      force: false,
      cache: [None, None],
      threads: HashMap::new(),
      badge: 0,
      provider: None,
    }
  }
}

/// Reaches the service through the host, which limits every request to the open repository.
struct HostIo<'a>(&'a dyn Host);

impl Requester for HostIo<'_> {
  /// A request of the tracker, as the host answers it.
  fn request(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    self.0.request(method, path, body)
  }
}

/// The service a provider of the contract stands for.
fn service(provider: Provider) -> Service {
  match provider {
    Provider::GitHub => Service::GitHub,
    Provider::GitLab => Service::GitLab,
    Provider::AzureDevOps => Service::AzureDevOps,
  }
}

/// Runs `work` with the tracker of the open project's repository. A project that is not trusted and a repository without a connected
/// account are refused with the message that says what to do.
fn with_tracker<T>(host: &dyn Host, work: impl FnOnce(&Tracker, &Repository) -> Result<T, String>) -> Result<T, String> {
  // The account's token is only used for a project the user trusts.
  if !host.allows(Capability::Network) {
    return Err(NOT_TRUSTED.into());
  }
  let repository =
    host.repository().ok_or("Connect the account of this repository's host in Settings → Git accounts to see its pull requests and issues.")?;
  let io = HostIo(host);
  work(&Tracker::new(service(repository.provider), repository.path.clone(), &io), &repository)
}

/// Like [`with_tracker`], for comments and state changes of a pull request when `pull` is set.
fn with_item<T>(host: &dyn Host, pull: bool, work: impl FnOnce(&Tracker) -> Result<T, String>) -> Result<T, String> {
  with_tracker(host, |_, repository| {
    let io = HostIo(host);
    let tracker = Tracker::new(service(repository.provider), repository.path.clone(), &io);
    work(&if pull { tracker.on_pulls() } else { tracker })
  })
}

/// The item as the service has it now.
fn fresh(host: &dyn Host, item: &Issue) -> Result<Issue, String> {
  with_tracker(host, |tracker, _| if item.pull.is_some() { tracker.get_pull(item.number) } else { tracker.get_issue(item.number) })
}

/// The names in a text typed in a form, separated by commas or line breaks.
fn split_names(text: &str) -> Vec<String> {
  text.split([',', '\n']).map(str::trim).filter(|name| !name.is_empty()).map(str::to_string).collect()
}

/// The names in `wanted` that `have` does not hold, without regard to case.
fn missing(wanted: &[String], have: &[String]) -> Vec<String> {
  wanted.iter().filter(|name| !have.iter().any(|other| other.eq_ignore_ascii_case(name))).cloned().collect()
}

impl ReviewPanel {
  /// The pull requests and issues that were read.
  pub fn items(&self) -> &[Issue] {
    &self.items
  }

  /// The comments under the issue shown in the main area.
  pub fn comments(&self) -> &[Comment] {
    &self.comments
  }

  /// The issue shown in the main area.
  pub fn selected(&self) -> Option<&Issue> {
    self.selected.as_ref()
  }

  /// Why changing the issue, or with `pull` the pull request, would be refused.
  pub(crate) fn change_refusal(&self, pull: bool) -> Option<&String> {
    if pull {
      self.refusals.pulls.as_ref()
    } else {
      self.refusals.issues.as_ref()
    }
  }

  /// Why a comment would be refused. A pull request takes comments from a token that may write either of the two.
  pub(crate) fn comment_refusal(&self, pull: bool) -> Option<&String> {
    self.change_refusal(pull).filter(|_| !pull || self.refusals.issues.is_some())
  }

  /// Asks the host again what is allowed and, when the action is not, gives the effect that says why instead of sending it.
  fn refused(&mut self, host: &dyn Host, why: impl Fn(&Self) -> Option<&String>) -> Option<Vec<Effect>> {
    self.refusals = host.write_refusals();
    why(self).map(|reason| vec![Effect::Error(reason.clone())])
  }

  /// The id of the field in which a comment is written.
  pub fn comment_field(&self) -> String {
    format!("comment-{}", self.comment_serial)
  }

  /// What is written in the comment field. While its preview is shown there is no field, so the kept text is the one.
  fn written(&self, fields: &Fields) -> String {
    if self.previewing {
      self.comment_text.trim().to_string()
    } else {
      fields.get(&self.comment_field()).trim().to_string()
    }
  }

  /// The id of a field of the edit form.
  pub(crate) fn edit_field(&self, name: &str) -> String {
    format!("edit-{name}-{}", self.edit_serial)
  }

  /// Reads the chosen list and updates the number on the activity button.
  fn load(&mut self, host: &dyn Host) {
    self.fetch(host);
    // A failed load has nothing to count.
    if !self.error.is_empty() {
      self.badge = 0;
    } else {
      self.count_open(host);
    }
  }

  /// Sets the number on the activity button to the open items: the read list when it is the open one, otherwise the cached open list
  /// or a separate read, so that the closed list never leaves the number behind. A failed read keeps the number that was known.
  fn count_open(&mut self, host: &dyn Host) {
    if self.status == Status::Open {
      self.badge = self.items.len();
    } else if let Some(open) = self.cache[0].as_ref().filter(|cached| cached.fresh()) {
      self.badge = open.items.len();
    } else if let Ok((items, pulls_error)) = Self::read(host, Status::Open) {
      self.badge = items.len();
      self.cache[0] = Some(Cached { items, pulls_error, at: Instant::now() });
    }
  }

  /// Forgets what was read, because the user changed something and every list may differ now, and reads the shown list again.
  fn changed(&mut self, host: &dyn Host) {
    self.cache = [None, None];
    self.load(host);
  }

  /// Reads the pull requests and issues of one state. A token that may read issues but not pull requests still gets the issues; the
  /// second value then says why the others are missing.
  fn read(host: &dyn Host, status: Status) -> Result<(Vec<Issue>, String), String> {
    let open = status == Status::Open;
    with_tracker(host, |tracker, _| {
      let mut items = tracker.list(&Query { state: if open { State::Open } else { State::Closed }, limit: 200, ..Query::default() })?;
      let pulls_error = match tracker.pulls(open, 200) {
        Ok(pulls) => {
          items.extend(pulls);
          String::new()
        }
        Err(message) => message,
      };
      Ok((items, pulls_error))
    })
  }

  /// Reads the lists again without disturbing the user: the chosen item and a draft stay, and when the service does not answer, the
  /// list and the number that were known stay too. The chosen item takes the state the service now reports.
  fn refresh(&mut self, host: &dyn Host) {
    // A panel that has read nothing yet waits for its own start.
    if !self.loaded {
      return;
    }
    let Ok((items, pulls_error)) = Self::read(host, self.status) else { return };
    self.cache[self.status.index()] = Some(Cached { items: items.clone(), pulls_error: pulls_error.clone(), at: Instant::now() });
    self.items = items;
    self.pulls_error = pulls_error;
    self.error.clear();
    self.credential_refused = false;
    // The page keeps what the user is doing to the chosen item (an edit, a comment) and only takes the state the service now reports.
    if let Some(chosen) = self.selected.as_mut() {
      if let Some(found) = self.items.iter().find(|item| key(item) == key(chosen)) {
        *chosen = found.clone();
      }
    }
    self.count_open(host);
  }

  /// Reads the chosen list from the repository host into the panel.
  fn fetch(&mut self, host: &dyn Host) {
    self.loaded = true;
    self.loading = false;
    self.force = false;
    self.items.clear();
    self.pulls_error.clear();
    match Self::read(host, self.status) {
      Ok((items, pulls_error)) => {
        self.cache[self.status.index()] = Some(Cached { items: items.clone(), pulls_error: pulls_error.clone(), at: Instant::now() });
        self.items = items;
        self.pulls_error = pulls_error;
        self.error.clear();
        self.credential_refused = false;
      }
      Err(message) => {
        // The host says whether the account was the cause; the text is only shown.
        self.credential_refused = host.credential_refused();
        self.error = message;
      }
    }
  }

  /// Reads the names the forms offer, so that the user sees which labels, milestones and people exist. A failure leaves a list empty.
  fn load_choices(&mut self, host: &dyn Host) {
    self.choices = with_tracker(host, |tracker, _| {
      Ok(Choices {
        labels: tracker.labels().map(|labels| labels.into_iter().map(|label| label.name).collect()).unwrap_or_default(),
        milestones: tracker
          .milestones()
          .map(|all| all.into_iter().filter(|milestone| milestone.open).map(|milestone| milestone.title).collect())
          .unwrap_or_default(),
        people: tracker.assignable().unwrap_or_default(),
      })
    })
    .unwrap_or_default();
  }

  /// Freezes the reviewed text and the destination before the publish action is shown.
  fn review(&mut self, fields: &Fields, host: &dyn Host) {
    let title = fields.get("title").trim().to_string();
    self.draft = Draft {
      title: title.clone(),
      body: fields.get("body").to_string(),
      labels: fields.get("labels").trim().to_string(),
      assignees: fields.get("assignees").trim().to_string(),
      milestone: fields.get("milestone").trim().to_string(),
      ..Draft::default()
    };
    if title.is_empty() {
      self.form_error = "Enter a title for the issue.".into();
      return;
    }
    let Some(repository) = host.repository() else {
      self.form_error = "Connect a GitHub, GitLab or Azure DevOps account for this repository in Settings → Git accounts.".into();
      return;
    };
    self.draft.target = repository.url;
    self.draft.kind = self.kind.clone();
    self.form_error.clear();
    self.reviewing = true;
  }

  /// Publishes the reviewed draft and selects the result after reading the open list again.
  fn create(&mut self, host: &dyn Host) -> Vec<Effect> {
    if host.repository().filter(|repository| repository.url == self.draft.target).is_none() {
      self.reviewing = false;
      self.form_error = "The repository connection changed. Review the draft again before publishing.".into();
      return Vec::new();
    }
    if let Some(effects) = self.refused(host, |panel| panel.change_refusal(false)) {
      return effects;
    }
    let draft = self.draft.clone();
    let new = NewIssue {
      title: draft.title,
      body: draft.body,
      labels: split_names(&draft.labels),
      assignees: split_names(&draft.assignees),
      milestone: draft.milestone,
      kind: draft.kind,
    };
    match with_tracker(host, |tracker, _| tracker.create(&new)) {
      Ok(created) => {
        let message = format!("Opened issue #{}: {}", created.number, created.title);
        self.composing = false;
        self.reviewing = false;
        self.form_error.clear();
        self.status = Status::Open;
        self.selected = Some(created);
        self.reset_conversation();
        self.changed(host);
        vec![Effect::Notify(message)]
      }
      Err(message) => {
        self.form_error = message;
        Vec::new()
      }
    }
  }

  /// Forgets everything that belongs to the issue that was shown: its comments and what was being done to it.
  fn reset_conversation(&mut self) {
    self.comments.clear();
    self.comments_error.clear();
    self.boards = None;
    self.editing = false;
    self.confirm_delete = false;
    self.editing_comment = None;
    self.deleting_comment = None;
    self.comment_text.clear();
    self.comment_serial += 1;
    self.previewing = false;
  }

  /// Takes what the service answered for the chosen issue, reads the list again and reports a failure as an effect.
  fn applied(&mut self, result: Result<Issue, String>, host: &dyn Host) -> Vec<Effect> {
    match result {
      Ok(changed) => {
        self.selected = Some(changed);
        self.changed(host);
        Vec::new()
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Closes the chosen issue with the chosen reason, or opens it again, and reads the list again. The comment written in the comment
  /// field goes first when `with_comment` is set, as `gh issue close --comment` does.
  fn toggle(&mut self, fields: &Fields, host: &dyn Host, with_comment: bool) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    let text = self.written(fields);
    let reason = self.reason;
    let pull = current.pull.is_some();
    if let Some(effects) = self.refused(host, |panel| panel.change_refusal(pull)) {
      return effects;
    }
    let result = with_item(host, pull, |tracker| {
      if with_comment {
        tracker.comment(current.number, &text)?;
      }
      if current.open {
        tracker.close(current.number, Some(reason))
      } else {
        tracker.reopen(current.number)
      }
    });
    if result.is_ok() && with_comment {
      self.threads.remove(&key(&current));
      self.comment_serial += 1;
      self.comment_text.clear();
      self.previewing = false;
    }
    // The answer of a state change knows nothing of a pull request's branches, so the pull request is read again.
    let result = result.and_then(|changed| if pull { fresh(host, &current) } else { Ok(changed) });
    let effects = self.applied(result, host);
    if effects.is_empty() {
      self.load_comments(host);
    }
    effects
  }

  /// Locks the conversation of the chosen issue, or opens it again.
  fn toggle_lock(&mut self, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    if let Some(effects) = self.refused(host, |panel| panel.change_refusal(false)) {
      return effects;
    }
    let result = with_tracker(host, |tracker, _| tracker.lock(current.number, !current.locked, None));
    self.applied(result, host)
  }

  /// Deletes the chosen issue after the user confirmed, and shows the list without it.
  fn delete(&mut self, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    self.confirm_delete = false;
    if let Some(effects) = self.refused(host, |panel| panel.change_refusal(false)) {
      return effects;
    }
    match with_tracker(host, |tracker, _| tracker.delete(current.number)) {
      Ok(()) => {
        self.selected = None;
        self.reset_conversation();
        self.changed(host);
        vec![Effect::Notify(format!("Deleted #{}: {}", current.number, current.title))]
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Opens the edit form for the chosen issue.
  fn start_edit(&mut self, host: &dyn Host) {
    if self.selected.is_none() {
      return;
    }
    self.edit_serial += 1;
    self.editing = true;
    self.confirm_delete = false;
    self.form_error.clear();
    self.load_choices(host);
  }

  /// Saves what changed in the edit form: only the fields that differ from the issue are sent.
  fn save_edit(&mut self, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    let title = fields.get(&self.edit_field("title")).trim().to_string();
    if title.is_empty() {
      self.form_error = "An issue needs a title.".into();
      return Vec::new();
    }
    let body = fields.get(&self.edit_field("body")).to_string();
    let labels = split_names(fields.get(&self.edit_field("labels")));
    let people = split_names(fields.get(&self.edit_field("assignees")));
    let milestone = fields.get(&self.edit_field("milestone")).trim().to_string();
    let edit = Edit {
      title: (title != current.title).then_some(title),
      body: (body.trim() != current.body.trim()).then_some(body),
      add_labels: missing(&labels, &current.labels),
      remove_labels: missing(&current.labels, &labels),
      add_assignees: missing(&people, &current.assignees),
      remove_assignees: missing(&current.assignees, &people),
      milestone: (milestone != current.milestone).then_some(milestone),
    };
    if let Some(effects) = self.refused(host, |panel| panel.change_refusal(false)) {
      return effects;
    }
    match with_tracker(host, |tracker, _| tracker.edit(current.number, &edit)) {
      Ok(changed) => {
        self.editing = false;
        self.form_error.clear();
        self.selected = Some(changed);
        self.changed(host);
        vec![Effect::Notify(format!("Saved #{}", current.number))]
      }
      Err(message) => {
        self.form_error = message;
        Vec::new()
      }
    }
  }

  /// Sends the comment field: a new comment, or the new text of the comment that is being changed. The field is emptied afterwards.
  fn send_comment(&mut self, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    let text = self.written(fields);
    let editing = self.editing_comment.clone();
    let pull = current.pull.is_some();
    if let Some(effects) = self.refused(host, |panel| panel.comment_refusal(pull)) {
      return effects;
    }
    let result = with_item(host, current.pull.is_some(), |tracker| match &editing {
      Some(id) => tracker.edit_comment(current.number, id, &text),
      None => tracker.comment(current.number, &text),
    });
    match result {
      Ok(_) => {
        self.editing_comment = None;
        self.comment_text.clear();
        self.comment_serial += 1;
        self.previewing = false;
        self.threads.remove(&key(&current));
        // The count on the item changes with a new comment.
        if let Ok(now) = fresh(host, &current) {
          self.selected = Some(now);
        }
        self.load_comments(host);
        Vec::new()
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Starts changing the comment `id`: its text goes into the comment field.
  fn edit_comment(&mut self, id: &str) {
    if let Some(found) = self.comments.iter().find(|comment| comment.id == id) {
      self.comment_text = found.body.clone();
      self.editing_comment = Some(id.to_string());
      self.deleting_comment = None;
      self.previewing = false;
      self.comment_serial += 1;
    }
  }

  /// Gives up changing a comment.
  fn cancel_comment_edit(&mut self) {
    self.editing_comment = None;
    self.comment_text.clear();
    self.previewing = false;
    self.comment_serial += 1;
  }

  /// Deletes the comment the user confirmed.
  fn delete_comment(&mut self, host: &dyn Host) -> Vec<Effect> {
    let (Some(current), Some(id)) = (self.selected.clone(), self.deleting_comment.take()) else { return Vec::new() };
    let pull = current.pull.is_some();
    if let Some(effects) = self.refused(host, |panel| panel.comment_refusal(pull)) {
      return effects;
    }
    match with_item(host, current.pull.is_some(), |tracker| tracker.delete_comment(current.number, &id)) {
      Ok(()) => {
        self.threads.remove(&key(&current));
        if let Ok(now) = fresh(host, &current) {
          self.selected = Some(now);
        }
        self.load_comments(host);
        Vec::new()
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Shows the list of another state at once: the cached one when there is one, otherwise a placeholder. The service is asked in a
  /// separate step (see [`Effect::Queue`]) so that the choice never waits for it, and only when the cached list is missing or old.
  fn switch(&mut self, status: Status) -> Vec<Effect> {
    self.status = status;
    self.selected = None;
    self.reset_conversation();
    self.error.clear();
    self.force = false;
    match &self.cache[status.index()] {
      Some(cached) => {
        self.items = cached.items.clone();
        self.pulls_error = cached.pulls_error.clone();
        self.loaded = true;
        // A list that is old is shown as it is while a newer one is read.
        if cached.fresh() {
          self.loading = false;
          return Vec::new();
        }
      }
      None => {
        self.items.clear();
        self.loaded = false;
      }
    }
    self.loading = true;
    vec![Effect::Queue(Event::Load)]
  }

  /// Handles Refresh: asks the service again in a separate step, unless the list was just read.
  fn reload(&mut self) -> Vec<Effect> {
    // Pressing it again and again would only repeat the request that was just answered.
    if self.loading {
      return Vec::new();
    }
    if let Some(wait) = self.cache[self.status.index()].as_ref().and_then(|cached| REFRESH_COOLDOWN.checked_sub(cached.at.elapsed())) {
      return vec![Effect::Notify(format!("Already up to date. Refresh again in {} s.", wait.as_secs() + 1))];
    }
    self.loading = true;
    self.force = true;
    vec![Effect::Queue(Event::Load)]
  }

  /// The queued read: asks the service for the shown list, unless a newer step already did it.
  fn load_queued(&mut self, host: &dyn Host) {
    // Refresh asks for everything again, the comments too: an edited comment does not always change what the list says about its item.
    if self.force {
      self.threads.clear();
    }
    // States switched quickly queue several reads; the first one fills the cache and the rest find it fresh.
    if !self.force && self.loaded && self.cache[self.status.index()].as_ref().is_some_and(Cached::fresh) {
      self.loading = false;
      return;
    }
    self.load(host);
  }

  /// Chooses the item with this [`key`]. One that is not in the list (a pasted link) is asked of the service.
  fn select(&mut self, id: &str, host: &dyn Host) -> Vec<Effect> {
    let mut effects = Vec::new();
    let found = self.items.iter().find(|item| key(item) == id).cloned().map(Ok).or_else(|| {
      let (kind, number) = id.split_once('-')?;
      let wanted = Issue { number: number.parse().ok()?, pull: (kind == "pull").then(Default::default), ..Issue::default() };
      Some(fresh(host, &wanted))
    });
    match found {
      Some(Ok(item)) => {
        self.selected = Some(item);
        self.reset_conversation();
        self.load_comments(host);
        self.refusals = host.write_refusals();
      }
      Some(Err(message)) => effects.push(Effect::Error(message)),
      None => {}
    }
    self.composing = false;
    self.reviewing = false;
    effects
  }

  /// Reads the comments under the chosen item; a failure is shown on the page instead of hiding the item itself.
  fn load_comments(&mut self, host: &dyn Host) {
    self.comments.clear();
    self.comments_error.clear();
    let Some(item) = &self.selected else { return };
    let id = key(item);
    // What was read before still holds while the item was not updated since.
    if let Some(thread) = self.threads.get(&id).filter(|thread| thread.updated == item.updated && thread.count == item.comments) {
      self.comments = thread.comments.clone();
      return;
    }
    // An issue says how many it has; the list of pull requests does not, so those are always asked for.
    if item.pull.is_none() && item.comments == 0 {
      return;
    }
    let (number, pull, updated, count) = (item.number, item.pull.is_some(), item.updated.clone(), item.comments);
    match with_item(host, pull, |tracker| tracker.comments(number)) {
      // Only an answer is kept; a failure is asked again with the next choice.
      Ok(comments) => {
        self.threads.insert(id, Thread { updated, count, comments: comments.clone() });
        self.comments = comments;
      }
      Err(message) => self.comments_error = message,
    }
  }

  /// Reads which items of the open project are pinned.
  fn load_pins(&mut self, host: &dyn Host) {
    let saved = host.load_data().ok().flatten();
    self.pinned = saved.iter().flat_map(|data| data["pinned"].as_array()).flatten().filter_map(|pin| pin.as_str().map(str::to_string)).collect();
  }

  /// Pins an item to the top of the list, or takes the pin away, and keeps the choice.
  fn toggle_pin(&mut self, id: &str, host: &dyn Host) -> Vec<Effect> {
    if !self.pinned.remove(id) {
      self.pinned.insert(id.to_string());
    }
    match host.save_data(serde_json::json!({ "pinned": self.pinned })) {
      Ok(()) => Vec::new(),
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Whether the user takes part in `item` the way the filter asks.
  fn takes_part(&self, item: &Issue) -> bool {
    if self.who == Participation::Everyone {
      return true;
    }
    let Some(login) = &self.login else { return false };
    let mine = |name: &String| name.eq_ignore_ascii_case(login);
    let authored = mine(&item.author);
    let assigned = item.assignees.iter().any(mine);
    let asked = item.pull.as_ref().is_some_and(|pull| pull.reviewers.iter().any(mine));
    match self.who {
      Participation::Everyone => true,
      Participation::Involved => authored || assigned || asked,
      Participation::ReviewRequested => asked,
      Participation::Authored => authored,
      Participation::Assigned => assigned,
    }
  }

  /// The items that pass the state, participation, label and search filters, whatever their kind: pinned ones first, then in the
  /// chosen order.
  pub(crate) fn matching(&self) -> Vec<&Issue> {
    // A pasted link chooses an item; it does not narrow the list.
    let search = if link::is_link(&self.query) { "" } else { self.query.as_str() };
    let mut found: Vec<&Issue> = self
      .items
      .iter()
      .filter(|item| self.status.holds(item) && self.takes_part(item))
      .filter(|item| self.label.as_ref().is_none_or(|label| item.labels.contains(label)))
      .filter(|item| ws_tracker::matches(item, search))
      .collect();
    // The services write their times in ISO 8601, which sorts as text.
    found.sort_by(|a, b| match self.order {
      Order::Newest => b.created.cmp(&a.created),
      Order::Updated => b.updated.cmp(&a.updated),
    });
    found.sort_by_key(|item| !self.pinned.contains(&key(item)));
    found
  }

  /// Whether the user narrowed the list, which an empty list then says.
  pub(crate) fn filtered(&self) -> bool {
    self.status != Status::Open || self.who != Participation::Everyone || self.label.is_some() || !self.query.is_empty()
  }

  /// Handles an action of the context menu of a row: the row is chosen first, so the page shows what the action changed.
  fn menu(&mut self, item: &str, action: &str, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    // Pinning is about the list, so it leaves what is shown in the main area alone.
    if action == "pin" {
      return self.toggle_pin(item, host);
    }
    let mut effects = self.select(item, host);
    effects.extend(match action {
      "toggle" => self.toggle(fields, host, false),
      "delete" => self.delete(host),
      "browser" => self.selected.iter().map(|issue| Effect::OpenUrl(issue.url.clone())).collect(),
      "link" => self.selected.iter().flat_map(|issue| [Effect::Copy(issue.url.clone()), Effect::Notify("Copied the link.".into())]).collect(),
      _ => Vec::new(),
    });
    effects
  }

  /// Handles a choice of the sort and filter menus; `None` when `id` is none of them.
  fn choose(&mut self, id: &str) -> Option<Vec<Effect>> {
    let (group, value) = id.split_once(':')?;
    match group {
      "sort" => self.order = if value == "updated" { Order::Updated } else { Order::Newest },
      "who" => {
        self.who = match value {
          "involved" => Participation::Involved,
          "review" => Participation::ReviewRequested,
          "authored" => Participation::Authored,
          "assigned" => Participation::Assigned,
          _ => Participation::Everyone,
        }
      }
      "reason" => self.reason = Reason::parse(value).unwrap_or(Reason::Completed),
      // An empty name is the choice of every label.
      "label" => self.label = (!value.is_empty()).then(|| value.to_string()),
      "state" => {
        return Some(self.switch(match value {
          "closed" => Status::Closed,
          "merged" => Status::Merged,
          _ => Status::Open,
        }))
      }
      "enter" => {}
      _ => return None,
    }
    Some(Vec::new())
  }

  /// Handles a press of a button or of a line of a menu.
  fn click(&mut self, id: &str, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    if let Some(effects) = self.choose(id) {
      return effects;
    }
    // Buttons of one comment carry its id after their own name.
    if let Some(comment) = id.strip_prefix("comment-edit-") {
      self.edit_comment(comment);
      return Vec::new();
    }
    // The answers to the question about deleting share the prefix, and are handled below.
    if let Some(comment) = id.strip_prefix("comment-delete-").filter(|rest| !matches!(*rest, "yes" | "no")) {
      self.deleting_comment = Some(comment.to_string());
      self.editing_comment = None;
      return Vec::new();
    }
    match id {
      "refresh" => return self.reload(),
      "clear" => {
        (self.who, self.label) = (Participation::Everyone, None);
        self.query.clear();
        return self.switch(Status::Open);
      }
      "pin" => return self.selected.as_ref().map(key).map(|id| self.toggle_pin(&id, host)).unwrap_or_default(),
      "link" => return self.selected.iter().flat_map(|item| [Effect::Copy(item.url.clone()), Effect::Notify("Copied the link.".into())]).collect(),
      // With an issue shown, its boards; from the list, those of the repository.
      "boards" if !self.composing => {
        self.boards = Some(host.boards(self.selected.as_ref().map(|issue| issue.number)));
      }
      "boards-close" => self.boards = None,
      "new" if !self.composing => {
        self.composing = true;
        self.reviewing = false;
        self.editing = false;
        self.selected = None;
        self.draft = Draft::default();
        self.form_error.clear();
        self.load_choices(host);
        self.refusals = host.write_refusals();
      }
      "cancel" if self.editing => {
        self.editing = false;
        self.form_error.clear();
      }
      "cancel" | "close" => {
        self.composing = false;
        self.reviewing = false;
        self.selected = None;
        self.reset_conversation();
      }
      "review" if self.composing && !self.reviewing => self.review(fields, host),
      "edit" if self.reviewing => {
        self.reviewing = false;
        self.form_error.clear();
      }
      "publish" if self.composing && self.reviewing => return self.create(host),
      "edit-issue" if self.selected.is_some() && !self.composing => self.start_edit(host),
      "save-issue" if self.editing => return self.save_edit(fields, host),
      "comment" if self.selected.is_some() => return self.send_comment(fields, host),
      "comment-cancel" => self.cancel_comment_edit(),
      "comment-delete-yes" => return self.delete_comment(host),
      "comment-delete-no" => self.deleting_comment = None,
      "lock" if self.selected.is_some() => return self.toggle_lock(host),
      "delete" if self.selected.is_some() => self.confirm_delete = true,
      "delete-no" => self.confirm_delete = false,
      "delete-yes" if self.confirm_delete => return self.delete(host),
      "accounts" => return vec![Effect::OpenAccounts],
      "trust" => return vec![Effect::AskTrust],
      // A new comment in the field goes with the change; the text of a comment being changed does not.
      "toggle" if self.selected.is_some() => {
        let with_comment = self.editing_comment.is_none() && !self.written(fields).is_empty();
        return self.toggle(fields, host, with_comment);
      }
      "browser" => return self.selected.iter().map(|issue| Effect::OpenUrl(issue.url.clone())).collect(),
      "start" => return self.selected.iter().map(|issue| Effect::Compose(task(issue))).collect(),
      _ => {
        // A button of one board opens it in the browser.
        if let Some(number) = id.strip_prefix("board-").and_then(|number| number.parse::<u64>().ok()) {
          let url = self.boards.iter().flatten().flatten().find(|board| board.number == number).map(|board| board.url.clone());
          return url.into_iter().map(Effect::OpenUrl).collect();
        }
      }
    }
    Vec::new()
  }
}

impl Panel for ReviewPanel {
  /// Routes an event by control id.
  fn update(&mut self, event: &Event, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    let repository = host.repository();
    self.provider = repository.as_ref().map(|repository| repository.provider);
    self.repository_name = repository.as_ref().map(|repository| repository.name.clone()).unwrap_or_default();
    self.login = host.login();
    match event {
      Event::Init => {
        self.load_pins(host);
        self.load(host);
      }
      // A form being filled in, or an issue being edited, is not interrupted by a read that has nothing to do with it.
      Event::Refresh if !self.composing && !self.editing => self.refresh(host),
      Event::Click(id) => return self.click(id, fields, host),
      Event::Menu { item, action } => return self.menu(item, action, fields, host),
      Event::Tab { id, value } if id == "kind" => self.kind = value.clone(),
      Event::Tab { id, value } if id == "reason" => self.reason = Reason::parse(value).unwrap_or(Reason::Completed),
      Event::Tab { id, value } if id == "compose" => {
        // The field goes away with the preview, so its text is kept first and given back to the field that returns.
        if !self.previewing {
          self.comment_text = fields.get(&self.comment_field()).to_string();
        }
        self.previewing = value == "preview";
      }
      Event::Tab { id, value } if id == "scope" => {
        self.scope = match value.as_str() {
          "pulls" => Scope::Pulls,
          "issues" => Scope::Issues,
          _ => Scope::All,
        }
      }
      Event::Load => self.load_queued(host),
      Event::Input { id, value } if id == "query" => {
        self.query = value.clone();
        // A pasted link to an item of this repository opens it, once the field has drawn.
        if let Some(id) = repository.and_then(|repository| link::item(value, &repository.url)) {
          return vec![Effect::Queue(Event::Select(id))];
        }
      }
      Event::Select(id) => return self.select(id, host),
      _ => {}
    }
    Vec::new()
  }

  /// Both regions of the extension.
  fn view(&self) -> View {
    View::sidebar(view::sidebar(self)).page(view::page(self))
  }

  /// Choosing a row reads its comments, so the row shows a spinner meanwhile.
  fn pending(&self, event: &Event) -> Option<&'static str> {
    matches!(event, Event::Select(_)).then_some("")
  }

  /// The number of open pull requests and issues.
  fn badge(&self) -> Option<usize> {
    Some(self.badge)
  }
}
