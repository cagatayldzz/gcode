//! GitHub Projects: the boards linked to a repository and the ones an issue is on. Only read; GitHub serves them through GraphQL.

use crate::{
  accounts::Connection,
  capabilities::Capability,
  error::{ErrorKind, HostingError},
  remote::RepoRef,
};
use serde_json::{json, Value};

/// The boards linked to a repository.
const REPOSITORY_BOARDS: &str = include_str!("queries/repository_boards.graphql");

/// The boards one issue is on, with its status on each.
const ISSUE_BOARDS: &str = include_str!("queries/issue_boards.graphql");

/// What a token needs to read projects, said when one is refused.
pub const BOARD_PERMISSION: &str =
  "Reading GitHub Projects needs the `read:project` scope (classic token) or read access to Projects (fine-grained token).";

/// One project board of GitHub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
  pub number: u64,
  pub title: String,
  pub url: String,
  pub closed: bool,
  pub description: String,
  /// The issue's value of the board's *Status* field; empty when the list is not about an issue or the board has none.
  pub status: String,
}

/// The boards linked to `repository`, or with `issue` the boards that issue is on.
pub fn repository_boards(connection: &Connection, repository: &RepoRef, issue: Option<u64>) -> Result<Vec<Board>, HostingError> {
  let account = &connection.account;
  account.provider.require(Capability::ProjectBoards)?;
  // github.com serves GraphQL beside its REST API; an Enterprise server under `/api`.
  let url = if account.hostname().eq_ignore_ascii_case("github.com") {
    "https://api.github.com/graphql".to_string()
  } else {
    format!("{}/api/graphql", account.base_url())
  };
  let body = match issue {
    Some(number) => json!({ "query": ISSUE_BOARDS, "variables": { "owner": repository.namespace, "name": repository.name, "issue": number } }),
    None => json!({ "query": REPOSITORY_BOARDS, "variables": { "owner": repository.namespace, "name": repository.name } }),
  };
  parse_boards(&connection.request("POST", &url, Some(body))?, issue.is_some())
}

/// Reads the answer to one of the two queries. A token without the permission is answered with errors inside a successful response.
pub fn parse_boards(answer: &Value, about_issue: bool) -> Result<Vec<Board>, HostingError> {
  if let Some(error) = answer["errors"].as_array().and_then(|errors| errors.first()) {
    let message = error["message"].as_str().unwrap_or("GitHub refused the request.");
    let refused = matches!(error["type"].as_str(), Some("INSUFFICIENT_SCOPES" | "FORBIDDEN")) || message.contains("Resource not accessible");
    return Err(if refused { HostingError::new(ErrorKind::Permission, BOARD_PERMISSION) } else { HostingError::new(ErrorKind::Other, message) });
  }
  let repository = &answer["data"]["repository"];
  let path = if about_issue { &repository["issue"]["projectItems"]["nodes"] } else { &repository["projectsV2"]["nodes"] };
  let nodes = path.as_array().ok_or_else(|| HostingError::new(ErrorKind::Other, "GitHub did not list any projects."))?;
  let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
  Ok(
    nodes
      .iter()
      .filter_map(|node| {
        let board = if about_issue { &node["project"] } else { node };
        // A board the token may not see is `null` in the list.
        Some(Board {
          number: board["number"].as_u64()?,
          title: text(&board["title"]),
          url: text(&board["url"]),
          closed: board["closed"].as_bool().unwrap_or(false),
          description: text(&board["shortDescription"]),
          status: text(&node["fieldValueByName"]["name"]),
        })
      })
      .collect(),
  )
}
