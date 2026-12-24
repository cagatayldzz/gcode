//! Issues: the issues of the open project's repository on GitHub or GitLab, or the work items of its Azure DevOps project. The panel
//! reaches the service only through [`Host::request`], which is limited to the open project's repository and signs in with the user's
//! account. What can be done with an issue lives in `ws_tracker`, which the command line tool uses too, so both behave alike.

mod view;

use std::{
  sync::Arc,
  time::{Duration, Instant},
};
use ws_extensions::{
  Board, Capability, ContractVersion, Effect, Event, Extension, Fields, Host, Info, Panel, PanelSpec, Provider, Repository, View, NOT_TRUSTED,
};
pub use ws_tracker::{plain, Comment, Issue};
use ws_tracker::{Edit, NewIssue, Query, Reason, Requester, Service, State, Tracker};

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "issues",
  "Issues",
  "The issues of the repository's host: browse, open, edit, comment and close them without leaving the app.",
  "gcode",
  "0.5.0",
  "icons/circle-dot.svg",
)
.contributes(&["Activity bar: Issues"])
.requires(ContractVersion::new(1, 1));

/// How long a list that was read is shown again, when the user comes back to its tab, before the service is asked once more.
const CACHE_TTL: Duration = Duration::from_secs(60);

/// How soon after a read the Refresh button may ask the service again; pressing it more often only repeats the same request.
const REFRESH_COOLDOWN: Duration = Duration::from_secs(10);

/// A list as the service answered it, and when.
struct Cached {
  issues: Vec<Issue>,
  at: Instant,
}

impl Cached {
  /// Whether the list is young enough to be shown without asking the service again.
  fn fresh(&self) -> bool {
    self.at.elapsed() < CACHE_TTL
  }
}

/// The most of an issue's text that goes into the message of a conversation, in characters.
const TASK_LIMIT: usize = 4_000;

/// The message that starts work on an issue. The line `Issue #N: <address>` is what later links a pull request back to it.
fn task(issue: &Issue) -> String {
  let body: String = issue.body.chars().take(TASK_LIMIT).collect();
  format!("Work on this issue.\n\nIssue #{}: {}\n{}\n\n{}", issue.number, issue.url, issue.title, body.trim()).trim_end().to_string()
}

/// The Issues extension.
pub struct Issues;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(Issues)
}

impl Extension for Issues {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }

  /// The button of the activity bar, with the list in its sidebar and an issue or the form in the main area.
  fn panel(&self) -> Option<PanelSpec> {
    Some(PanelSpec { id: "issues", title: "Issues", icon: "icons/circle-dot.svg", create: || Box::new(IssuesPanel::default()) })
  }
}

/// Which issues the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
  #[default]
  Open,
  Closed,
}

impl Filter {
  /// The position of the filter's list in the cache.
  fn index(self) -> usize {
    match self {
      Filter::Open => 0,
      Filter::Closed => 1,
    }
  }

  /// The word the services use for the state.
  fn state(self) -> &'static str {
    match self {
      Filter::Open => "open",
      Filter::Closed => "closed",
    }
  }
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
pub struct IssuesPanel {
  pub(crate) filter: Filter,
  pub(crate) issues: Vec<Issue>,
  pub(crate) query: String,
  pub(crate) selected: Option<Issue>,
  /// The comments under the chosen issue, and why they could not be read.
  pub(crate) comments: Vec<Comment>,
  pub(crate) comments_error: String,
  /// The project boards that were asked for: of the chosen issue, or with no issue chosen of the repository.
  pub(crate) boards: Option<Result<Vec<Board>, String>>,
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
  /// The last list read for each filter (open, closed), so that coming back to a tab needs no new request.
  cache: [Option<Cached>; 2],
  /// How many open issues the activity button counts.
  pub(crate) badge: usize,
  /// The service of the open project's repository, as of the last event.
  pub(crate) provider: Option<Provider>,
}

impl Default for IssuesPanel {
  /// A panel that has read nothing yet.
  fn default() -> Self {
    Self {
      filter: Filter::Open,
      issues: Vec::new(),
      query: String::new(),
      selected: None,
      comments: Vec::new(),
      comments_error: String::new(),
      boards: None,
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
  let repository = host.repository().ok_or("Connect the account of this repository's host in Settings → Git accounts to see its issues.")?;
  let io = HostIo(host);
  work(&Tracker::new(service(repository.provider), repository.path.clone(), &io), &repository)
}

/// The names in a text typed in a form, separated by commas or line breaks.
fn split_names(text: &str) -> Vec<String> {
  text.split([',', '\n']).map(str::trim).filter(|name| !name.is_empty()).map(str::to_string).collect()
}

/// The names in `wanted` that `have` does not hold, without regard to case.
fn missing(wanted: &[String], have: &[String]) -> Vec<String> {
  wanted.iter().filter(|name| !have.iter().any(|other| other.eq_ignore_ascii_case(name))).cloned().collect()
}

impl IssuesPanel {
  /// The issues that were read.
  pub fn issues(&self) -> &[Issue] {
    &self.issues
  }

  /// The comments under the issue shown in the main area.
  pub fn comments(&self) -> &[Comment] {
    &self.comments
  }

  /// The issue shown in the main area.
  pub fn selected(&self) -> Option<&Issue> {
    self.selected.as_ref()
  }

  /// The id of the field in which a comment is written.
  pub fn comment_field(&self) -> String {
    format!("comment-{}", self.comment_serial)
  }

  /// The id of a field of the edit form.
  pub(crate) fn edit_field(&self, name: &str) -> String {
    format!("edit-{name}-{}", self.edit_serial)
  }

  /// Reads the chosen list and updates the number on the activity button.
  fn load(&mut self, host: &dyn Host) {
    self.fetch(host);
    // A failed load has no issues to count.
    if !self.error.is_empty() {
      self.badge = 0;
    } else {
      self.count_open(host);
    }
  }

  /// Sets the number on the activity button to the open issues: the shown list when it is the open one, otherwise the cached open list
  /// or a separate read, so that the closed list never leaves the number behind. A failed read keeps the number that was known.
  fn count_open(&mut self, host: &dyn Host) {
    if self.filter == Filter::Open {
      self.badge = self.issues.len();
    } else if let Some(open) = self.cache[Filter::Open.index()].as_ref().filter(|cached| cached.fresh()) {
      self.badge = open.issues.len();
    } else if let Some(open) = Self::read(host, Filter::Open) {
      self.badge = open.len();
      self.cache[Filter::Open.index()] = Some(Cached { issues: open, at: Instant::now() });
    }
  }

  /// Forgets what was read, because the user changed an issue and every list may differ now, and reads the shown list again.
  fn changed(&mut self, host: &dyn Host) {
    self.cache = [None, None];
    self.load(host);
  }

  /// Reads one list for the open project's repository; `None` when there is no repository or the service did not answer.
  fn read(host: &dyn Host, filter: Filter) -> Option<Vec<Issue>> {
    with_tracker(host, |tracker, _| tracker.list(&Self::query(filter))).ok()
  }

  /// What a list asks for: one state, up to 200 issues.
  fn query(filter: Filter) -> Query {
    Query { state: if filter == Filter::Open { State::Open } else { State::Closed }, limit: 200, ..Query::default() }
  }

  /// Reads the lists again without disturbing the user: the chosen issue and a draft stay, and when the service does not answer, the
  /// list and the number that were known stay too. The chosen issue takes the state the service now reports.
  fn refresh(&mut self, host: &dyn Host) {
    // A panel that has read nothing yet waits for its own start.
    if !self.loaded {
      return;
    }
    let Some(issues) = Self::read(host, self.filter) else { return };
    self.cache[self.filter.index()] = Some(Cached { issues: issues.clone(), at: Instant::now() });
    self.issues = issues;
    self.error.clear();
    self.credential_refused = false;
    // The page keeps what the user is doing to the chosen issue (an edit, a comment) and only takes the state the service now reports.
    if let Some(chosen) = self.selected.as_mut() {
      if let Some(fresh) = self.issues.iter().find(|issue| issue.number == chosen.number) {
        *chosen = fresh.clone();
      }
    }
    self.count_open(host);
  }

  /// Reads the chosen list from the repository host into the panel.
  fn fetch(&mut self, host: &dyn Host) {
    self.loaded = true;
    self.loading = false;
    self.force = false;
    self.issues.clear();
    match with_tracker(host, |tracker, _| tracker.list(&Self::query(self.filter))) {
      Ok(issues) => {
        self.cache[self.filter.index()] = Some(Cached { issues: issues.clone(), at: Instant::now() });
        self.issues = issues;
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
        self.filter = Filter::Open;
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

  /// Closes the chosen issue with the chosen reason, or opens it again, and reads the list again. A comment written in the comment
  /// field goes first when `with_comment` is set, as `gh issue close --comment` does.
  fn toggle(&mut self, fields: &Fields, host: &dyn Host, with_comment: bool) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    let text = fields.get(&self.comment_field()).trim().to_string();
    if with_comment && text.is_empty() {
      return vec![Effect::Error("Write the comment first.".into())];
    }
    let reason = self.reason;
    let result = with_tracker(host, |tracker, _| {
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
      self.comment_serial += 1;
      self.comment_text.clear();
    }
    let effects = self.applied(result, host);
    if effects.is_empty() {
      self.load_comments(host);
    }
    effects
  }

  /// Locks the conversation of the chosen issue, or opens it again.
  fn toggle_lock(&mut self, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    let result = with_tracker(host, |tracker, _| tracker.lock(current.number, !current.locked, None));
    self.applied(result, host)
  }

  /// Deletes the chosen issue after the user confirmed, and shows the list without it.
  fn delete(&mut self, host: &dyn Host) -> Vec<Effect> {
    let Some(current) = self.selected.clone() else { return Vec::new() };
    self.confirm_delete = false;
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
    let text = fields.get(&self.comment_field()).trim().to_string();
    let editing = self.editing_comment.clone();
    let result = with_tracker(host, |tracker, _| match &editing {
      Some(id) => tracker.edit_comment(current.number, id, &text),
      None => tracker.comment(current.number, &text),
    });
    match result {
      Ok(_) => {
        self.editing_comment = None;
        self.comment_text.clear();
        self.comment_serial += 1;
        self.load_comments(host);
        // The count on the issue changes with a new comment.
        if let Ok(fresh) = with_tracker(host, |tracker, _| tracker.get_issue(current.number)) {
          self.selected = Some(fresh);
        }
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
      self.comment_serial += 1;
    }
  }

  /// Gives up changing a comment.
  fn cancel_comment_edit(&mut self) {
    self.editing_comment = None;
    self.comment_text.clear();
    self.comment_serial += 1;
  }

  /// Deletes the comment the user confirmed.
  fn delete_comment(&mut self, host: &dyn Host) -> Vec<Effect> {
    let (Some(current), Some(id)) = (self.selected.clone(), self.deleting_comment.take()) else { return Vec::new() };
    match with_tracker(host, |tracker, _| tracker.delete_comment(current.number, &id)) {
      Ok(()) => {
        self.load_comments(host);
        if let Ok(fresh) = with_tracker(host, |tracker, _| tracker.get_issue(current.number)) {
          self.selected = Some(fresh);
        }
        Vec::new()
      }
      Err(message) => vec![Effect::Error(message)],
    }
  }

  /// Shows the list of another tab at once: the cached one when there is one, otherwise a placeholder. The service is asked in a
  /// separate step (see [`Effect::Queue`]) so that the tab never waits for it, and only when the cached list is missing or old.
  fn switch(&mut self, filter: Filter) -> Vec<Effect> {
    self.filter = filter;
    self.selected = None;
    self.reset_conversation();
    self.error.clear();
    self.force = false;
    match &self.cache[filter.index()] {
      Some(cached) => {
        self.issues = cached.issues.clone();
        self.loaded = true;
        // A list that is old is shown as it is while a newer one is read.
        if cached.fresh() {
          self.loading = false;
          return Vec::new();
        }
      }
      None => {
        self.issues.clear();
        self.loaded = false;
      }
    }
    self.loading = true;
    vec![Effect::Queue(Event::Load)]
  }

  /// Handles the Refresh button: asks the service again in a separate step, unless the list was just read.
  fn reload(&mut self) -> Vec<Effect> {
    // Pressing it again and again would only repeat the request that was just answered.
    if self.loading {
      return Vec::new();
    }
    if let Some(wait) = self.cache[self.filter.index()].as_ref().and_then(|cached| REFRESH_COOLDOWN.checked_sub(cached.at.elapsed())) {
      return vec![Effect::Notify(format!("Already up to date. Refresh again in {} s.", wait.as_secs() + 1))];
    }
    self.loading = true;
    self.force = true;
    vec![Effect::Queue(Event::Load)]
  }

  /// The queued read: asks the service for the shown list, unless a newer step already did it.
  fn load_queued(&mut self, host: &dyn Host) {
    // Tabs switched quickly queue several reads; the first one fills the cache and the rest find it fresh.
    if !self.force && self.loaded && self.cache[self.filter.index()].as_ref().is_some_and(Cached::fresh) {
      self.loading = false;
      return;
    }
    self.load(host);
  }

  /// Chooses the issue whose row has this id.
  fn select(&mut self, id: &str, host: &dyn Host) {
    let number = id.strip_prefix("issue-").and_then(|number| number.parse::<u64>().ok());
    if let Some(found) = self.issues.iter().find(|issue| Some(issue.number) == number) {
      self.selected = Some(found.clone());
      self.reset_conversation();
      self.load_comments(host);
    }
    self.composing = false;
    self.reviewing = false;
  }

  /// Reads the comments under the chosen issue, only when it has any; a failure is shown on the page instead of hiding the issue itself.
  fn load_comments(&mut self, host: &dyn Host) {
    self.comments.clear();
    self.comments_error.clear();
    let Some(issue) = &self.selected else { return };
    if issue.comments == 0 {
      return;
    }
    let number = issue.number;
    match with_tracker(host, |tracker, _| tracker.comments(number)) {
      Ok(comments) => self.comments = comments,
      Err(message) => self.comments_error = message,
    }
  }

  /// Handles an action of the context menu of a row: the row is chosen first, so the page shows what the action changed.
  fn menu(&mut self, item: &str, action: &str, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    self.select(item, host);
    match action {
      "toggle" => self.toggle(fields, host, false),
      "delete" => self.delete(host),
      "browser" => self.selected.iter().map(|issue| Effect::OpenUrl(issue.url.clone())).collect(),
      _ => Vec::new(),
    }
  }

  /// Handles a press of a button.
  fn click(&mut self, id: &str, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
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
      "toggle" if self.selected.is_some() => return self.toggle(fields, host, false),
      "toggle-comment" if self.selected.is_some() => return self.toggle(fields, host, true),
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

impl Panel for IssuesPanel {
  /// Routes an event by control id.
  fn update(&mut self, event: &Event, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    self.provider = host.repository().map(|repository| repository.provider);
    match event {
      Event::Init => self.load(host),
      // A form being filled in, or an issue being edited, is not interrupted by a read that has nothing to do with it.
      Event::Refresh if !self.composing && !self.editing => self.refresh(host),
      Event::Click(id) => return self.click(id, fields, host),
      Event::Menu { item, action } => return self.menu(item, action, fields, host),
      Event::Tab { id, value } if id == "kind" => self.kind = value.clone(),
      Event::Tab { id, value } if id == "reason" => self.reason = Reason::parse(value).unwrap_or(Reason::Completed),
      Event::Tab { id, value } if id == "filter" => return self.switch(if value == "closed" { Filter::Closed } else { Filter::Open }),
      Event::Load => self.load_queued(host),
      Event::Input { id, value } if id == "query" => self.query = value.clone(),
      Event::Select(id) => self.select(id, host),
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

  /// The number of open issues.
  fn badge(&self) -> Option<usize> {
    Some(self.badge)
  }
}
