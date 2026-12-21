//! What went wrong with a hosting request, as a kind the interface can act on and a message the user can read.

use std::{fmt, time::Duration};

/// The cause of a failed request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
  /// The service did not accept the token: wrong, expired or revoked.
  Auth,
  /// The token is valid but may not do this.
  Permission,
  /// The service does not know the address, or hides it from this token.
  NotFound,
  /// The service asked to be left alone for a while.
  RateLimited(Duration),
  /// The service was not reached, or its answer did not arrive.
  Network,
  /// The service refused what was sent.
  Invalid,
  /// Anything else, including an answer that makes no sense.
  Other,
}

/// A failed hosting request. Its text is complete on its own; the kind says what can be done about it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostingError {
  pub kind: ErrorKind,
  pub message: String,
}

// Construction and what the interface can do with a failure.
impl HostingError {
  /// Pair a kind with the text shown to the user.
  pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
    Self { kind, message: message.into() }
  }

  /// What the user can do about it, when there is something to say beyond the message.
  pub fn advice(&self) -> Option<&'static str> {
    match self.kind {
      ErrorKind::Auth => Some("Connect the account again with a new token in Settings → Git accounts."),
      ErrorKind::Permission => Some("Change the token's permissions, or connect the account again in Settings → Git accounts."),
      ErrorKind::Network => Some("Check the connection and try again."),
      ErrorKind::NotFound | ErrorKind::RateLimited(_) | ErrorKind::Invalid | ErrorKind::Other => None,
    }
  }

  /// The text for the user: the message and, when there is one, the advice, unless the message already points to the settings.
  pub fn user_message(&self) -> String {
    match self.advice() {
      Some(advice) if !self.message.contains("Settings") => format!("{} {advice}", self.message),
      _ => self.message.clone(),
    }
  }

  /// Whether the account is the thing to change, so the interface can offer the account settings.
  pub fn is_credential_problem(&self) -> bool {
    matches!(self.kind, ErrorKind::Auth | ErrorKind::Permission)
  }
}

// Shown to the user as it is.
impl fmt::Display for HostingError {
  /// The message alone: the kind is for code, not for the reader.
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.message)
  }
}

// No underlying error is kept: the message already says what happened.
impl std::error::Error for HostingError {}

// Failures found by this crate before or after a request have no service status to classify.
impl From<String> for HostingError {
  // Wrap a plain message.
  fn from(message: String) -> Self {
    Self::new(ErrorKind::Other, message)
  }
}

// The same for fixed messages.
impl From<&str> for HostingError {
  // Wrap a plain message.
  fn from(message: &str) -> Self {
    Self::new(ErrorKind::Other, message)
  }
}

// Callers that only show errors keep working with `?`.
impl From<HostingError> for String {
  // Keep the message.
  fn from(error: HostingError) -> Self {
    error.message
  }
}
