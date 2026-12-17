//! The transport policy of every request that carries a credential (hosting accounts, the commit message service):
//!
//! - **HTTPS only**, except for a loopback address (`localhost`, `127.0.0.0/8`, `::1`), where plain HTTP never leaves the machine and
//!   so local services and local models keep working;
//! - no user name or password inside the address, which would end up in logs and history;
//! - **redirects are checked, never followed blindly**: a redirect is followed only to the same origin, so a header such as GitLab's
//!   `PRIVATE-TOKEN` (which an HTTP library does not recognize as a credential) is never forwarded to another host.

use serde_json::Value;
use std::time::Duration;

/// How many redirects are followed before the request fails.
const MAX_REDIRECTS: usize = 5;

/// An address taken apart far enough to apply the policy.
struct Address {
  scheme: String,
  /// Lower case, without the brackets of an IPv6 address.
  host: String,
  port: Option<u16>,
  /// What follows the authority: the path, query and fragment, or nothing.
  rest: String,
}

impl Address {
  /// The port the address means: the one written, else the scheme's own.
  fn effective_port(&self) -> u16 {
    self.port.unwrap_or(if self.scheme == "https" { 443 } else { 80 })
  }

  /// `scheme://host[:port]`, to resolve a redirect that names only a path.
  fn origin(&self) -> String {
    let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
    match self.port {
      Some(port) => format!("{}://{host}:{port}", self.scheme),
      None => format!("{}://{host}", self.scheme),
    }
  }
}

/// Takes an address apart. Anything that is not a plain `http` or `https` address with a host is refused.
fn parse(url: &str) -> Result<Address, String> {
  let url = url.trim();
  let Some((scheme, after)) = url.split_once("://") else {
    return Err(format!("\"{}\" is not a web address. It must start with https://.", shown(url)));
  };
  let scheme = scheme.to_ascii_lowercase();
  if scheme != "http" && scheme != "https" {
    return Err(format!("The address uses \"{scheme}://\", which is not supported. Use https://."));
  }
  let end = after.find(['/', '?', '#']).unwrap_or(after.len());
  let (authority, rest) = after.split_at(end);
  if authority.contains('@') {
    return Err("The address must not contain a user name or password. Enter the credential in its own field.".into());
  }
  let (host, port) = match authority.strip_prefix('[') {
    // An IPv6 address: `[::1]` or `[::1]:8080`.
    Some(inside) => {
      let (host, after_host) = inside.split_once(']').ok_or("The address has an unclosed [ in its host.")?;
      (host.to_owned(), after_host.strip_prefix(':').filter(|port| !port.is_empty()))
    }
    None => match authority.rsplit_once(':') {
      Some((host, port)) => (host.to_owned(), Some(port)),
      None => (authority.to_owned(), None),
    },
  };
  let port = match port {
    Some(port) => Some(port.parse::<u16>().map_err(|_| format!("\"{port}\" is not a valid port number."))?),
    None => None,
  };
  if host.is_empty() {
    return Err("The address has no host name.".into());
  }
  Ok(Address { scheme, host: host.to_ascii_lowercase(), port, rest: rest.to_owned() })
}

/// An address for a message, without anything after the host (a path can hold a token).
fn shown(url: &str) -> String {
  url.split(['?', '#']).next().unwrap_or_default().chars().take(80).collect()
}

/// Whether a host name or address can only mean this computer.
pub fn is_loopback_host(host: &str) -> bool {
  let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
  if host == "localhost" || host.ends_with(".localhost") || host == "::1" {
    return true;
  }
  let parts: Vec<&str> = host.split('.').collect();
  parts.len() == 4 && parts[0] == "127" && parts.iter().all(|part| part.parse::<u8>().is_ok())
}

/// Checks an address that will receive a credential. HTTPS is required; plain HTTP is accepted for a loopback address only.
pub fn check_endpoint(url: &str) -> Result<(), String> {
  let address = parse(url)?;
  if address.scheme == "http" && !is_loopback_host(&address.host) {
    return Err(format!(
      "Refused to send a credential to {} over plain http. Use https://, or http://localhost for a service on this computer.",
      address.host
    ));
  }
  Ok(())
}

/// Where a redirect from `from` to `location` leads, when it is safe to follow with the same headers: the same host and port, over
/// https (or http for a loopback address, or an upgrade of http to https on the default ports). Anything else is an error that
/// names the host and says that nothing was forwarded.
pub fn redirect_target(from: &str, location: &str) -> Result<String, String> {
  let source = parse(from)?;
  let target_url = if location.contains("://") {
    location.to_owned()
  } else if let Some(rest) = location.strip_prefix("//") {
    format!("{}://{rest}", source.scheme)
  } else if location.starts_with('/') {
    format!("{}{location}", source.origin())
  } else {
    let directory = source.rest.split(['?', '#']).next().unwrap_or_default().rsplit_once('/').map_or("", |(directory, _)| directory);
    format!("{}{directory}/{location}", source.origin())
  };
  let target = parse(&target_url)?;
  let same_origin = target.scheme == source.scheme && target.host == source.host && target.effective_port() == source.effective_port();
  let upgrade = source.scheme == "http" && target.scheme == "https" && target.host == source.host && source.port.is_none() && target.port.is_none();
  if !(same_origin || upgrade) {
    return Err(format!("The service redirected the request to {}, which is a different address. The credential was not sent there.", target.host));
  }
  check_endpoint(&target_url)?;
  Ok(target_url)
}

/// An HTTP agent that never follows redirects by itself and returns error statuses as responses; [`send`] applies the redirect policy.
pub fn agent(timeout: Duration) -> ureq::Agent {
  ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).max_redirects(0).build().into()
}

/// One request through `agent` with `headers` and an optional JSON body. The address is checked first, and a redirect is followed
/// (up to [`MAX_REDIRECTS`] times) only where [`redirect_target`] allows it. A redirect that changes the method (301, 302, 303) is
/// repeated as a `GET` without the body, as browsers do.
pub fn send(
  agent: &ureq::Agent,
  method: &str,
  url: &str,
  headers: &[(&str, String)],
  body: Option<&Value>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
  send_with_budget(agent, method, url, headers, body, |_| Ok(()))
}

/// Apply the same transport policy while charging the caller for every HTTP hop, including redirects.
pub fn send_with_budget(
  agent: &ureq::Agent,
  method: &str,
  url: &str,
  headers: &[(&str, String)],
  body: Option<&Value>,
  mut charge: impl FnMut(bool) -> Result<(), String>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
  let (mut method, mut url, mut body) = (method.to_owned(), url.to_owned(), body);
  for _ in 0..=MAX_REDIRECTS {
    check_endpoint(&url)?;
    charge(body.is_some())?;
    let response = match (method.as_str(), body) {
      ("POST", Some(body)) => with_headers(agent.post(&url), headers).send_json(body),
      ("PATCH", Some(body)) => with_headers(agent.patch(&url), headers).send_json(body),
      ("PUT", Some(body)) => with_headers(agent.put(&url), headers).send_json(body),
      // A delete has no body; without this arm it would fall through to a read and look like it succeeded.
      ("DELETE", _) => with_headers(agent.delete(&url), headers).call(),
      _ => with_headers(agent.get(&url), headers).call(),
    }
    .map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
      return Ok(response);
    }
    let Some(location) = response.headers().get("location").and_then(|value| value.to_str().ok()) else { return Ok(response) };
    url = redirect_target(&url, location)?;
    if (301..=303).contains(&status) && method != "GET" {
      method = "GET".into();
      body = None;
    }
  }
  Err("The service redirected the request too many times.".into())
}

/// One `GET` that follows nothing: the address is checked, and a redirect is returned as it is for the caller to judge.
pub fn send_once(agent: &ureq::Agent, url: &str, headers: &[(&str, String)]) -> Result<ureq::http::Response<ureq::Body>, String> {
  check_endpoint(url)?;
  with_headers(agent.get(url), headers).call().map_err(|error| error.to_string())
}

/// Adds the headers to a request without a body.
fn with_headers<B>(mut request: ureq::RequestBuilder<B>, headers: &[(&str, String)]) -> ureq::RequestBuilder<B> {
  for (name, value) in headers {
    request = request.header(*name, value.as_str());
  }
  request
}
