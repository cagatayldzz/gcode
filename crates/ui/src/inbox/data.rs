//! What the inbox asks the hosting services. Everything here reads the disk, the Keychain or the network, so it runs off the
//! interface thread.

use crate::{inbox_filter::task_text, strings::trf};
use std::{collections::HashMap, sync::Arc};
use ws_conversation::TaskContext;
use ws_hosting::{repository_api_path, repository_request, Accounts, Connection, Provider, RepoRef};
use ws_storage::Project;
use ws_tracker::{Comment, Issue, Query, Requester, Service, State, Tracker};

/// The most open issues and pull requests listed for one repository.
const OPEN_ISSUES: usize = 200;
const OPEN_PULLS: usize = 100;

/// The most closed ones, asked only when the filter lists them.
const CLOSED: usize = 50;

/// The requests of the tracker for one repository, signed in with one account.
pub(crate) struct Signed {
  pub(crate) connection: Connection,
  pub(crate) repository: RepoRef,
}

impl Requester for Signed {
  /// A request limited to the repository.
  fn request(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    repository_request(&self.connection, &self.repository, method, path, body).map_err(String::from)
  }
}

impl Signed {
  /// The tracker of the repository; `None` for one whose issues the app cannot reach.
  pub(crate) fn tracker(&self) -> Option<Tracker<'_>> {
    let provider = self.connection.account.provider;
    let service = match provider {
      Provider::GitHub => Service::GitHub,
      Provider::GitLab => Service::GitLab,
      Provider::AzureDevOps => Service::AzureDevOps,
    };
    Some(Tracker::new(service, repository_api_path(provider, &self.repository)?, self))
  }
}

/// A repository of one of the projects, with the account that serves it.
pub(super) struct Source {
  pub(super) project: Project,
  pub(super) signed: Signed,
  /// The repository as the service names it (`owner/name`).
  pub(super) name: String,
}

impl Source {
  /// What the service is.
  pub(super) fn provider(&self) -> Provider {
    self.signed.connection.account.provider
  }

  /// What tells this repository from every other.
  pub(super) fn id(&self) -> String {
    format!("{}/{}", self.signed.connection.account.hostname(), self.name)
  }
}

/// One issue or pull request of the inbox.
pub(super) struct Entry {
  pub(super) source: Arc<Source>,
  pub(super) issue: Issue,
  /// Tells it from every other item: some services number pull requests apart from issues.
  pub(super) key: String,
  /// The colors of its repository's labels, by name.
  pub(super) colors: Arc<HashMap<String, String>>,
}

// What a conversation is told about an item.
impl Entry {
  /// The item as it is added to the message a conversation about it starts with.
  pub(super) fn task_context(&self) -> TaskContext {
    let issue = &self.issue;
    TaskContext { pull: issue.pull.is_some(), number: issue.number, url: issue.url.clone(), title: issue.title.clone(), text: task_text(issue) }
  }
}

/// What a refresh brought.
#[derive(Default)]
pub(super) struct Listing {
  /// Newest change first.
  pub(super) entries: Vec<Arc<Entry>>,
  /// Every repository that answered, also one with nothing in it.
  pub(super) repositories: Vec<String>,
  pub(super) failures: Vec<String>,
}

/// The repository of each project whose remote a connected account serves, each repository once.
fn sources(projects: &[Project], accounts: &Accounts) -> Vec<Arc<Source>> {
  let keychain = accounts.keychain();
  let mut sources: Vec<Arc<Source>> = Vec::new();
  for project in projects {
    let Some(url) = ws_git::remote_url(&project.path) else { continue };
    let Some((connection, repository)) = accounts.for_remote(&url, &keychain) else { continue };
    let source = Source { project: project.clone(), name: repository.full_name(), signed: Signed { connection, repository } };
    if !sources.iter().any(|known| known.id() == source.id()) {
      sources.push(Arc::new(source));
    }
  }
  sources
}

/// The issues and pull requests of one repository.
fn read(source: &Source, closed: bool) -> Result<Vec<Issue>, String> {
  let Some(tracker) = source.signed.tracker() else { return Ok(Vec::new()) };
  let mut items = tracker.search(&Query { limit: OPEN_ISSUES, ..Query::default() })?.issues;
  items.extend(tracker.pulls(true, OPEN_PULLS)?);
  if closed {
    items.extend(tracker.search(&Query { state: State::Closed, limit: CLOSED, ..Query::default() })?.issues);
    items.extend(tracker.pulls(false, CLOSED)?);
  }
  Ok(items)
}

/// Lists every connected repository of the projects. A repository that fails is named and leaves the others listed.
pub(super) fn list(projects: &[Project], accounts: &Accounts, closed: bool) -> Listing {
  let mut listing = Listing::default();
  for source in sources(projects, accounts) {
    let items = match read(&source, closed) {
      Ok(items) => items,
      Err(error) => {
        listing.failures.push(trf("inboxRepositoryFailed", &[&source.name, &error]));
        continue;
      }
    };
    // Without colors the labels are still named.
    let labels = source.signed.tracker().and_then(|tracker| tracker.labels().ok()).unwrap_or_default();
    let colors: Arc<HashMap<String, String>> = Arc::new(labels.into_iter().map(|label| (label.name, label.color)).collect());
    let id = source.id();
    listing.repositories.push(id.clone());
    listing.entries.extend(items.into_iter().map(|issue| {
      let kind = if issue.pull.is_some() { '!' } else { '#' };
      let key = format!("{id}{kind}{}", issue.number);
      Arc::new(Entry { source: source.clone(), key, colors: colors.clone(), issue })
    }));
  }
  // The services date in the same form, which sorts as text.
  listing.entries.sort_by(|first, second| second.issue.updated.cmp(&first.issue.updated));
  listing
}

/// One commit of a pull request.
pub(super) struct Commit {
  pub(super) short: String,
  pub(super) title: String,
  pub(super) author: String,
  pub(super) at: String,
}

/// What was said and done under an item.
pub(super) struct Talk {
  pub(super) comments: Vec<Comment>,
  /// Of a GitHub pull request; empty otherwise.
  pub(super) commits: Vec<Commit>,
}

/// The tracker that reads and writes under this item.
fn under(entry: &Entry) -> Option<Tracker<'_>> {
  let tracker = entry.source.signed.tracker()?;
  Some(if entry.issue.pull.is_some() { tracker.on_pulls() } else { tracker })
}

/// The comments of an item, with the commits of a pull request.
pub(super) fn talk(entry: &Entry) -> Result<Talk, String> {
  let Some(tracker) = under(entry) else { return Ok(Talk { comments: Vec::new(), commits: Vec::new() }) };
  let comments = tracker.comments(entry.issue.number)?;
  let signed = &entry.source.signed;
  let prefix = repository_api_path(entry.source.provider(), &signed.repository);
  let commits = match prefix.filter(|_| entry.issue.pull.is_some() && entry.source.provider() == Provider::GitHub) {
    Some(prefix) => {
      let answer = signed.request("GET", &format!("{prefix}/pulls/{}/commits?per_page=100", entry.issue.number), None)?;
      let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
      let items = answer.as_array().into_iter().flatten();
      items
        .map(|item| Commit {
          short: text(&item["sha"]).chars().take(7).collect(),
          title: text(&item["commit"]["message"]).lines().next().unwrap_or_default().to_owned(),
          author: text(&item["author"]["login"]),
          at: text(&item["commit"]["author"]["date"]),
        })
        .collect()
    }
    None => Vec::new(),
  };
  Ok(Talk { comments, commits })
}

/// Posts a comment under an item.
pub(super) fn comment(entry: &Entry, body: &str) -> Result<(), String> {
  let Some(tracker) = under(entry) else { return Ok(()) };
  tracker.comment(entry.issue.number, body).map(drop)
}
