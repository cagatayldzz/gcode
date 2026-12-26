//! Which checks of a pull request stand in the way of merging it.

use ws_hosting::{failed_checks, Check};

/// Only checks that ended badly count: passed, skipped and running ones do not.
#[test]
fn only_checks_that_ended_without_passing_are_named() {
  let check = |name: &str, status: &str, conclusion: Option<&str>| Check {
    name: name.into(),
    status: status.into(),
    conclusion: conclusion.map(Into::into),
    url: None,
    app: String::new(),
  };
  let checks = [
    check("Lint", "completed", Some("success")),
    check("Test", "completed", Some("failure")),
    check("Docs", "completed", Some("skipped")),
    check("Build", "completed", Some("timed_out")),
    check("Secrets", "in_progress", None),
  ];
  assert_eq!(failed_checks(&checks), ["Test", "Build"]);
}
