use crate::api::encode;
use crate::{Connection, Provider, RepoRef};
use serde_json::{json, Value};

const PAGE_SIZE: usize = 100;

/// An issue of a repository on its service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
  pub number: u64,
  pub title: String,
  /// The text the issue was opened with (Markdown, as the service has it).
  pub body: String,
  pub author: String,
  /// Its page in the browser.
  pub url: String,
  pub open: bool,
  pub labels: Vec<String>,
  pub comments: u64,
  /// When it was opened, in seconds since the Unix epoch; 0 when the service did not say.
  pub created: u64,
}

/// Which issues to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueState {
  Open,
  Closed,
}

/// An issue to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewIssue {
  pub title: String,
  pub description: String,
}

/// Seconds since the Unix epoch for a service's timestamp (`2026-12-01T09:30:00Z`, with or without fractions); 0 if it is not one.
fn timestamp(text: &str) -> u64 {
  let number = |range: std::ops::Range<usize>| text.get(range).and_then(|part| part.parse::<i64>().ok());
  let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) =
    (number(0..4), number(5..7), number(8..10), number(11..13), number(14..16), number(17..19))
  else {
    return 0;
  };
  // Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
  let year = if month <= 2 { year - 1 } else { year };
  let era = year.div_euclid(400);
  let year_of_era = year - era * 400;
  let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
  let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
  let days = era * 146_097 + day_of_era - 719_468;
  u64::try_from(days * 86_400 + hour * 3_600 + minute * 60 + second).unwrap_or(0)
}

fn unsupported(connection: &Connection) -> String {
  format!("Issues are not available for {} repositories yet.", connection.account.provider.label())
}

fn parse_issue(provider: Provider, item: &Value) -> Issue {
  let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
  match provider {
    Provider::GitHub => Issue {
      number: item["number"].as_u64().unwrap_or(0),
      title: text(&item["title"]),
      body: text(&item["body"]),
      author: text(&item["user"]["login"]),
      url: text(&item["html_url"]),
      open: item["state"].as_str() != Some("closed"),
      labels: item["labels"]
        .as_array()
        .map(|labels| labels.iter().filter_map(|label| label["name"].as_str().or_else(|| label.as_str())).map(str::to_string).collect())
        .unwrap_or_default(),
      comments: item["comments"].as_u64().unwrap_or(0),
      created: timestamp(item["created_at"].as_str().unwrap_or_default()),
    },
    _ => Issue {
      number: item["iid"].as_u64().unwrap_or(0),
      title: text(&item["title"]),
      body: text(&item["description"]),
      author: text(&item["author"]["username"]),
      url: text(&item["web_url"]),
      open: item["state"].as_str() != Some("closed"),
      labels: item["labels"]
        .as_array()
        .map(|labels| labels.iter().filter_map(|label| label.as_str()).map(str::to_string).collect())
        .unwrap_or_default(),
      comments: item["user_notes_count"].as_u64().unwrap_or(0),
      created: timestamp(item["created_at"].as_str().unwrap_or_default()),
    },
  }
}

/// The issues of a repository in `state`, newest first. GitHub lists pull requests among its issues; they are left out here.
pub fn issues(connection: &Connection, repository: &RepoRef, state: IssueState) -> Result<Vec<Issue>, String> {
  let api = connection.api();
  let provider = connection.account.provider;
  let url = match provider {
    Provider::GitHub => {
      let state = if state == IssueState::Open { "open" } else { "closed" };
      format!("{api}/repos/{}/{}/issues?state={state}&sort=created&direction=desc&per_page={PAGE_SIZE}", repository.namespace, repository.name)
    }
    Provider::GitLab => {
      let state = if state == IssueState::Open { "opened" } else { "closed" };
      format!("{api}/projects/{}/issues?state={state}&order_by=created_at&sort=desc&per_page={PAGE_SIZE}", encode(&repository.full_name()))
    }
    Provider::AzureDevOps => return Err(unsupported(connection)),
  };
  let answer = connection.get(&url)?;
  Ok(
    answer
      .as_array()
      .map(|items| items.iter().filter(|item| item.get("pull_request").is_none()).map(|item| parse_issue(provider, item)).collect())
      .unwrap_or_default(),
  )
}

/// Opens an issue.
pub fn create_issue(connection: &Connection, repository: &RepoRef, new: &NewIssue) -> Result<Issue, String> {
  let api = connection.api();
  let provider = connection.account.provider;
  let (url, body) = match provider {
    Provider::GitHub => {
      (format!("{api}/repos/{}/{}/issues", repository.namespace, repository.name), json!({"title": new.title, "body": new.description}))
    }
    Provider::GitLab => {
      (format!("{api}/projects/{}/issues", encode(&repository.full_name())), json!({"title": new.title, "description": new.description}))
    }
    Provider::AzureDevOps => return Err(unsupported(connection)),
  };
  Ok(parse_issue(provider, &connection.request("POST", &url, Some(body))?))
}

/// Closes an issue, or opens it again.
pub fn set_issue_open(connection: &Connection, repository: &RepoRef, number: u64, open: bool) -> Result<Issue, String> {
  let api = connection.api();
  let provider = connection.account.provider;
  let (method, url, body) = match provider {
    Provider::GitHub => (
      "PATCH",
      format!("{api}/repos/{}/{}/issues/{number}", repository.namespace, repository.name),
      json!({"state": if open { "open" } else { "closed" }}),
    ),
    Provider::GitLab => (
      "PUT",
      format!("{api}/projects/{}/issues/{number}", encode(&repository.full_name())),
      json!({"state_event": if open { "reopen" } else { "close" }}),
    ),
    Provider::AzureDevOps => return Err(unsupported(connection)),
  };
  Ok(parse_issue(provider, &connection.request(method, &url, Some(body))?))
}
