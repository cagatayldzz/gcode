//! Keeps the sign-ins of the built-in browser across restarts of the app. A cookie without an expiry date lives in the memory of the
//! web view only and ends with the process, so each one is given a date, and WebKit then stores it with the other cookies. Nothing is
//! written by the app itself, and clearing the browser's data removes these cookies like any other.

use wry::{
  cookie::{
    time::{Duration, OffsetDateTime},
    Cookie, Expiration,
  },
  WebView,
};

/// How long a sign-in that a site meant to last one browser session is kept. The site can still end it sooner.
pub const KEPT_FOR: Duration = Duration::days(7);

/// The cookie to write over `cookie` so that it outlives the process; `None` for one that has a date already.
///
/// `wry` loses two things when a cookie it read is written back, and both are made up for here.
pub fn kept_cookie(mut cookie: Cookie<'static>, now: OffsetDateTime) -> Option<Cookie<'static>> {
  if cookie.expires() != Some(Expiration::Session) {
    return None;
  }
  // The dot that marks a cookie of a domain and its subdomains is dropped on writing, and the cookie type shows it nowhere but in
  // its debug form. One dot more survives the one that is dropped. A quote inside a text is escaped there, so no name or value of a
  // cookie can look like this field.
  if format!("{cookie:?}").contains("domain: Some(Concrete(\".") {
    let domain = format!("..{}", cookie.domain().unwrap_or_default());
    cookie.set_domain(domain);
  }
  // A flag that is written as off still counts as on, so it is left out instead.
  if cookie.secure() == Some(false) {
    cookie.set_secure(None);
  }
  if cookie.http_only() == Some(false) {
    cookie.set_http_only(None);
  }
  cookie.set_expires(now + KEPT_FOR);
  Some(cookie)
}

/// Gives every session cookie of the view's store a date. `wry` runs the main run loop while it waits for WebKit, so this must be
/// called from a task that holds no borrow of the application, never from within an update.
pub(super) fn keep(web: &WebView) -> wry::Result<()> {
  let now = OffsetDateTime::now_utc();
  for cookie in web.cookies()?.into_iter().filter_map(|cookie| kept_cookie(cookie, now)) {
    web.set_cookie(&cookie)?;
  }
  Ok(())
}
