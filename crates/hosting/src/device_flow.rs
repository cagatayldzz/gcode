//! GitHub's device authorization: the user opens an address, types a short code, and the app receives a token without ever seeing a
//! password. It needs an OAuth app's client id, which the caller supplies; nothing is registered by this crate. The token is returned to
//! the caller, which stores it in the Keychain like any other.

use crate::{transport, ErrorKind, HostingError};
use serde_json::{json, Value};
use std::time::Duration;

/// What the user is shown while the app waits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceCode {
  /// Kept by the app; sent with every poll.
  pub device_code: String,
  /// The short code the user types.
  pub user_code: String,
  /// Where the user types it.
  pub verification_uri: String,
  /// The least time between two polls.
  pub interval: Duration,
  /// How long the code stays valid.
  pub expires_in: Duration,
}

/// The answer to one poll.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Poll {
  /// The user has not finished yet.
  Pending,
  /// The service asks for a longer wait between polls.
  SlowDown(Duration),
  /// The user approved; this is the token.
  Token(String),
  /// The user refused.
  Denied,
  /// The code ran out before the user approved.
  Expired,
}

/// One JSON `POST` to the service's OAuth endpoints, which answer with JSON when asked to.
fn post(base: &str, path: &str, body: &Value) -> Result<Value, HostingError> {
  let url = format!("{}{path}", base.trim_end_matches('/'));
  let agent = transport::agent(Duration::from_secs(20));
  let headers = [("Accept", "application/json".to_owned()), ("User-Agent", ws_product::slug().to_string())];
  let network = |error: String| HostingError::new(ErrorKind::Network, format!("Could not reach {base}: {error}"));
  let mut response = transport::send(&agent, "POST", &url, &headers, Some(body)).map_err(network)?;
  let status = response.status().as_u16();
  let value: Value = response
    .body_mut()
    .read_json()
    .map_err(|_| HostingError::new(ErrorKind::Other, format!("{base} answered with something that is not JSON (HTTP {status}).")))?;
  Ok(value)
}

/// Asks the service for a device code. `base` is the service's web address (`https://github.com`).
pub fn start_device_flow(base: &str, client_id: &str, scope: &str) -> Result<DeviceCode, HostingError> {
  if client_id.trim().is_empty() {
    return Err(HostingError::new(ErrorKind::Invalid, "Enter the client id of the OAuth app first."));
  }
  let answer = post(base, "/login/device/code", &json!({ "client_id": client_id, "scope": scope }))?;
  if let Some(error) = answer["error"].as_str() {
    return Err(HostingError::new(
      ErrorKind::Invalid,
      format!("The service refused the sign-in: {}", answer["error_description"].as_str().unwrap_or(error)),
    ));
  }
  let text = |key: &str| answer[key].as_str().map(str::to_owned);
  let seconds = |key: &str, default: u64| Duration::from_secs(answer[key].as_u64().unwrap_or(default));
  Ok(DeviceCode {
    device_code: text("device_code").ok_or("The service did not return a device code.")?,
    user_code: text("user_code").ok_or("The service did not return a user code.")?,
    verification_uri: text("verification_uri").ok_or("The service did not return an address to open.")?,
    // The service names the pace; five seconds is its documented default.
    interval: seconds("interval", 5).max(Duration::from_secs(1)),
    expires_in: seconds("expires_in", 900),
  })
}

/// Asks once whether the user has approved. The caller waits [`DeviceCode::interval`] between calls, and longer after `SlowDown`.
pub fn poll_device_flow(base: &str, client_id: &str, code: &DeviceCode) -> Result<Poll, HostingError> {
  let answer = post(
    base,
    "/login/oauth/access_token",
    &json!({ "client_id": client_id, "device_code": code.device_code, "grant_type": "urn:ietf:params:oauth:grant-type:device_code" }),
  )?;
  if let Some(token) = answer["access_token"].as_str() {
    return Ok(Poll::Token(token.to_owned()));
  }
  match answer["error"].as_str() {
    Some("authorization_pending") => Ok(Poll::Pending),
    // The service says how long to wait now; when it does not, five seconds more than before is its rule.
    Some("slow_down") => Ok(Poll::SlowDown(Duration::from_secs(answer["interval"].as_u64().unwrap_or(code.interval.as_secs() + 5)))),
    Some("access_denied") => Ok(Poll::Denied),
    Some("expired_token") => Ok(Poll::Expired),
    Some(other) => Err(HostingError::new(
      ErrorKind::Invalid,
      format!("The service refused the sign-in: {}", answer["error_description"].as_str().unwrap_or(other)),
    )),
    None => Err(HostingError::new(ErrorKind::Other, "The service answered with neither a token nor an error.")),
  }
}
