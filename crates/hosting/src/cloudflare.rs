//! Setting up R2 with one API token the person makes on a page that is already filled in: the token is checked, the accounts it
//! reaches are listed, the bucket is made when it is missing and the S3 keys are derived from the token. The token itself is kept
//! nowhere.

use crate::transport::{agent, send};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::time::Duration;

/// Cloudflare's API; tests use a server on this computer instead.
pub const API: &str = "https://api.cloudflare.com/client/v4";

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The permissions the token page opens with: R2 storage to edit, and the account names to read.
const PERMISSIONS: &str = r#"[{"key":"workers_r2","type":"edit"},{"key":"account_settings","type":"read"}]"#;

/// An account a token reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudAccount {
  pub id: String,
  pub name: String,
}

/// The page of the dashboard that makes a token, with its name and permissions filled in.
pub fn token_page(name: &str) -> String {
  format!("https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys={}&accountId=%2A&zoneId=all&name={}", encode(PERMISSIONS), encode(name))
}

/// Text as a value in the query of an address.
fn encode(text: &str) -> String {
  text
    .bytes()
    .map(|byte| if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") })
    .collect()
}

/// Whether `text` has the shape of an API token, so that other things on the clipboard are never sent anywhere.
pub fn looks_like_token(text: &str) -> bool {
  (30..=200).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// The S3 secret access key of a token: the SHA-256 of its value. The access key ID is the token's id.
pub fn r2_secret(token: &str) -> String {
  Sha256::digest(token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Requests made with one token.
pub struct Cloudflare<'a> {
  /// [`API`] except in tests.
  pub base: &'a str,
  pub token: &'a str,
}

// The calls the setup makes.
impl Cloudflare<'_> {
  /// One request; returns the status and the body.
  fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
    let headers = [("authorization", format!("Bearer {}", self.token))];
    let mut response = send(&agent(TIMEOUT), method, &format!("{}{path}", self.base), &headers, body)
      .map_err(|error| format!("Could not reach Cloudflare: {error}"))?;
    let status = response.status().as_u16();
    let answer = response.body_mut().read_json().unwrap_or(Value::Null);
    Ok((status, answer))
  }

  /// The token's id, when Cloudflare accepts it and it is active.
  pub fn verify(&self) -> Result<String, String> {
    let (status, answer) = self.call("GET", "/user/tokens/verify", None)?;
    match (answer["result"]["status"].as_str(), answer["result"]["id"].as_str()) {
      (Some("active"), Some(id)) => Ok(id.to_owned()),
      _ => Err(reason(status, &answer)),
    }
  }

  /// The accounts the token reaches.
  pub fn accounts(&self) -> Result<Vec<CloudAccount>, String> {
    let (status, answer) = self.call("GET", "/accounts?per_page=50", None)?;
    let Some(list) = answer["result"].as_array().filter(|_| status == 200) else { return Err(reason(status, &answer)) };
    let accounts: Vec<CloudAccount> = list
      .iter()
      .filter_map(|account| Some(CloudAccount { id: account["id"].as_str()?.to_owned(), name: account["name"].as_str()?.to_owned() }))
      .collect();
    if accounts.is_empty() {
      return Err("The token reaches no account. Give it \"Account Settings: Read\" and make it again.".into());
    }
    Ok(accounts)
  }

  /// Makes the bucket unless the account has it already; returns whether it was made. A new bucket is private.
  pub fn ensure_bucket(&self, account: &str, bucket: &str) -> Result<bool, String> {
    let (status, answer) = self.call("GET", &format!("/accounts/{account}/r2/buckets/{bucket}"), None)?;
    match status {
      200 => return Ok(false),
      404 => {}
      _ => return Err(reason(status, &answer)),
    }
    let (status, answer) = self.call("POST", &format!("/accounts/{account}/r2/buckets"), Some(&json!({ "name": bucket })))?;
    if status == 200 {
      Ok(true)
    } else {
      Err(reason(status, &answer))
    }
  }
}

/// Why Cloudflare refused, in its own words when it gave any.
fn reason(status: u16, answer: &Value) -> String {
  if matches!(status, 401 | 403) {
    return "Cloudflare refused the token. It needs \"Workers R2 Storage: Edit\" and \"Account Settings: Read\".".into();
  }
  match answer["errors"][0]["message"].as_str() {
    Some(message) => format!("Cloudflare: {message}"),
    None => format!("Cloudflare answered with HTTP {status}."),
  }
}
