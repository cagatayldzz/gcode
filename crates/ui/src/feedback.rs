//! Sending feedback: a new issue of the project's repository, filled in with the version and the system, opened in the browser.
//! The app itself sends nothing: the user reads the text, completes it and decides whether to submit it.

/// The text the issue starts with.
const BODY: &str = include_str!("feedback.md");

/// The address of a new issue in the repository `slug` (`owner/name`), for this version of the app on this kind of system. Only
/// these two facts are filled in: no path, project, account or machine name.
pub fn feedback_address(slug: &str, version: &str, system: &str, architecture: &str) -> String {
  let body = BODY.replace("{version}", version).replace("{system}", system).replace("{architecture}", architecture);
  format!("https://github.com/{slug}/issues/new?body={}", encode(&body))
}

/// The feedback address of this build, or `None` when it was built without a GitHub repository.
pub fn feedback_url() -> Option<String> {
  ws_updater::repository_slug().map(|slug| feedback_address(slug, env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH))
}

/// Percent encoding of a query value: everything but the unreserved characters of RFC 3986.
fn encode(text: &str) -> String {
  text
    .bytes()
    .map(|byte| match byte {
      b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
      _ => format!("%{byte:02X}"),
    })
    .collect()
}
