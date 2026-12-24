//! The number of open issues of each project, shown in the project menu. It is asked of the service that hosts the project's remote,
//! through the account connected for it, when the menu opens; a project without such a remote or account shows none.

use super::*;
use crate::strings::tr;
use std::time::{Duration, Instant};
use ws_hosting::{repository_api_path, repository_request, Account, Provider};
use ws_tracker::{Query, Requester, Service, Tracker, SCAN_LIMIT};

/// How long a count is shown before it is asked again.
const FRESH: Duration = Duration::from_secs(300);

/// The requests of the tracker for one repository, signed in with one account.
struct Signed {
  connection: Connection,
  repository: RepoRef,
}

impl Requester for Signed {
  /// A request limited to the repository.
  fn request(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    repository_request(&self.connection, &self.repository, method, path, body).map_err(String::from)
  }
}

/// The open issues of the repository at `root` as the menu writes them; `None` when no connected account serves its remote.
fn count(root: &Path, accounts: &[Account], token: impl Fn(&Account) -> Option<String>) -> Result<Option<String>, String> {
  let Some(url) = ws_git::remote_url(root) else { return Ok(None) };
  let Some((account, repository)) = accounts.iter().find_map(|account| RepoRef::for_account(account, &url).map(|repository| (account, repository)))
  else {
    return Ok(None);
  };
  let provider = account.provider;
  let Some(prefix) = repository_api_path(provider, &repository) else { return Ok(None) };
  let token = token(account).ok_or(tr("The account's token is not in the Keychain."))?;
  let service = match provider {
    Provider::GitHub => Service::GitHub,
    Provider::GitLab => Service::GitLab,
    Provider::AzureDevOps => Service::AzureDevOps,
  };
  let signed = Signed { connection: Connection { account: account.clone(), token }, repository };
  // The list leaves out pull requests, which some services count among the issues.
  let listing = Tracker::new(service, prefix, &signed).search(&Query { limit: SCAN_LIMIT, ..Query::default() })?;
  let more = if listing.incomplete { "+" } else { "" };
  Ok(Some(format!("{}{more}", listing.issues.len())))
}

impl Workspace {
  /// Asks again for the counts that are old, one project after the other, off the interface thread.
  pub(super) fn load_issue_counts(&mut self, cx: &mut Context<Self>) {
    // A simulated run asks no service.
    if ws_simulations::is_active(cx) {
      return;
    }
    let settings = self.settings.read(cx);
    let accounts = settings.accounts.items.clone();
    if accounts.is_empty() {
      return;
    }
    let keychain = settings.accounts.keychain();
    let stale: Vec<PathBuf> = self
      .projects
      .projects
      .iter()
      .map(|project| project.path.clone())
      .filter(|path| self.issue_counts.get(path).is_none_or(|(asked, _)| asked.elapsed() >= FRESH))
      .collect();
    // Marked before they are answered, so that opening the menu again does not ask twice.
    for path in &stale {
      let shown = self.issue_counts.remove(path).and_then(|(_, shown)| shown);
      self.issue_counts.insert(path.clone(), (Instant::now(), shown));
    }
    if stale.is_empty() {
      return;
    }
    let keychain = std::sync::Arc::new(keychain);
    cx.spawn(async move |this, cx| {
      for path in stale {
        let (accounts, keychain, root) = (accounts.clone(), keychain.clone(), path.clone());
        let answer = cx.background_executor().spawn(async move { count(&root, &accounts, |account| keychain.get(&account.key())) }).await;
        let shown = answer.unwrap_or_else(|error| {
          ws_activity::error("issues", || format!("could not count the open issues of {}: {error}", path.display()));
          None
        });
        let alive = this.update(cx, |this, cx| {
          this.issue_counts.insert(path, (Instant::now(), shown.map(SharedString::from)));
          cx.notify();
        });
        if alive.is_err() {
          break;
        }
      }
    })
    .detach();
  }

  /// The count of a project's open issues, once it is known.
  pub(super) fn issue_count(&self, path: &Path) -> Option<SharedString> {
    self.issue_counts.get(path).and_then(|(_, shown)| shown.clone())
  }
}
