//! Issues: the issues of the open project's repository on GitHub, or the work items of its Azure DevOps project. The panel reaches the
//! service only through [`Host::request`], which is limited to the open project's repository and signs in with the user's account.

mod azure;
mod issue;
mod view;

pub use azure::plain;
pub use issue::{Comment, Issue};
use serde_json::{json, Value};
use std::sync::Arc;
use ws_extensions::{Capability, Effect, Event, Extension, Fields, Host, Info, Panel, PanelSpec, Provider, Repository, View, NOT_TRUSTED};

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  "issues",
  "Issues",
  "The issues of the repository's host: browse, open and close them without leaving the app.",
  "gcode",
  "0.4.0",
  "icons/circle-dot.svg",
)
.contributes(&["Activity bar: Issues"]);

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
  /// The address of the repository the draft was reviewed for; publishing refuses to go to another.
  pub target: String,
  /// The kind of work item (Azure DevOps only).
  pub kind: String,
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
  pub(crate) composing: bool,
  pub(crate) reviewing: bool,
  pub(crate) draft: Draft,
  /// The kind of work item chosen in the form (Azure DevOps only).
  pub(crate) kind: String,
  pub(crate) error: String,
  pub(crate) form_error: String,
  pub(crate) loaded: bool,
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
      composing: false,
      reviewing: false,
      draft: Draft::default(),
      kind: "Task".into(),
      error: String::new(),
      form_error: String::new(),
      loaded: false,
      badge: 0,
      provider: None,
    }
  }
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

  /// The repository of the open project, when it is on a service the extension knows.
  fn repository(host: &dyn Host) -> Option<Repository> {
    host.repository()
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

  /// Sets the number on the activity button to the open issues: the shown list when it is the open one, otherwise a separate read, so
  /// that the closed list never leaves the number behind. A failed read keeps the number that was known.
  fn count_open(&mut self, host: &dyn Host) {
    if self.filter == Filter::Open {
      self.badge = self.issues.len();
    } else if let Some(open) = Self::read(host, Filter::Open) {
      self.badge = open.len();
    }
  }

  /// Reads one list for the open project's repository; `None` when there is no repository or the service did not answer.
  fn read(host: &dyn Host, filter: Filter) -> Option<Vec<Issue>> {
    if !host.allows(Capability::Network) {
      return None;
    }
    let repository = Self::repository(host)?;
    match repository.provider {
      Provider::AzureDevOps => azure::load(host, &repository, filter),
      Provider::GitHub => github_load(host, &repository, filter),
      Provider::GitLab => Err(String::new()),
    }
    .ok()
  }

  /// Reads the lists again without disturbing the user: the chosen issue and a draft stay, and when the service does not answer, the
  /// list and the number that were known stay too. The chosen issue takes the state the service now reports.
  fn refresh(&mut self, host: &dyn Host) {
    // A panel that has read nothing yet waits for its own start.
    if !self.loaded {
      return;
    }
    let Some(issues) = Self::read(host, self.filter) else { return };
    self.issues = issues;
    self.error.clear();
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
    self.issues.clear();
    // The account's token is only used for a project the user trusts.
    if !host.allows(Capability::Network) {
      self.error = NOT_TRUSTED.into();
      return;
    }
    let Some(repository) = Self::repository(host) else {
      self.error = "Connect the account of this repository's host in Settings → Accounts to see its issues.".into();
      return;
    };
    let result = match repository.provider {
      Provider::AzureDevOps => azure::load(host, &repository, self.filter),
      Provider::GitHub => github_load(host, &repository, self.filter),
      Provider::GitLab => Err("Issues are available for GitHub and Azure DevOps repositories.".into()),
    };
    match result {
      Ok(issues) => {
        self.issues = issues;
        self.error.clear();
      }
      Err(message) => self.error = message,
    }
  }

  /// Freezes the reviewed text and the destination before the publish action is shown.
  fn review(&mut self, fields: &Fields, host: &dyn Host) {
    let title = fields.get("title").trim().to_string();
    self.draft = Draft { title: title.clone(), body: fields.get("body").to_string(), ..Draft::default() };
    if title.is_empty() {
      self.form_error = "Enter a title for the issue.".into();
      return;
    }
    let Some(repository) = Self::repository(host).filter(|repository| matches!(repository.provider, Provider::GitHub | Provider::AzureDevOps)) else {
      self.form_error = "Connect a GitHub or Azure DevOps account for this repository in Settings → Accounts.".into();
      return;
    };
    self.draft.target = repository.url;
    self.draft.kind = self.kind.clone();
    self.form_error.clear();
    self.reviewing = true;
  }

  /// Publishes the reviewed draft and selects the result after reading the open list again.
  fn create(&mut self, host: &dyn Host) -> Vec<Effect> {
    let Some(repository) = Self::repository(host).filter(|repository| repository.url == self.draft.target) else {
      self.reviewing = false;
      self.form_error = "The repository connection changed. Review the draft again before publishing.".into();
      return Vec::new();
    };
    let draft = self.draft.clone();
    let created = match repository.provider {
      Provider::AzureDevOps => azure::create(host, &repository, &draft),
      _ => host
        .request("POST", &format!("{}/issues", repository.path), Some(json!({"title": draft.title, "body": draft.body})))
        .map(|item| issue::from_github(&item)),
    };
    match created {
      Ok(created) => {
        let message = format!("Opened issue #{}: {}", created.number, created.title);
        self.composing = false;
        self.reviewing = false;
        self.form_error.clear();
        self.filter = Filter::Open;
        self.selected = Some(created);
        self.comments.clear();
        self.comments_error.clear();
        self.load(host);
        vec![Effect::Notify(message)]
      }
      Err(message) => {
        self.form_error = message;
        Vec::new()
      }
    }
  }

  /// Changes the open state of the chosen issue and reads the list again.
  fn toggle(&mut self, host: &dyn Host) -> Vec<Effect> {
    let (Some(current), Some(repository)) = (self.selected.clone(), Self::repository(host)) else { return Vec::new() };
    let changed = match repository.provider {
      Provider::AzureDevOps => azure::toggle(host, &repository, &current),
      _ => host
        .request(
          "PATCH",
          &format!("{}/issues/{}", repository.path, current.number),
          Some(json!({"state": if current.open { "closed" } else { "open" }})),
        )
        .map(|item| issue::from_github(&item)),
    };
    match changed {
      Ok(changed) => {
        self.selected = Some(changed);
        self.load(host);
        Vec::new()
      }
      Err(message) => vec![Effect::Notify(message)],
    }
  }

  /// Chooses the issue whose row has this id.
  fn select(&mut self, id: &str, host: &dyn Host) {
    let number = id.strip_prefix("issue-").and_then(|number| number.parse::<u64>().ok());
    if let Some(found) = self.issues.iter().find(|issue| Some(issue.number) == number) {
      self.selected = Some(found.clone());
      self.load_comments(host);
    }
    self.composing = false;
    self.reviewing = false;
  }

  /// Reads the comments under the chosen issue. Only GitHub is asked, and only when the issue has any; a failure is shown on the page
  /// instead of hiding the issue itself.
  fn load_comments(&mut self, host: &dyn Host) {
    self.comments.clear();
    self.comments_error.clear();
    let (Some(issue), Some(repository)) = (&self.selected, Self::repository(host)) else { return };
    if repository.provider != Provider::GitHub || issue.comments == 0 {
      return;
    }
    let path = format!("{}/issues/{}/comments?per_page=100", repository.path, issue.number);
    match host.request("GET", &path, None) {
      Ok(items) => self.comments = items.as_array().into_iter().flatten().map(issue::comment_from_github).collect(),
      Err(message) => self.comments_error = message,
    }
  }

  /// Handles a press of a button.
  fn click(&mut self, id: &str, fields: &Fields, host: &dyn Host) -> Vec<Effect> {
    match id {
      "refresh" => self.load(host),
      "new" if !self.composing => {
        self.composing = true;
        self.reviewing = false;
        self.selected = None;
        self.draft = Draft::default();
        self.form_error.clear();
      }
      "cancel" | "close" => {
        self.composing = false;
        self.reviewing = false;
        self.selected = None;
        self.comments.clear();
      }
      "review" if self.composing && !self.reviewing => self.review(fields, host),
      "edit" if self.reviewing => {
        self.reviewing = false;
        self.form_error.clear();
      }
      "publish" if self.composing && self.reviewing => return self.create(host),
      "accounts" => return vec![Effect::OpenAccounts],
      "trust" => return vec![Effect::AskTrust],
      "toggle" if self.selected.is_some() => return self.toggle(host),
      "browser" => return self.selected.iter().map(|issue| Effect::OpenUrl(issue.url.clone())).collect(),
      _ => {}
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
      // A form being filled in is not interrupted by a read that has nothing to do with it.
      Event::Refresh if !self.composing => self.refresh(host),
      Event::Click(id) => return self.click(id, fields, host),
      Event::Tab { id, value } if id == "kind" => self.kind = value.clone(),
      Event::Tab { id, value } if id == "filter" => {
        self.filter = if value == "closed" { Filter::Closed } else { Filter::Open };
        self.selected = None;
        self.load(host);
      }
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

/// The issues of a GitHub repository, without its pull requests.
fn github_load(host: &dyn Host, repository: &Repository, filter: Filter) -> Result<Vec<Issue>, String> {
  let path = format!("{}/issues?state={}&sort=created&direction=desc&per_page=100", repository.path, filter.state());
  let items = host.request("GET", &path, None)?;
  // GitHub lists pull requests among the issues.
  Ok(items.as_array().into_iter().flatten().filter(|item| item.get("pull_request").is_none()).map(issue::from_github).collect())
}

/// Reads a text field of a service's answer.
pub(crate) fn text(value: &Value, key: &str) -> String {
  value[key].as_str().unwrap_or_default().to_string()
}
