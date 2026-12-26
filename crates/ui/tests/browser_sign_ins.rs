//! Which cookies of the built-in browser are given a date, and what they keep when written back.
#![cfg(target_os = "macos")]

use wry::cookie::{time::OffsetDateTime, Cookie, CookieBuilder, Expiration};

/// A session cookie as `wry` gives one that it read.
fn session() -> CookieBuilder<'static> {
  Cookie::build(("session", "1")).expires(Expiration::Session)
}
use ws_ui::{kept_cookie, KEPT_FOR};

#[test]
fn a_session_cookie_gets_a_date() {
  let now = OffsetDateTime::UNIX_EPOCH;
  let kept = kept_cookie(session().domain("example.com").secure(true).http_only(true).build(), now).unwrap();
  assert_eq!(kept.expires_datetime(), Some(now + KEPT_FOR));
  assert_eq!((kept.secure(), kept.http_only()), (Some(true), Some(true)));
  assert_eq!(kept.domain(), Some("example.com"));
}

#[test]
fn a_cookie_with_a_date_is_left_alone() {
  let now = OffsetDateTime::UNIX_EPOCH;
  assert!(kept_cookie(Cookie::build(("lasting", "1")).expires(now).build(), now).is_none());
}

#[test]
fn a_cookie_of_subdomains_keeps_its_dot_through_writing() {
  // `wry` writes what `domain` gives, which drops one leading dot.
  let kept = kept_cookie(session().domain(".example.com").build(), OffsetDateTime::UNIX_EPOCH).unwrap();
  assert_eq!(kept.domain(), Some(".example.com"));
}

#[test]
fn flags_that_are_off_are_left_out() {
  let cookie = session().secure(false).http_only(false).build();
  let kept = kept_cookie(cookie, OffsetDateTime::UNIX_EPOCH).unwrap();
  assert_eq!((kept.secure(), kept.http_only()), (None, None));
}
