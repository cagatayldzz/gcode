//! Normalizes repository and pull request operations across GitHub, GitLab, and Azure DevOps.

use crate::traffic::{self, Answer};
use crate::transport;
use crate::{Connection, ErrorKind, HostingError, Provider, RepoRef};
use serde_json::{json, Value};
use std::{
  collections::HashSet,
  sync::Mutex,
  time::{Duration, Instant},
};

/// A repository the account can see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
  /// `owner/repo`, `group/subgroup/repo` or `project/repo`.
  pub name: String,
  /// The HTTPS address `git clone` takes.
  pub clone_url: String,
  pub private: bool,
  pub description: String,
}

/// An open pull request (a merge request on GitLab).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
  pub number: u64,
  pub title: String,
  pub author: String,
  /// Its page in the browser.
  pub url: String,
  pub draft: bool,
  pub source: String,
  pub target: String,
}

/// A pull request to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPullRequest {
  pub title: String,
  pub description: String,
  /// The branch with the changes.
  pub source: String,
  /// The branch they should go into.
  pub target: String,
  pub draft: bool,
  /// The issue (work item on Azure DevOps) to link to the request. Azure DevOps links it by itself; GitHub and GitLab read a
  /// line of the description, and close the issue once the request is merged.
  pub work_item: Option<u64>,
}

const AZURE_VERSION: &str = "7.1";
pub(crate) const PAGE_SIZE: usize = 100;

/// Identifies a response reused within the cache freshness interval.
const CACHED_RESPONSE: &str = "ok (kept, not asked again)";

/// Identifies an older cached response served while the provider is rate limiting reads.
const STALE_RESPONSE: &str = "ok (an older answer: the service is limiting requests)";

/// Encode the credentials used by the Azure DevOps Basic authorization header.
fn base64(input: &[u8]) -> String {
  const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  let mut out = String::new();
  for chunk in input.chunks(3) {
    let value = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
    for index in 0..4 {
      if index <= chunk.len() {
        out.push(TABLE[(value >> (18 - 6 * index) & 63) as usize] as char);
      } else {
        out.push('=');
      }
    }
  }
  out
}

/// Percent-encodes a path segment: GitLab names a project by its encoded path.
pub(crate) fn encode(text: &str) -> String {
  text.bytes().fold(String::new(), |mut out, byte| {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
      out.push(byte as char);
    } else {
      out.push_str(&format!("%{byte:02X}"));
    }
    out
  })
}

impl Connection {
  /// Resolve the REST API base URL for the provider and account host.
  pub(crate) fn api(&self) -> String {
    let account = &self.account;
    match account.provider {
      Provider::GitHub if account.hostname().eq_ignore_ascii_case("github.com") => "https://api.github.com".into(),
      Provider::GitHub => format!("{}/api/v3", account.base_url()),
      Provider::GitLab => format!("{}/api/v4", account.base_url()),
      Provider::AzureDevOps => format!("{}/{}", account.base_url(), account.organization.as_deref().unwrap_or_default()),
    }
  }

  /// Choose the provider's authorization and content headers.
  pub(crate) fn headers(&self) -> Vec<(&'static str, String)> {
    let mut headers = vec![("User-Agent", ws_product::NAME.to_string()), ("Accept", "application/json".to_string())];
    match self.account.provider {
      Provider::GitHub => {
        headers.push(("Authorization", format!("Bearer {}", self.token)));
        headers.push(("X-GitHub-Api-Version", "2022-11-28".into()));
      }
      Provider::GitLab => headers.push(("PRIVATE-TOKEN", self.token.clone())),
      Provider::AzureDevOps => headers.push(("Authorization", format!("Basic {}", base64(format!(":{}", self.token).as_bytes())))),
    }
    headers
  }

  /// One request; the JSON answer. Failures say what to do about them.
  pub(crate) fn request(&self, method: &str, url: &str, body: Option<Value>) -> Result<Value, HostingError> {
    self.request_with(method, url, body, &[]).map(|(value, _)| value)
  }

  /// What the cached answers of this account have in common at the start of their keys. The token is part of it, so a token that
  /// was replaced never gets what another one was told.
  fn cache_prefix(&self) -> String {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    self.token.hash(&mut hasher);
    let account = &self.account;
    format!("{}|{}|{}|{:x}|", account.provider.label(), account.base_url(), account.organization.as_deref().unwrap_or_default(), hasher.finish())
  }

  /// Makes what was read for this account stale, so the next read asks the service again (with the `ETag` it has, which costs
  /// nothing when nothing changed). For a refresh the user asked for.
  pub fn expire(&self) {
    let prefix = self.cache_prefix();
    traffic::expire(&prefix);
    traffic::lock(&WRITE_ACCESS).retain(|(key, ..)| !key.starts_with(&prefix));
  }

  /// Like [`Connection::request`], and the values of the response headers named in `capture` (in that order).
  ///
  /// A read is answered from memory while it is recent, asked again with its `ETag` after that, and shared with an identical read that
  /// is in flight; a change (anything but `GET`) makes what was read stale. See [`traffic`].
  fn request_with(&self, method: &str, url: &str, body: Option<Value>, capture: &[&str]) -> Result<(Value, Vec<Option<String>>), HostingError> {
    ws_activity::timed(
      "http",
      || format!("{method} {url}"),
      || self.exchange(method, url, body, capture),
      |result| match result {
        Ok((_, _, how)) => (*how).to_string(),
        Err(error) => format!("failed: {error}"),
      },
    )
    .map(|(value, headers, _)| (value, headers))
  }

  /// The answer, the captured headers and how it was got (for the log).
  #[allow(clippy::type_complexity)]
  fn exchange(
    &self,
    method: &str,
    url: &str,
    body: Option<Value>,
    capture: &[&str],
  ) -> Result<(Value, Vec<Option<String>>, &'static str), HostingError> {
    let captured = |answer: &Answer| capture.iter().map(|name| answer.header(&name.to_ascii_lowercase())).collect::<Vec<_>>();
    if method != "GET" || body.is_some() {
      let answer = self.fetch(method, url, body.as_ref(), &[])?.1;
      traffic::forget(&self.cache_prefix());
      return Ok((answer.value.clone(), captured(&answer), "ok"));
    }
    let slot = traffic::slot(&format!("{}{url}", self.cache_prefix()));
    // Held while asking: an identical read waits here and then finds the answer fresh.
    let mut slot = traffic::lock(&slot);
    if let Some(answer) = slot.fresh() {
      return Ok((answer.value.clone(), captured(answer), CACHED_RESPONSE));
    }
    let conditional: Vec<(&str, String)> = match (&slot.etag, &slot.answer) {
      (Some(etag), Some(_)) => vec![("If-None-Match", etag.clone())],
      _ => Vec::new(),
    };
    match self.fetch("GET", url, None, &conditional) {
      Ok((304, _)) if slot.answer.is_some() => {
        slot.fetched = Some(Instant::now());
        let answer = slot.answer.clone().unwrap_or_else(|| Answer { value: Value::Null, headers: Vec::new() });
        Ok((answer.value.clone(), captured(&answer), "ok (not modified)"))
      }
      Ok((_, answer)) => {
        slot.store(answer.clone());
        Ok((answer.value.clone(), captured(&answer), "ok"))
      }
      // While the service must be left alone, the last answer is better than none.
      Err(error) if matches!(error.kind, ErrorKind::RateLimited(_)) && slot.answer.is_some() => {
        let answer = slot.answer.clone().unwrap_or_else(|| Answer { value: Value::Null, headers: Vec::new() });
        Ok((answer.value.clone(), captured(&answer), STALE_RESPONSE))
      }
      Err(error) => Err(error),
    }
  }

  /// One request to the service: the status and, for a success, the answer. Fails before sending while the service has asked to be
  /// left alone, and after it, with a message that says what to do, when the service refused.
  fn fetch(&self, method: &str, url: &str, body: Option<&Value>, extra: &[(&str, String)]) -> Result<(u16, Answer), HostingError> {
    let service = self.account.provider.label();
    let host = traffic::host_of(url);
    if let Some(wait) = traffic::blocked(host) {
      return Err(HostingError::new(ErrorKind::RateLimited(wait), traffic::rate_limited(service, wait)));
    }
    let agent = traffic::agent();
    let mut headers = self.headers();
    headers.extend(extra.iter().map(|(name, value)| (*name, value.clone())));
    // Azure DevOps changes a work item with a list of patch operations, which it wants named as such.
    if self.account.provider == Provider::AzureDevOps && method != "GET" && url.contains("/_apis/wit/workitems") {
      headers.push(("Content-Type", "application/json-patch+json".into()));
    }
    // The transport policy checks the address (https, or loopback http) and every redirect before a credential is sent.
    let sent = transport::send(&agent, method, url, &headers, body);
    let mut response = sent.map_err(|error| HostingError::new(ErrorKind::Network, format!("Could not reach {service}: {error}")))?;
    let status = response.status().as_u16();
    let received: Vec<(String, String)> =
      response.headers().iter().filter_map(|(name, value)| Some((name.as_str().to_ascii_lowercase(), value.to_str().ok()?.to_string()))).collect();
    let wait = traffic::wait_asked(status, &received);
    if let Some(wait) = wait.filter(|_| status == 429 || status == 403 || status == 200) {
      traffic::block(host, wait);
      ws_activity::record("http", || format!("{service} asked to be left alone {}", traffic::describe_wait(wait)));
    }
    if status == 304 {
      return Ok((status, Answer { value: Value::Null, headers: received }));
    }
    let text = response
      .body_mut()
      .read_to_string()
      .map_err(|error| HostingError::new(ErrorKind::Network, format!("Could not read the answer of {service}: {error}")))?;
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
      return Ok((status, Answer { value, headers: received }));
    }
    if let Some(wait) = wait.filter(|_| status == 429 || status == 403) {
      return Err(HostingError::new(ErrorKind::RateLimited(wait), traffic::rate_limited(service, wait)));
    }
    let detail = ["message", "error_description", "error"]
      .iter()
      .find_map(|key| match &value[*key] {
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => object.get("message").and_then(Value::as_str).map(str::to_string),
        _ => None,
      })
      .unwrap_or_default();
    let hint = self.account.provider.permission_hint();
    let kind = match status {
      401 | 203 => ErrorKind::Auth,
      403 => ErrorKind::Permission,
      404 => ErrorKind::NotFound,
      422 => ErrorKind::Invalid,
      _ => ErrorKind::Other,
    };
    let message = match status {
      401 | 203 => format!(
        "{service} rejected the token. Check that it is correct, has not expired and has the permissions {} needs ({hint}).",
        ws_product::NAME
      ),
      403 => format!("{service} refused the request: the token lacks a permission. It needs {hint}. {detail}").trim().to_string(),
      404 => format!("{service} could not find it. Check the address, the organization and the token's access. {detail}").trim().to_string(),
      422 => format!("{service} did not accept it: {detail}").trim().to_string(),
      _ => format!("{service} answered with HTTP {status}. {detail}").trim().to_string(),
    };
    Err(HostingError::new(kind, message))
  }

  /// Read JSON through the shared traffic coordinator.
  pub(crate) fn get(&self, url: &str) -> Result<Value, HostingError> {
    self.request("GET", url, None)
  }
}

/// What a token is allowed to do, as far as the service lets the app find out without changing anything. `None` is unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenAccess {
  /// List repositories, clone and fetch.
  pub read: Option<bool>,
  /// Push.
  pub write: Option<bool>,
  /// List and open pull requests.
  pub pull_requests: Option<bool>,
  /// When the token expires, as the service says, if it does.
  pub expires: Option<String>,
}

impl TokenAccess {
  /// The permissions the token certainly lacks, for a warning after connecting.
  pub fn warnings(&self, provider: Provider) -> Vec<String> {
    let hint = provider.permission_hint();
    let mut warnings = Vec::new();
    if self.read == Some(false) {
      warnings.push(format!("The token cannot read repositories. It needs {hint}."));
    }
    if self.write == Some(false) {
      warnings.push(format!("The token cannot push. It needs {hint}."));
    }
    if self.pull_requests == Some(false) {
      warnings.push(format!("The token cannot list or open pull requests. It needs {hint}."));
    }
    warnings
  }

  /// What could not be checked, when nothing is known to be missing: not a problem, only something to know.
  pub fn unchecked(&self, provider: Provider) -> Option<String> {
    let confirmed = self.read == Some(false) || self.write == Some(false) || self.pull_requests == Some(false);
    (!confirmed && (self.write.is_none() || self.pull_requests.is_none())).then(|| {
      format!(
        "{} does not tell {} which permissions the token has, so pushing and pull requests were not checked. If one is refused later, the token needs {}.",
        provider.label(),
        ws_product::NAME,
        provider.permission_hint()
      )
    })
  }
}

/// Finds out what the token may do: GitLab and classic GitHub tokens report their scopes; for fine-grained GitHub tokens and
/// Azure DevOps only reading can be tried without changing anything.
pub fn check_access(connection: &Connection) -> TokenAccess {
  let api = connection.api();
  match connection.account.provider {
    Provider::GitHub => {
      let Ok((_, headers)) =
        connection.request_with("GET", &format!("{api}/user"), None, &["x-oauth-scopes", "github-authentication-token-expiration"])
      else {
        return TokenAccess::default();
      };
      let expires = headers.get(1).cloned().flatten();
      match headers.first().cloned().flatten() {
        // A classic token lists its scopes.
        Some(scopes) => {
          let scopes: Vec<&str> = scopes.split(',').map(str::trim).collect();
          if scopes.contains(&"repo") {
            TokenAccess { read: Some(true), write: Some(true), pull_requests: Some(true), expires }
          } else if scopes.contains(&"public_repo") {
            TokenAccess { read: Some(true), write: None, pull_requests: None, expires }
          } else {
            TokenAccess { read: Some(false), write: Some(false), pull_requests: Some(false), expires }
          }
        }
        // A fine-grained token does not: reading repositories is the one thing that can be tried.
        None => {
          let read = connection.get(&format!("{api}/user/repos?per_page=1")).ok().map(|_| true);
          TokenAccess { read, write: None, pull_requests: None, expires }
        }
      }
    }
    Provider::GitLab => match connection.get(&format!("{api}/personal_access_tokens/self")) {
      Ok(token) => {
        let scopes: Vec<&str> = token["scopes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let expires = token["expires_at"].as_str().map(str::to_string);
        if scopes.contains(&"api") {
          TokenAccess { read: Some(true), write: Some(true), pull_requests: Some(true), expires }
        } else {
          TokenAccess {
            read: Some(scopes.contains(&"read_repository") || scopes.contains(&"read_api")),
            write: Some(scopes.contains(&"write_repository")),
            pull_requests: Some(false),
            expires,
          }
        }
      }
      Err(_) => TokenAccess::default(),
    },
    Provider::AzureDevOps => {
      let read = connection.get(&format!("{api}/_apis/git/repositories?api-version={AZURE_VERSION}")).ok().map(|_| true);
      TokenAccess { read, write: None, pull_requests: None, expires: None }
    }
  }
}

/// Checks the token and returns the user name it belongs to.
pub fn verify(connection: &Connection) -> Result<String, HostingError> {
  let api = connection.api();
  match connection.account.provider {
    Provider::GitHub => {
      let user = connection.get(&format!("{api}/user"))?;
      user["login"].as_str().map(str::to_string).ok_or_else(|| "GitHub did not say who the token belongs to.".into())
    }
    Provider::GitLab => {
      let user = connection.get(&format!("{api}/user"))?;
      user["username"].as_str().map(str::to_string).ok_or_else(|| "GitLab did not say who the token belongs to.".into())
    }
    Provider::AzureDevOps => {
      if connection.account.organization.as_deref().is_none_or(str::is_empty) {
        return Err("Enter the Azure DevOps organization.".into());
      }
      // A token that is wrong gets a sign-in page, which is not JSON.
      let projects = connection.get(&format!("{api}/_apis/projects?api-version={AZURE_VERSION}&$top=1"))?;
      if projects.get("value").is_none() {
        return Err(HostingError::new(
          ErrorKind::Auth,
          "Azure DevOps rejected the token. Check that it is correct, has not expired and belongs to this organization.",
        ));
      }
      Ok(connection.account.organization.clone().unwrap_or_default())
    }
  }
}

/// The next request for one listing. The original endpoint ties it to the same listing.
#[derive(Clone)]
pub struct PageCursor {
  first: String,
  url: String,
  offset: usize,
  visited: HashSet<String>,
}

/// One page and the provider status observed while loading it.
pub struct ListingPage<T> {
  pub items: Vec<T>,
  pub next: Option<PageCursor>,
  pub status: Option<String>,
  /// How many entries the whole listing has, for the services that say so next to the list.
  pub total: Option<u64>,
}

/// Extract the next target from a GitHub or GitLab Link response header.
fn next_link(header: &str) -> Option<&str> {
  header.split('<').skip(1).find_map(|link| {
    let (target, attributes) = link.split_once('>')?;
    let attributes = attributes.trim().trim_end_matches(',');
    attributes.split(';').any(|attribute| matches!(attribute.trim(), "rel=\"next\"" | "rel=next")).then_some(target)
  })
}

/// Read one provider page, validating its continuation before it can be used with credentials.
pub(crate) fn listing_page<T>(
  connection: &Connection,
  first: String,
  cursor: Option<&PageCursor>,
  azure_offset: bool,
  key: Option<&str>,
  parse: impl Fn(&Value) -> Option<T>,
) -> Result<ListingPage<T>, HostingError> {
  let mut offset = 0;
  let mut url = first.as_str();
  if let Some(cursor) = cursor {
    if cursor.first != first {
      return Err("The listing changed. Refresh it before loading more results.".into());
    }
    url = &cursor.url;
    offset = cursor.offset;
  }
  let provider = connection.account.provider;
  let (answer, headers, how) = connection.exchange("GET", url, None, &["link", "x-next-page"])?;
  // Azure DevOps wraps its list in `value`; some GitHub listings wrap theirs in a named field.
  let values = match (provider, key) {
    (Provider::AzureDevOps, _) => &answer["value"],
    (_, Some(key)) => &answer[key],
    _ => &answer,
  };
  let values = values.as_array().ok_or("The hosting service did not return a valid list.")?;

  // GitLab can omit the Link header on self-hosted instances. Azure PRs use numeric offsets.
  let next = if matches!(provider, Provider::GitHub | Provider::GitLab) {
    if let Some(target) = headers[0].as_deref().and_then(next_link) {
      // Apply the same origin restriction as HTTP redirects before sending a token.
      let target = if target.starts_with('?') { format!("{}{target}", url.split('?').next().unwrap_or(url)) } else { target.to_owned() };
      Some(transport::redirect_target(url, &target)?)
    } else if provider == Provider::GitLab {
      headers[1].as_deref().and_then(|page| page.parse::<usize>().ok()).filter(|page| *page > 0).map(|page| format!("{first}&page={page}"))
    } else {
      None
    }
  } else if azure_offset && values.len() >= PAGE_SIZE {
    offset += values.len();
    Some(format!("{first}&$skip={offset}"))
  } else {
    None
  };

  // Surface stale cached rows while the provider is asking us to wait.
  let wait = traffic::blocked(traffic::host_of(url));
  let status = match (how == STALE_RESPONSE, wait) {
    (true, Some(wait)) => Some(format!("Showing older cached results. The service is rate limiting requests {}.", traffic::describe_wait(wait))),
    (true, None) => Some("Showing older cached results. Refresh to check for updates.".into()),
    (false, Some(wait)) => Some(traffic::rate_limited(provider.label(), wait)),
    (false, None) if how == CACHED_RESPONSE => Some("Showing recent cached results.".into()),
    (false, None) => None,
  };
  // Detect cycles in both complete listings and incremental requests.
  let mut visited = cursor.map_or_else(HashSet::new, |cursor| cursor.visited.clone());
  visited.insert(url.to_owned());
  if next.as_ref().is_some_and(|next| visited.contains(next)) {
    return Err("The hosting service repeated a pagination link. Refresh the list and try again.".into());
  }
  let items = values.iter().filter_map(parse).collect();
  Ok(ListingPage { items, status, total: answer["total_count"].as_u64(), next: next.map(|url| PageCursor { first, url, offset, visited }) })
}

/// Follow every page for callers that need the complete listing, rejecting cyclic provider links.
fn collect_pages<T>(mut fetch: impl FnMut(Option<&PageCursor>) -> Result<ListingPage<T>, HostingError>) -> Result<Vec<T>, HostingError> {
  let mut cursor = None;
  let mut items = Vec::new();
  loop {
    let page = fetch(cursor.as_ref())?;
    items.extend(page.items);
    let Some(next) = page.next else { return Ok(items) };
    cursor = Some(next);
  }
}

/// Read a page of repositories visible to the connected account.
pub fn repository_page(connection: &Connection, cursor: Option<&PageCursor>) -> Result<ListingPage<Repository>, HostingError> {
  let api = connection.api();
  let provider = connection.account.provider;
  let first = match provider {
    Provider::GitHub => format!("{api}/user/repos?per_page={PAGE_SIZE}&sort=pushed"),
    Provider::GitLab => format!("{api}/projects?membership=true&per_page={PAGE_SIZE}&order_by=last_activity_at"),
    Provider::AzureDevOps => format!("{api}/_apis/git/repositories?api-version={AZURE_VERSION}"),
  };
  let mut page = listing_page(connection, first, cursor, false, None, |item| parse_repository(provider, item))?;
  if provider == Provider::AzureDevOps {
    page.items.sort_by_key(|repository| repository.name.to_lowercase());
  }
  Ok(page)
}

/// The complete set of visible repositories.
pub fn repositories(connection: &Connection) -> Result<Vec<Repository>, HostingError> {
  collect_pages(|cursor| repository_page(connection, cursor))
}

/// Normalize the repository fields used by the clone picker.
fn parse_repository(provider: Provider, item: &Value) -> Option<Repository> {
  let text = |key: &str| item[key].as_str().unwrap_or_default().to_string();
  Some(match provider {
    Provider::GitHub => Repository {
      name: text("full_name"),
      clone_url: text("clone_url"),
      private: item["private"].as_bool().unwrap_or(false),
      description: text("description"),
    },
    Provider::GitLab => Repository {
      name: text("path_with_namespace"),
      clone_url: text("http_url_to_repo"),
      private: item["visibility"].as_str() == Some("private"),
      description: text("description"),
    },
    Provider::AzureDevOps => {
      if item["isDisabled"].as_bool().unwrap_or(false) {
        return None;
      }
      let project = item["project"]["name"].as_str().unwrap_or_default();
      // Azure DevOps may include the organization as the username in the clone URL.
      let remote = item["remoteUrl"].as_str().unwrap_or_default();
      let clone_url = match remote.split_once('@') {
        Some((scheme, rest)) if scheme.contains("://") => format!("{}://{rest}", scheme.split("://").next().unwrap_or("https")),
        _ => remote.to_string(),
      };
      Repository {
        name: format!("{project}/{}", text("name")),
        clone_url,
        private: item["project"]["visibility"].as_str() == Some("private"),
        description: String::new(),
      }
    }
  })
}

/// Normalize the provider response into the pull request model shown by the app.
fn parse_request(provider: Provider, item: &Value, repository: &RepoRef, base: &str) -> PullRequest {
  let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
  match provider {
    Provider::GitHub => PullRequest {
      number: item["number"].as_u64().unwrap_or(0),
      title: text(&item["title"]),
      author: text(&item["user"]["login"]),
      url: text(&item["html_url"]),
      draft: item["draft"].as_bool().unwrap_or(false),
      source: text(&item["head"]["ref"]),
      target: text(&item["base"]["ref"]),
    },
    Provider::GitLab => PullRequest {
      number: item["iid"].as_u64().unwrap_or(0),
      title: text(&item["title"]),
      author: text(&item["author"]["username"]),
      url: text(&item["web_url"]),
      draft: item["draft"].as_bool().unwrap_or(false),
      source: text(&item["source_branch"]),
      target: text(&item["target_branch"]),
    },
    Provider::AzureDevOps => {
      let number = item["pullRequestId"].as_u64().unwrap_or(0);
      let branch = |value: &Value| text(value).trim_start_matches("refs/heads/").to_string();
      PullRequest {
        number,
        title: text(&item["title"]),
        author: text(&item["createdBy"]["displayName"]),
        url: format!("{base}/{}/_git/{}/pullrequest/{number}", encode(repository.project.as_deref().unwrap_or_default()), encode(&repository.name)),
        draft: item["isDraft"].as_bool().unwrap_or(false),
        source: branch(&item["sourceRefName"]),
        target: branch(&item["targetRefName"]),
      }
    }
  }
}

/// Build the Azure DevOps API path from organization, project, and repository identifiers.
fn azure_repository_path(api: &str, repository: &RepoRef) -> String {
  format!("{api}/{}/_apis/git/repositories/{}", encode(repository.project.as_deref().unwrap_or_default()), encode(&repository.name))
}

/// Read a page of open pull requests.
pub fn pull_request_page(
  connection: &Connection,
  repository: &RepoRef,
  cursor: Option<&PageCursor>,
) -> Result<ListingPage<PullRequest>, HostingError> {
  let api = connection.api();
  let provider = connection.account.provider;
  let first = match provider {
    Provider::GitHub => format!("{api}/repos/{}/{}/pulls?state=open&per_page={PAGE_SIZE}", repository.namespace, repository.name),
    Provider::GitLab => {
      format!("{api}/projects/{}/merge_requests?state=opened&order_by=created_at&per_page={PAGE_SIZE}", encode(&repository.full_name()))
    }
    Provider::AzureDevOps => {
      format!("{}/pullrequests?searchCriteria.status=active&api-version={AZURE_VERSION}&$top={PAGE_SIZE}", azure_repository_path(&api, repository))
    }
  };
  let base = format!("{}/{}", connection.account.base_url(), connection.account.organization.as_deref().unwrap_or_default());
  listing_page(connection, first, cursor, true, None, |item| Some(parse_request(provider, item, repository, &base)))
}

/// The complete set of open pull requests, newest first.
pub fn pull_requests(connection: &Connection, repository: &RepoRef) -> Result<Vec<PullRequest>, HostingError> {
  collect_pages(|cursor| pull_request_page(connection, repository, cursor))
}

/// Opens a pull request.
pub fn create_pull_request(connection: &Connection, repository: &RepoRef, new: &NewPullRequest) -> Result<PullRequest, HostingError> {
  let api = connection.api();
  let provider = connection.account.provider;
  // Only Azure DevOps takes a link as data. The others read it from the description, where it is written once.
  let mut description = new.description.clone();
  if let Some(number) = new.work_item.filter(|_| provider != Provider::AzureDevOps) {
    let line = format!("Closes #{number}");
    if !description.lines().any(|written| written.trim() == line) {
      description = format!("{description}\n\n{line}").trim().to_string();
    }
  }
  let (url, mut body) = match provider {
    Provider::GitHub => (
      format!("{api}/repos/{}/{}/pulls", repository.namespace, repository.name),
      json!({"title": new.title, "body": description, "head": new.source, "base": new.target, "draft": new.draft}),
    ),
    Provider::GitLab => {
      let title = if new.draft && !new.title.starts_with("Draft:") { format!("Draft: {}", new.title) } else { new.title.clone() };
      (
        format!("{api}/projects/{}/merge_requests", encode(&repository.full_name())),
        json!({"title": title, "description": description, "source_branch": new.source, "target_branch": new.target}),
      )
    }
    Provider::AzureDevOps => (
      format!("{}/pullrequests?api-version={AZURE_VERSION}", azure_repository_path(&api, repository)),
      json!({
        "title": new.title,
        "description": description,
        "sourceRefName": format!("refs/heads/{}", new.source),
        "targetRefName": format!("refs/heads/{}", new.target),
        "isDraft": new.draft,
      }),
    ),
  };
  // A work item may belong to another project than the repository; its id is enough within the organization.
  if let Some(number) = new.work_item.filter(|_| provider == Provider::AzureDevOps) {
    body["workItemRefs"] = json!([{"id": number.to_string()}]);
  }
  let item = connection.request("POST", &url, Some(body))?;
  let base = format!("{}/{}", connection.account.base_url(), connection.account.organization.as_deref().unwrap_or_default());
  Ok(parse_request(provider, &item, repository, &base))
}

/// Merges a pull request into its target on the service, as one commit where the repository allows it. `head` is the commit that was
/// pushed: the service refuses when the branch holds another one by now, so nothing unseen is merged.
pub fn merge_pull_request(connection: &Connection, repository: &RepoRef, number: u64, head: &str) -> Result<(), HostingError> {
  let api = connection.api();
  match connection.account.provider {
    Provider::GitHub => {
      let url = format!("{api}/repos/{}/{}/pulls/{number}/merge", repository.namespace, repository.name);
      let merge = |method: &str| connection.request("PUT", &url, Some(json!({"sha": head, "merge_method": method})));
      match merge("squash") {
        // A repository can turn squashing off; a merge commit is what it offers then.
        Err(error) if error.to_string().contains("not allowed") => merge("merge").map(drop),
        result => result.map(drop),
      }
    }
    Provider::GitLab => {
      let url = format!("{api}/projects/{}/merge_requests/{number}/merge", encode(&repository.full_name()));
      connection.request("PUT", &url, Some(json!({"sha": head}))).map(drop)
    }
    Provider::AzureDevOps => {
      let url = format!("{}/pullrequests/{number}?api-version={AZURE_VERSION}", azure_repository_path(&api, repository));
      let body = json!({
        "status": "completed",
        "lastMergeSourceCommit": {"commitId": head},
        "completionOptions": {"mergeStrategy": "squash"},
      });
      connection.request("PATCH", &url, Some(body)).map(drop)
    }
  }
}

/// Closes a pull request without merging it. Its branch stays.
pub fn close_pull_request(connection: &Connection, repository: &RepoRef, number: u64) -> Result<(), HostingError> {
  let api = connection.api();
  let (method, url, body) = match connection.account.provider {
    Provider::GitHub => ("PATCH", format!("{api}/repos/{}/{}/pulls/{number}", repository.namespace, repository.name), json!({"state": "closed"})),
    Provider::GitLab => {
      let url = format!("{api}/projects/{}/merge_requests/{number}", encode(&repository.full_name()));
      ("PUT", url, json!({"state_event": "close"}))
    }
    Provider::AzureDevOps => {
      let url = format!("{}/pullrequests/{number}?api-version={AZURE_VERSION}", azure_repository_path(&api, repository));
      ("PATCH", url, json!({"status": "abandoned"}))
    }
  };
  connection.request(method, &url, Some(body)).map(drop)
}

/// Renames a repository on its service and returns the name it has there afterwards: a service may adjust the name (GitHub turns
/// spaces into hyphens). The token needs the permission to administer the repository.
pub fn rename_repository(connection: &Connection, repository: &RepoRef, new_name: &str) -> Result<String, HostingError> {
  let new_name = new_name.trim();
  if new_name.is_empty() || new_name.contains(['/', '\\']) {
    return Err("Enter a repository name without slashes.".into());
  }
  let api = connection.api();
  let (url, body, key) = match connection.account.provider {
    Provider::GitHub => (format!("{api}/repos/{}/{}", repository.namespace, repository.name), json!({ "name": new_name }), "name"),
    Provider::GitLab => (
      format!("{api}/projects/{}", encode(&repository.full_name())),
      // A GitLab project has a display name and a path, which is what the address uses.
      json!({ "name": new_name, "path": new_name.split_whitespace().collect::<Vec<_>>().join("-") }),
      "path",
    ),
    Provider::AzureDevOps => {
      (format!("{}?api-version={AZURE_VERSION}", azure_repository_path(&api, repository)), json!({ "name": new_name }), "name")
    }
  };
  let method = if connection.account.provider == Provider::GitLab { "PUT" } else { "PATCH" };
  let answer = connection.request(method, &url, Some(body)).map_err(|error| {
    // The generic message names the permissions for reading and pushing; renaming needs more than those.
    if error.kind == ErrorKind::Permission {
      let needs = match connection.account.provider {
        Provider::GitHub => "the Administration permission: Read and write (a fine-grained token), or the `repo` scope (a classic token)",
        Provider::GitLab => "the `api` scope and the Owner or Maintainer role on the project",
        Provider::AzureDevOps => "the permission Code: Read, write & manage, and the right to manage the repository",
      };
      let message = format!(
        "{} refused the request: renaming a repository needs {needs}. Change the token's permissions, or connect the account again with a new token in Settings → Git accounts.",
        connection.account.provider.label()
      );
      HostingError::new(ErrorKind::Permission, message)
    } else {
      error
    }
  })?;
  Ok(answer[key].as_str().filter(|name| !name.is_empty()).unwrap_or(new_name).to_string())
}

/// The name a repository has on its service now, for a repository that was renamed there: GitHub answers a request for the old name
/// with a redirect to the renamed one, which is followed. `Err` when the service does not know the old name any more.
pub fn current_name(connection: &Connection, repository: &RepoRef) -> Result<String, HostingError> {
  let api = connection.api();
  let (url, key) = match connection.account.provider {
    Provider::GitHub => (format!("{api}/repos/{}/{}", repository.namespace, repository.name), "name"),
    Provider::GitLab => (format!("{api}/projects/{}", encode(&repository.full_name())), "path"),
    Provider::AzureDevOps => (format!("{}?api-version={AZURE_VERSION}", azure_repository_path(&api, repository)), "name"),
  };
  let answer = connection.get(&url)?;
  answer[key].as_str().filter(|name| !name.is_empty()).map(str::to_string).ok_or_else(|| "The service did not say the repository's name.".into())
}

/// The branch pull requests go into by default.
pub fn default_branch(connection: &Connection, repository: &RepoRef) -> Result<String, HostingError> {
  let api = connection.api();
  let (url, key) = match connection.account.provider {
    Provider::GitHub => (format!("{api}/repos/{}/{}", repository.namespace, repository.name), "default_branch"),
    Provider::GitLab => (format!("{api}/projects/{}", encode(&repository.full_name())), "default_branch"),
    Provider::AzureDevOps => (format!("{}?api-version={AZURE_VERSION}", azure_repository_path(&api, repository)), "defaultBranch"),
  };
  let answer = connection.get(&url)?;
  answer[key]
    .as_str()
    .map(|branch| branch.trim_start_matches("refs/heads/").to_string())
    .filter(|branch| !branch.is_empty())
    .ok_or_else(|| "The repository has no default branch yet.".into())
}

/// What a token can do in one repository, found by asking the service in ways that change nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermissionReport {
  /// Push (the service lets the token start a push). `None` when the answer was not clear.
  pub push: Option<bool>,
  /// List and open pull requests.
  pub pull_requests: Option<bool>,
}

impl PermissionReport {
  /// The permissions found missing, each as "what it is for (what to give the token)".
  pub fn missing(&self, provider: Provider) -> Vec<String> {
    let mut missing = Vec::new();
    if self.push == Some(false) {
      missing.push(format!("push ({})", provider.push_permission()));
    }
    if self.pull_requests == Some(false) {
      missing.push(format!("pull requests ({})", provider.pull_request_permission()));
    }
    missing
  }
}

impl Connection {
  /// The status of a request, whatever it is: used to find out what the service allows from how it answers. A refusal for the
  /// rate limit says nothing about permissions, so it counts as no answer.
  fn status_of(&self, method: &str, url: &str, body: Option<Value>, headers: Vec<(&'static str, String)>) -> Option<u16> {
    if traffic::blocked(traffic::host_of(url)).is_some() {
      return None;
    }
    let agent = traffic::agent();
    let sent = transport::send(&agent, method, url, &headers, body.as_ref());
    let response = sent.ok()?;
    let status = response.status().as_u16();
    // GitHub answers a used-up rate limit with the same 403 as a missing permission; only its headers tell them apart.
    let header = |name: &str| response.headers().get(name).and_then(|value| value.to_str().ok());
    let limited = status == 429 || (status == 403 && (header("retry-after").is_some() || header("x-ratelimit-remaining") == Some("0")));
    (!limited).then_some(status)
  }
}

/// Asks the service what the token may do in `repository`, without changing anything:
/// - push: the advertisement a `git push` starts with (`info/refs?service=git-receive-pack`) is only given to a login that may push;
/// - pull requests: a pull request is requested with an empty body, which the service refuses for a missing field when the token is
///   allowed to open one, and for a missing permission when it is not.
pub fn verify_permissions(connection: &Connection, repository: &RepoRef, clone_url: &str) -> PermissionReport {
  let (username, password) = connection.git_login();
  let basic = format!("Basic {}", base64(format!("{username}:{password}").as_bytes()));
  let advertisement = format!("{}/info/refs?service=git-receive-pack", clone_url.trim_end_matches('/'));
  let push = match connection.status_of("GET", &advertisement, None, vec![("User-Agent", ws_product::NAME.into()), ("Authorization", basic)]) {
    Some(200) => Some(true),
    Some(401 | 403 | 404) => Some(false),
    _ => None,
  };
  PermissionReport { push, pull_requests: probe_pull_requests(connection, repository) }
}

/// Whether the token may open and change pull requests: one is requested with an empty body, which changes nothing.
fn probe_pull_requests(connection: &Connection, repository: &RepoRef) -> Option<bool> {
  let api = connection.api();
  let url = match connection.account.provider {
    Provider::GitHub => format!("{api}/repos/{}/{}/pulls", repository.namespace, repository.name),
    Provider::GitLab => format!("{api}/projects/{}/merge_requests", encode(&repository.full_name())),
    Provider::AzureDevOps => format!("{}/pullrequests?api-version={AZURE_VERSION}", azure_repository_path(&api, repository)),
  };
  // A permitted token gets "unprocessable" (GitHub) or "bad request" (GitLab, Azure DevOps) for the empty body.
  match connection.status_of("POST", &url, Some(json!({})), connection.headers()) {
    Some(400 | 422) => Some(true),
    Some(401 | 403 | 404) => Some(false),
    _ => None,
  }
}

/// Whether the token may create and change issues: one is requested without a title, which the service refuses.
fn probe_issues(connection: &Connection, repository: &RepoRef) -> Option<bool> {
  let api = connection.api();
  let mut headers = connection.headers();
  let (url, body) = match connection.account.provider {
    Provider::GitHub => (format!("{api}/repos/{}/{}/issues", repository.namespace, repository.name), json!({})),
    Provider::GitLab => (format!("{api}/projects/{}/issues", encode(&repository.full_name())), json!({})),
    Provider::AzureDevOps => {
      // Work items are sent as a JSON Patch; `validateOnly` makes sure that nothing is saved whatever the answer.
      headers.push(("Content-Type", "application/json-patch+json".into()));
      let project = encode(repository.project.as_deref()?);
      (format!("{api}/{project}/_apis/wit/workitems/$Task?validateOnly=true&api-version={AZURE_VERSION}"), json!([]))
    }
  };
  match connection.status_of("POST", &url, Some(body), headers) {
    Some(400 | 422) => Some(true),
    Some(401 | 403) => Some(false),
    // GitHub hides what a token may not reach; elsewhere "not found" can be a project without issues or without tasks.
    Some(404) if connection.account.provider == Provider::GitHub => Some(false),
    _ => None,
  }
}

/// How long a token that was allowed is taken to stay so.
const ALLOWED_FOR: Duration = Duration::from_secs(600);

/// How long any other answer is kept: short, so that a permission the user just gave is soon seen.
const REFUSED_FOR: Duration = Duration::from_secs(60);

/// What a token may change in one repository. `None` is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteAccess {
  /// Create and change issues.
  pub issues: Option<bool>,
  /// Open and change pull requests.
  pub pull_requests: Option<bool>,
}

/// The answers of [`write_access`], by account, token and repository.
static WRITE_ACCESS: Mutex<Vec<(String, Instant, WriteAccess)>> = Mutex::new(Vec::new());

/// Asks, without changing anything, what the token may change in `repository`, so that an action it would be refused is explained
/// before it is tried. The answer is kept for a while, because the panels ask before every action.
pub fn write_access(connection: &Connection, repository: &RepoRef) -> WriteAccess {
  let key = format!("{}{}", connection.cache_prefix(), repository.full_name());
  let lifetime = |access: &WriteAccess| {
    if access.issues == Some(true) && access.pull_requests == Some(true) {
      ALLOWED_FOR
    } else {
      REFUSED_FOR
    }
  };
  let kept = traffic::lock(&WRITE_ACCESS).iter().find(|(known, at, access)| *known == key && at.elapsed() < lifetime(access)).map(|entry| entry.2);
  if let Some(access) = kept {
    return access;
  }
  // The two questions are independent, so they are asked side by side.
  let access = std::thread::scope(|scope| {
    let pulls = scope.spawn(|| probe_pull_requests(connection, repository));
    WriteAccess { issues: probe_issues(connection, repository), pull_requests: pulls.join().unwrap_or_default() }
  });
  let mut known = traffic::lock(&WRITE_ACCESS);
  known.retain(|(other, at, _)| *other != key && at.elapsed() < ALLOWED_FOR);
  known.push((key, Instant::now(), access));
  access
}

/// The path prefix of a repository in its service's API, for the services whose repository paths can be named that way: what a request
/// of [`repository_request`] has to start with.
pub fn repository_api_path(provider: Provider, repository: &RepoRef) -> Option<String> {
  match provider {
    Provider::GitHub => Some(format!("/repos/{}/{}", encode(&repository.namespace), encode(&repository.name))),
    Provider::GitLab => Some(format!("/projects/{}", encode(&repository.full_name()))),
    // The project holds the work items; what an extension may ask for is narrowed to them in `repository_request`.
    Provider::AzureDevOps => Some(format!("/{}", encode(repository.project.as_deref()?))),
  }
}

/// Whether every `%` in `rest` starts a well-formed escape (`%20`) of a harmless character. A label or a milestone with a space in its
/// name has to be written that way, but an escape that decodes to a dot, a slash, a backslash, a percent sign or a control character could
/// hide a path that leaves the repository from the checks above, so those stay refused.
fn safe_escapes(rest: &str) -> bool {
  let bytes = rest.as_bytes();
  let mut index = 0;
  while index < bytes.len() {
    if bytes[index] == b'%' {
      let decoded =
        bytes.get(index + 1..index + 3).and_then(|pair| std::str::from_utf8(pair).ok()).and_then(|pair| u8::from_str_radix(pair, 16).ok());
      match decoded {
        // Bytes above 0x7F are the parts of a UTF-8 character, which is fine in a name.
        Some(byte) if byte >= 0x80 || !(byte < 0x20 || byte == 0x7f || matches!(byte, b'.' | b'/' | b'\\' | b'%')) => index += 3,
        _ => return false,
      }
    } else {
      index += 1;
    }
  }
  true
}

/// A request that an extension makes to the repository's service: `path` continues `repository_api_path` (`/issues?state=open`), so it
/// can reach that repository and nothing else, and the account's token is added here, where the extension cannot see it.
pub fn repository_request(
  connection: &Connection,
  repository: &RepoRef,
  method: &str,
  path: &str,
  body: Option<Value>,
) -> Result<Value, HostingError> {
  let prefix = repository_api_path(connection.account.provider, repository).ok_or("This service does not offer that to extensions yet.")?;
  if !matches!(method, "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
    return Err(format!("{method} is not a request an extension can make.").into());
  }
  let rest = path.strip_prefix(&prefix).unwrap_or(path);
  // The prefix is the app's own and may hold encoded characters (a GitLab path, a project name with spaces); the rest may not.
  let reachable = match connection.account.provider {
    Provider::AzureDevOps => rest.starts_with("/_apis/wit/"),
    _ => rest.is_empty() || rest.starts_with('/') || rest.starts_with('?'),
  };
  let allowed = path.starts_with(&prefix)
    && reachable
    && !path.contains(['\\', ' ', '#', '\n', '\r'])
    && !path.contains("..")
    && !path.contains("//")
    && safe_escapes(rest);
  if !allowed {
    return Err("An extension can only reach the repository that is open.".into());
  }
  connection.request(method, &format!("{}{path}", connection.api()), body)
}
