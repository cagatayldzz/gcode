//! Checks how the end of an `ssh` process is read, with the messages `ssh` prints.

use ws_terminal::ssh_failure;

#[test]
fn known_messages_give_their_reason() {
  for (message, reason) in [
    ("git@host: Permission denied (publickey).", "The server refused the sign-in."),
    ("ssh: Could not resolve hostname nope: nodename nor servname provided", "The host name could not be found."),
    ("ssh: connect to host 10.0.0.1 port 22: Connection refused", "Nothing accepts SSH connections on that port."),
    ("ssh: connect to host 10.0.0.1 port 22: Operation timed out", "The server did not answer in time."),
    ("client_loop: send disconnect: Broken pipe", "The connection was lost."),
    ("Connection to host closed by remote host.", "The server closed the connection."),
    (
      "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\nHost key verification failed.",
      "The server's key is not the one recorded for this host.",
    ),
    ("something new", "The SSH connection failed."),
  ] {
    assert_eq!(ssh_failure(Some(255), &format!("output\n{message}\n\n")).map(|failure| failure.reason), Some(reason), "{message}");
  }
}

#[test]
fn an_ordinary_end_is_not_a_failure() {
  // The person logged out, the remote shell ended with its own status, or the terminal was stopped.
  for code in [Some(0), Some(1), Some(137), None] {
    assert_eq!(ssh_failure(code, "Permission denied"), None, "{code:?}");
  }
}

#[test]
fn only_the_last_lines_are_read() {
  let screen = format!("cat: Permission denied\n{}client_loop: send disconnect: Broken pipe\n", "line\n".repeat(20));
  assert_eq!(ssh_failure(Some(255), &screen).unwrap().reason, "The connection was lost.");
}
