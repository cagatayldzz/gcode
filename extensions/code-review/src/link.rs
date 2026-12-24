//! Links pasted into the search field: which pull request or issue of the open repository one points at.

/// Whether the text of the search field is a link rather than words to search for.
pub fn is_link(text: &str) -> bool {
  let text = text.trim();
  text.starts_with("https://") || text.starts_with("http://")
}

/// The host and path of an address, without scheme, user, `.git` and case, so that a remote (`git@host:owner/name.git`) and a page of
/// the service (`https://host/owner/name`) can be compared.
fn plain(address: &str) -> String {
  let address = address.trim().to_lowercase();
  let address = match address.split_once("://") {
    Some((_, rest)) => rest.to_string(),
    // The short form of SSH separates the host and the path with a colon.
    None => address.replacen(':', "/", 1),
  };
  let address = address.split_once('@').map_or(address.as_str(), |(_, rest)| rest);
  address.trim_end_matches('/').trim_end_matches(".git").to_string()
}

/// The list key (`pull-12`, `issue-7`) of the item `text` links to; `None` when it is no link into the repository at `repository`.
pub fn item(text: &str, repository: &str) -> Option<String> {
  if !is_link(text) {
    return None;
  }
  let link = plain(text.split(['?', '#']).next()?);
  let rest = link.strip_prefix(&plain(repository))?.strip_prefix('/')?;
  // GitLab puts a `-` between the project and what it holds.
  let mut parts = rest.strip_prefix("-/").unwrap_or(rest).split('/');
  let kind = match parts.next()? {
    "pull" | "pulls" | "merge_requests" => "pull",
    "issues" => "issue",
    _ => return None,
  };
  let number: u64 = parts.next()?.parse().ok()?;
  Some(format!("{kind}-{number}"))
}
